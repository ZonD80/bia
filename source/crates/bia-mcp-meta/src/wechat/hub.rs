//! agent-wechat's daemon (`wx serve`, MIT): started here on a loopback port with its data in
//! files/wechat/hub, and spoken to over its HTTP API.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

type Resp = ureq::http::Response<ureq::Body>;

/// The daemon's account name; one bia has one WeChat account.
const ACCOUNT: &str = "bia";

pub struct Hub {
    dir: PathBuf,
    account: String,
    live: Mutex<Option<Live>>,
    next_key: AtomicU64,
}

struct Live {
    /// host:port
    addr: String,
    token: String,
    /// None when it runs elsewhere (tests)
    child: Option<Child>,
}

fn agent(timeout: Option<Duration>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .proxy(None)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(timeout)
        .build()
        .into()
}

/// `wx`: next to this binary (BIA_WX_BIN overrides).
fn wx() -> Result<PathBuf, String> {
    if let Ok(b) = std::env::var("BIA_WX_BIN") {
        return Ok(PathBuf::from(b));
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let b = exe.with_file_name("wx");
    if b.is_file() {
        return Ok(b);
    }
    Err(format!(
        "{} is missing: the wechat MCP is incomplete; an OS update (carry_update) puts it back",
        b.display()
    ))
}

/// Who owns files/, when that is someone else than this process may act for (root).
fn owner(dir: &Path) -> Option<(u32, u32)> {
    use std::os::unix::fs::MetadataExt;
    if unsafe { libc::geteuid() } != 0 {
        return None;
    }
    let m = std::fs::metadata(dir.parent()?).ok()?;
    Some((m.uid(), m.gid()))
}

/// Give the folder to its user. Only while the daemon is down: it checks who owns its files.
fn own(p: &Path, uid: u32, gid: u32) {
    let _ = std::os::unix::fs::lchown(p, Some(uid), Some(gid));
    if p.is_dir() && !p.is_symlink() {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            own(&e.path(), uid, gid);
        }
    }
}

/// Path segments and query values.
pub fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// What the daemon says went wrong, in words the model can act on.
pub fn explain(status: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let err = v.get("error").unwrap_or(&v);
    let code = ["code", "error"]
        .iter()
        .find_map(|k| err.get(k).and_then(Value::as_str))
        .or(err.as_str())
        .unwrap_or("");
    let message = err.get("message").and_then(Value::as_str).unwrap_or("");
    let what = match (code.is_empty(), message.is_empty()) {
        (false, false) if code != message => format!("{message} ({code})"),
        (_, false) => message.to_string(),
        (false, true) => code.replace('_', " "),
        (true, true) => format!("HTTP {status}"),
    };
    match status {
        401 | 403 => format!("the WeChat daemon refused it: {what}"),
        404 => format!("not found on WeChat here: {what}"),
        _ => what,
    }
}

impl Hub {
    pub fn new(dir: &Path) -> Hub {
        Hub {
            dir: dir.to_path_buf(),
            account: std::env::var("BIA_WECHAT_ACCOUNT").unwrap_or_else(|_| ACCOUNT.into()),
            live: Mutex::new(None),
            next_key: AtomicU64::new(1),
        }
    }

    /// (host:port, token) of the running daemon, starting it when it is down.
    pub fn ensure(&self) -> Result<(String, String), String> {
        let mut g = self.live.lock().unwrap();
        if let Some(l) = g.as_mut() {
            let up = match l.child.as_mut() {
                Some(c) => matches!(c.try_wait(), Ok(None)),
                None => true,
            };
            if up {
                return Ok((l.addr.clone(), l.token.clone()));
            }
            eprintln!("bia-wechat WRN the WeChat daemon stopped; starting it again");
        }
        // after a restart of this MCP the daemon before may still be closing its databases
        let end = Instant::now() + Duration::from_secs(20);
        let l = loop {
            match self.start() {
                Err(e) if e.contains("already owned") && Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(500));
                }
                r => break r?,
            }
        };
        let out = (l.addr.clone(), l.token.clone());
        *g = Some(l);
        Ok(out)
    }

    fn start(&self) -> Result<Live, String> {
        if let (Ok(addr), Ok(file)) = (
            std::env::var("BIA_WECHAT_HUB"),
            std::env::var("BIA_WECHAT_TOKEN_FILE"),
        ) {
            let token = std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?;
            return Ok(Live {
                addr: addr
                    .trim_start_matches("http://")
                    .trim_end_matches('/')
                    .into(),
                token: token.trim().into(),
                child: None,
            });
        }
        let bin = wx()?;
        let data = self.dir.join("hub");
        let mut cmd = Command::new(&bin);
        // It takes only files of the user it runs as, and bia's backups must be able to read
        // them: so it runs as the owner of files/, not as root like this MCP.
        if let Some((uid, gid)) = owner(&self.dir) {
            use std::os::unix::process::CommandExt;
            std::fs::create_dir_all(&data).map_err(|e| format!("{}: {e}", data.display()))?;
            own(&self.dir, uid, gid);
            cmd.uid(uid).gid(gid).env("HOME", &self.dir);
        }
        let mut child = cmd
            .args([
                "serve",
                "--json",
                "--exit-with-parent",
                "--listen",
                "127.0.0.1:0",
                "--data-dir",
            ])
            .arg(&data)
            // the speech libraries of this MCP are not for it
            .env_remove("LD_LIBRARY_PATH")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("start {}: {e}", bin.display()))?;
        let stderr = child.stderr.take().ok_or("no stderr")?;
        let (tx, rx) = mpsc::channel::<Result<String, String>>();
        let _ = std::thread::Builder::new()
            .name("wx-log".into())
            .spawn(move || {
                let mut last = String::new();
                let mut told = false;
                for line in BufReader::new(stderr).lines() {
                    let Ok(line) = line else { break };
                    // {"listen":"127.0.0.1:35517","state":"ready",…}
                    if !told {
                        if let Some(l) = serde_json::from_str::<Value>(&line)
                            .ok()
                            .filter(|v| v["state"] == "ready")
                            .and_then(|v| v["listen"].as_str().map(String::from))
                        {
                            told = true;
                            let _ = tx.send(Ok(l));
                            continue;
                        }
                    }
                    eprintln!("wx: {line}");
                    last = line;
                }
                if !told {
                    let _ = tx.send(Err(last));
                }
            });
        // a big history opens slowly on a small machine
        let addr = match rx.recv_timeout(Duration::from_secs(90)) {
            Ok(Ok(a)) => a,
            other => {
                let _ = child.kill();
                let _ = child.wait();
                let why = match other {
                    Ok(Err(line)) if !line.is_empty() => line,
                    _ => "no answer".into(),
                };
                return Err(format!("the WeChat daemon did not start: {why}"));
            }
        };
        let token = std::fs::read_to_string(data.join("api-token"))
            .map_err(|e| format!("the WeChat daemon's token: {e}"))?;
        Ok(Live {
            addr,
            token: token.trim().into(),
            child: Some(child),
        })
    }

    /// End the daemon: it closes its databases itself, and is killed only when it hangs.
    pub fn stop(&self) {
        let Some(mut l) = self.live.lock().unwrap().take() else {
            return;
        };
        let Some(child) = l.child.as_mut() else {
            return;
        };
        unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
        let end = Instant::now() + Duration::from_secs(15);
        while Instant::now() < end {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = child.kill();
        let _ = child.wait();
    }

    /// `~/x` is the account's `/v1/accounts/<account>/x`.
    fn path(&self, p: &str) -> String {
        match p.strip_prefix('~') {
            Some(rest) => format!("/v1/accounts/{}{rest}", enc(&self.account)),
            None => p.to_string(),
        }
    }

    pub fn account(&self) -> &str {
        &self.account
    }

    /// An idempotency key: the daemon does the work of one key once.
    pub fn key(&self) -> String {
        format!(
            "bia-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
            self.next_key.fetch_add(1, Ordering::SeqCst)
        )
    }

    fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<(&str, Vec<u8>)>,
        timeout: Option<Duration>,
    ) -> Result<Resp, String> {
        let (addr, token) = self.ensure()?;
        let (kind, bytes) = body.unwrap_or(("application/json", Vec::new()));
        let mut req = ureq::http::Request::builder()
            .method(method)
            .uri(format!("http://{addr}{}", self.path(path)))
            .header("Authorization", format!("Bearer {token}"));
        if matches!(method, "POST" | "PUT" | "PATCH" | "DELETE") {
            req = req.header("Idempotency-Key", self.key());
        }
        if !bytes.is_empty() {
            req = req.header("Content-Type", kind);
        }
        let a = agent(timeout);
        let sent = if method == "GET" {
            a.run(req.body(()).map_err(|e| e.to_string())?)
        } else {
            let req = req.body(bytes).map_err(|e| e.to_string())?;
            // DELETE with a body (group members, an account)
            let req = a
                .configure_request(req)
                .allow_non_standard_methods(true)
                .build();
            a.run(req)
        };
        sent.map_err(|e| format!("the WeChat daemon did not answer: {e}"))
    }

    fn checked(mut r: Resp) -> Result<Resp, String> {
        let status = r.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(r);
        }
        let text = r.body_mut().read_to_string().unwrap_or_default();
        Err(explain(status, &text))
    }

    fn value(mut r: Resp) -> Result<Value, String> {
        let text = r
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_string()
            .map_err(|e| e.to_string())?;
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text).map_err(|e| format!("the WeChat daemon answered: {e}"))
    }

    const WAIT: Option<Duration> = Some(Duration::from_secs(60));

    pub fn get(&self, path: &str) -> Result<Value, String> {
        Self::value(Self::checked(self.request(
            "GET",
            path,
            None,
            Self::WAIT,
        )?)?)
    }

    /// Like get, but None when the daemon has no such thing (404).
    pub fn find(&self, path: &str) -> Result<Option<Value>, String> {
        let r = self.request("GET", path, None, Self::WAIT)?;
        if r.status().as_u16() == 404 {
            return Ok(None);
        }
        Self::value(Self::checked(r)?).map(Some)
    }

    pub fn send(&self, method: &str, path: &str, body: Value) -> Result<Value, String> {
        let bytes = if body.is_null() {
            Vec::new()
        } else {
            body.to_string().into_bytes()
        };
        let r = self.request(method, path, Some(("application/json", bytes)), Self::WAIT)?;
        Self::value(Self::checked(r)?)
    }

    pub fn put_bytes(&self, path: &str, mime: &str, bytes: Vec<u8>) -> Result<Value, String> {
        let r = self.request("PUT", path, Some((mime, bytes)), Self::WAIT)?;
        Self::value(Self::checked(r)?)
    }

    /// Body bytes and content type of a small file (a QR code).
    pub fn bytes(&self, path: &str) -> Result<(Vec<u8>, String), String> {
        let mut r = Self::checked(self.request("GET", path, None, Self::WAIT)?)?;
        let mime = mime_of(&r);
        let b = r.body_mut().read_to_vec().map_err(|e| e.to_string())?;
        Ok((b, mime))
    }

    /// Save a file; its content type.
    pub fn fetch(&self, path: &str, dest: &Path) -> Result<String, String> {
        let limit = Some(Duration::from_secs(15 * 60));
        let r = Self::checked(self.request("GET", path, None, limit)?)?;
        let mime = mime_of(&r);
        if let Some(d) = dest.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        let mut part = dest.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let save = || -> std::io::Result<()> {
            let mut f = std::fs::File::create(&part)?;
            std::io::copy(&mut r.into_body().into_reader(), &mut f)?;
            f.flush()?;
            std::fs::rename(&part, dest)
        };
        save().map_err(|e| {
            let _ = std::fs::remove_file(&part);
            format!("{}: {e}", dest.display())
        })?;
        Ok(mime)
    }

    /// Stage a file for a send; the source id.
    pub fn upload(&self, file: &Path) -> Result<String, String> {
        const LIMIT: u64 = 512 << 20;
        let size = std::fs::metadata(file)
            .map_err(|e| format!("{}: {e}", file.display()))?
            .len();
        if size > LIMIT {
            return Err(format!(
                "{} is {} MB; WeChat takes files up to 512 MB here",
                file.display(),
                size >> 20
            ));
        }
        let name: String = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .chars()
            .map(|c| {
                if matches!(c, '"' | '\r' | '\n' | '\\') {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let (addr, token) = self.ensure()?;
        let edge = format!("bia{}", self.key().replace('-', ""));
        let head = format!(
            "--{edge}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
        );
        let tail = format!("\r\n--{edge}--\r\n");
        let f = std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut body = head.as_bytes().chain(f.take(size)).chain(tail.as_bytes());
        let r = agent(Some(Duration::from_secs(15 * 60)))
            .post(format!("http://{addr}{}", self.path("~/uploads")))
            .header("Authorization", format!("Bearer {token}"))
            .header(
                "Content-Type",
                format!("multipart/form-data; boundary={edge}"),
            )
            .header(
                "Content-Length",
                (head.len() as u64 + size + tail.len() as u64).to_string(),
            )
            .send(ureq::SendBody::from_reader(&mut body))
            .map_err(|e| format!("the WeChat daemon did not take {name}: {e}"))?;
        let v = Self::value(Self::checked(r)?)?;
        ["sourceId", "id"]
            .iter()
            .find_map(|k| v.get(k).and_then(Value::as_str))
            .map(String::from)
            .ok_or_else(|| format!("the WeChat daemon gave no id for {name}"))
    }

    /// Poll `path` (an operation, send or job) until `done` says so or the time is up.
    pub fn poll(
        &self,
        path: &str,
        timeout: Duration,
        done: impl Fn(&Value) -> bool,
    ) -> Result<Value, String> {
        let end = Instant::now() + timeout;
        let mut nap = Duration::from_millis(100);
        loop {
            let v = self.get(path)?;
            if done(&v) {
                return Ok(v);
            }
            if Instant::now() >= end {
                return Err(format!(
                    "WeChat has not finished it after {}s (state {}); it goes on in the background, so check before doing it again",
                    timeout.as_secs(),
                    v["state"].as_str().unwrap_or("unknown")
                ));
            }
            std::thread::sleep(nap);
            nap = (nap * 2).min(Duration::from_secs(1));
        }
    }

    /// Start an operation and wait until WeChat has done it.
    pub fn operation(&self, method: &str, path: &str, body: Value) -> Result<Value, String> {
        let op = self.send(method, path, body)?;
        let id = op["id"].as_str().unwrap_or("").to_string();
        let ended = |v: &Value| terminal(s_state(v));
        let op = if ended(&op) || id.is_empty() {
            op
        } else {
            self.poll(
                &format!("~/account-operations/{}", enc(&id)),
                Duration::from_secs(120),
                ended,
            )?
        };
        match op["state"].as_str().unwrap_or("succeeded") {
            "succeeded" => Ok(op["result"].clone()),
            "needs_review" => Err(format!(
                "WeChat did not confirm it, so it may or may not have happened: check before doing it again{}",
                reason(&op)
            )),
            state => Err(format!("WeChat did not do it: {state}{}", reason(&op))),
        }
    }

    /// Follow the account's event log from `after` (or from now) until the stream ends.
    pub fn follow(
        &self,
        after: Option<&str>,
        mut on: impl FnMut(&str, Value),
    ) -> Result<(), String> {
        let q = match after {
            Some(c) => format!("after={}", enc(c)),
            None => "newest=true".into(),
        };
        let r = self.request("GET", &format!("~/events/stream?{q}"), None, None)?;
        if r.status().as_u16() == 410 {
            return Err("event_cursor_expired".into());
        }
        let r = Self::checked(r)?;
        let (mut id, mut data) = (String::new(), String::new());
        for line in BufReader::new(r.into_body().into_reader()).lines() {
            let line = line.map_err(|e| e.to_string())?;
            if line.is_empty() {
                if !data.is_empty() {
                    if let Ok(v) = serde_json::from_str::<Value>(&data) {
                        on(&id, v);
                    }
                    data.clear();
                }
            } else if let Some(x) = line.strip_prefix("id:") {
                id = x.trim().to_string();
            } else if let Some(x) = line.strip_prefix("data:") {
                data.push_str(x.trim_start());
            }
        }
        Ok(())
    }

    /// Register the account with the daemon (nothing happens when it is there).
    pub fn create_account(&self) -> Result<(), String> {
        if self.get("~").is_ok() {
            return Ok(());
        }
        self.send("POST", "/v1/accounts", json!({"id": self.account}))
            .map(|_| ())
    }
}

fn s_state(v: &Value) -> &str {
    v["state"].as_str().unwrap_or("")
}

/// An operation, send or job in this state does not move on.
pub fn terminal(state: &str) -> bool {
    matches!(
        state,
        "succeeded"
            | "accepted"
            | "failed"
            | "cancelled"
            | "expired"
            | "rejected"
            | "needs_login"
            | "needs_review"
            | "approval_required"
            | "challenge_required"
    )
}

fn mime_of(r: &Resp) -> String {
    r.headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .unwrap_or("")
        .trim()
        .to_string()
}

/// `: why` of a failed operation, send or job.
pub fn reason(v: &Value) -> String {
    let r = &v["result"];
    let why = [
        &v["reason"],
        &v["errorCode"],
        &r["message"],
        &r["errorMessage"],
        &r["reason"],
        &r["errorCode"],
        &r["code"],
        &r["error"],
    ]
    .iter()
    .find_map(|x| x.as_str().filter(|s| !s.is_empty()))
    .unwrap_or("");
    if why.is_empty() {
        String::new()
    } else {
        format!(" ({})", why.replace('_', " "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_say_what_happened() {
        assert_eq!(
            explain(409, r#"{"error":{"code":"busy","message":"A call is on"}}"#),
            "A call is on (busy)"
        );
        assert_eq!(explain(400, r#"{"code":"not_a_friend"}"#), "not a friend");
        assert_eq!(explain(500, "x"), "HTTP 500");
        assert_eq!(enc("a b@chatroom/é"), "a%20b%40chatroom%2F%C3%A9");
        assert_eq!(reason(&json!({"result": {"errorCode": "x_y"}})), " (x y)");
        assert_eq!(reason(&json!({})), "");
    }
}
