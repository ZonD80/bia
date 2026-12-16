//! `bia-bridge brain`: lend a bia the local model of this computer (bllm).
//!
//! The bia runs on a server; this computer (at home, behind a router) runs a model server
//! with an OpenAI-style API (Strata, Ollama, LM Studio, llama-server). This side dials the
//! bia's `/ws/brain` and stays connected; the bia sends its model requests over that link
//! and this side passes them to the local server and streams the answers back. Nothing here
//! listens: the router needs no open port.
//!
//! Pairing: root asks bia (web_bllm_pair) and gets a one-time code and the bia's CA
//! fingerprint. The first connection checks that the bia's CA signed this very TLS channel
//! before it sends the code, so the code reaches only that bia. The bia then issues a
//! certificate with role `brain` for the key made here: it opens this link and nothing else.
//!
//! Only `POST /v1/chat/completions` and `GET /v1/models` ever reach the local server, and
//! only at the one address this side was given (or found).
//!
//! Files: `<bridge home>/brain/<bia>/` with brain.json, key.pem, cert.pem, ca.pem,
//! status.json.
use crate::link::{self, Ws};
use crate::profile::{home, now_secs, valid_name};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PROTO: u64 = 1;
/// Where local model servers usually listen: Strata and llama-server, Ollama, LM Studio.
const PORTS: &[u16] = &[8080, 11434, 1234];
const ALLOWED: &[(&str, &str)] = &[("POST", "/v1/chat/completions"), ("GET", "/v1/models")];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Conf {
    /// The bia's name here (a folder name).
    pub name: String,
    pub url: String,
    pub ca_sha256: String,
    /// The identity the bia gave this computer (`brain-<name>`); empty until paired.
    #[serde(default)]
    pub identity: String,
    /// What to call this computer when pairing.
    #[serde(default)]
    pub computer: String,
    /// The pairing code, until it is used.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// The local model server (`http://127.0.0.1:8080`); empty = look on the usual ports.
    #[serde(default)]
    pub to: String,
    /// The local server's API key, if it wants one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub upstream_key: String,
}

fn root() -> PathBuf {
    home().join("brain")
}

impl Conf {
    fn dir(&self) -> PathBuf {
        root().join(&self.name)
    }
    fn path(&self, f: &str) -> PathBuf {
        self.dir().join(f)
    }
    fn save(&self) -> Result<()> {
        std::fs::create_dir_all(self.dir())?;
        let tmp = self.path("brain.json.tmp");
        // the pairing code and the upstream key are secrets
        bia_pki::write_private(&tmp, &serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, self.path("brain.json"))?;
        Ok(())
    }
    fn load(name: &str) -> Result<Conf> {
        let b = std::fs::read(root().join(name).join("brain.json"))
            .with_context(|| format!("no bia called {name} here (bia-bridge brain status)"))?;
        Ok(serde_json::from_slice(&b)?)
    }
    fn all() -> Vec<Conf> {
        let mut v: Vec<Conf> = std::fs::read_dir(root())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Conf::load(&e.file_name().to_string_lossy()).ok())
            .collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }
    fn read(&self, f: &str) -> Result<String> {
        std::fs::read_to_string(self.path(f)).with_context(|| format!("{}: {f} missing", self.name))
    }
    fn paired(&self) -> bool {
        self.path("cert.pem").is_file()
    }
    fn status(&self, v: Value) {
        let _ = std::fs::write(self.path("status.json"), v.to_string());
    }
}

fn log(c: &Conf, msg: &str) {
    eprintln!("bia-bridge brain [{}]: {msg}", c.name);
}

// ---- commands ----

pub struct PairArgs<'a> {
    pub url: &'a str,
    pub code: &'a str,
    pub ca_sha256: &'a str,
    pub name: Option<&'a str>,
    pub computer: Option<&'a str>,
    pub to: Option<&'a str>,
    pub upstream_key: Option<&'a str>,
}

/// Save what pairing needs (the code is used on the first connection).
pub fn setup(a: PairArgs) -> Result<Conf> {
    let url = if a.url.starts_with("https://") {
        a.url.trim_end_matches('/').to_string()
    } else {
        format!("https://{}", a.url.trim_end_matches('/'))
    };
    let pin = a.ca_sha256.trim().to_ascii_lowercase().replace(':', "");
    if pin.len() != 64 || !pin.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("--ca-sha256 must be the bia's CA fingerprint (64 hex digits), as bia gave it");
    }
    if a.code.trim().is_empty() {
        bail!("--code is the pairing code bia gave (web_bllm_pair)");
    }
    let name = match a.name {
        Some(n) => n.to_string(),
        None => bia_pki::client::split_url(&url)?.0.replace(':', "-"),
    };
    if !valid_name(&name) {
        bail!("{name:?} is not a usable name; pass --as <name>");
    }
    if let Some(to) = a.to {
        upstream_addr(to)?;
    }
    // the CA, checked against the fingerprint root got from bia
    let (ca, _) = link::fetch_ca(&url, Some(&pin))?;
    let computer = a
        .computer
        .map(str::to_string)
        .or_else(hostname)
        .unwrap_or_else(|| "home".into());
    let c = Conf {
        name,
        url,
        ca_sha256: pin,
        identity: String::new(),
        computer,
        code: a.code.trim().to_string(),
        to: a.to.unwrap_or("").trim_end_matches('/').to_string(),
        upstream_key: a.upstream_key.unwrap_or("").to_string(),
    };
    std::fs::create_dir_all(c.dir())?;
    // a new pairing: the old key and certificate go
    for f in ["key.pem", "cert.pem"] {
        let _ = std::fs::remove_file(c.path(f));
    }
    std::fs::write(c.path("ca.pem"), ca)?;
    let (key, csr) = bia_pki::new_key_csr("brain")?;
    bia_pki::write_private(&c.path("key.pem"), key.as_bytes())?;
    std::fs::write(c.path("csr.pem"), csr)?;
    c.save()?;
    Ok(c)
}

fn hostname() -> Option<String> {
    let h = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| {
            std::process::Command::new("hostname")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        })?;
    let h = h.split('.').next().unwrap_or("").to_string();
    (!h.is_empty()).then_some(h)
}

/// Serve every bia set up here (or just `only`) until stopped.
pub fn run(only: Option<&str>) -> Result<()> {
    let confs = match only {
        Some(n) => vec![Conf::load(n)?],
        None => Conf::all(),
    };
    if confs.is_empty() {
        bail!("no bia set up here yet: bia-bridge brain https://<bia> --code <code> --ca-sha256 <fingerprint> (ask bia: it gives both)");
    }
    let handles: Vec<_> = confs
        .into_iter()
        .map(|c| std::thread::spawn(move || serve_forever(c)))
        .collect();
    for h in handles {
        let _ = h.join();
    }
    Ok(())
}

pub fn status_text() -> String {
    let all = Conf::all();
    if all.is_empty() {
        return "no bia set up for brain here".into();
    }
    all.iter()
        .map(|c| {
            let s: Value = std::fs::read(c.path("status.json"))
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or(Value::Null);
            format!(
                "{} ({}): {}{}; local server {}{}",
                c.name,
                c.url,
                if c.paired() {
                    format!("paired as {}", c.identity)
                } else {
                    "not paired yet".into()
                },
                match s["state"].as_str() {
                    Some(st) => format!(", {st} ({})", s["at"].as_str().unwrap_or("")),
                    None => String::new(),
                },
                if c.to.is_empty() {
                    "found on ports 8080/11434/1234"
                } else {
                    &c.to
                },
                s["error"]
                    .as_str()
                    .filter(|e| !e.is_empty())
                    .map(|e| format!("; last error: {e}"))
                    .unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn forget(name: Option<&str>) -> Result<String> {
    let c = match name {
        Some(n) => Conf::load(n)?,
        None => {
            let mut all = Conf::all();
            match all.len() {
                0 => bail!("no bia set up for brain here"),
                1 => all.remove(0),
                _ => bail!("several bias here; choose one with --bia <name>"),
            }
        }
    };
    std::fs::remove_dir_all(c.dir())?;
    Ok(format!(
        "{} forgotten here (bia keeps the certificate until root revokes it: web_pki_revoke)",
        c.name
    ))
}

// ---- starting at login ----

const LABEL: &str = "com.ownbia.bia-bridge-brain";

pub fn install() -> Result<String> {
    let exe = std::env::current_exe()?.to_string_lossy().to_string();
    if Conf::all().is_empty() {
        bail!("pair a bia first: bia-bridge brain https://<bia> --code <code> --ca-sha256 <fingerprint>");
    }
    let hm = std::env::var("HOME").unwrap_or_default();
    if cfg!(target_os = "macos") {
        let dir = PathBuf::from(&hm).join("Library/LaunchAgents");
        std::fs::create_dir_all(&dir)?;
        let plist = dir.join(format!("{LABEL}.plist"));
        let log = root().join("brain.log").to_string_lossy().to_string();
        std::fs::write(
            &plist,
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{LABEL}</string>
<key>ProgramArguments</key><array><string>{}</string><string>brain</string><string>run</string></array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><true/>
<key>StandardErrorPath</key><string>{}</string>
</dict></plist>
"#,
                xml(&exe),
                xml(&log)
            ),
        )?;
        let _ = std::process::Command::new("launchctl")
            .args(["unload", &plist.to_string_lossy()])
            .output();
        let o = std::process::Command::new("launchctl")
            .args(["load", "-w", &plist.to_string_lossy()])
            .output()?;
        if !o.status.success() {
            bail!("launchctl load: {}", String::from_utf8_lossy(&o.stderr).trim());
        }
        Ok(format!("starts at every login (launchd {LABEL}); log: {log}"))
    } else if cfg!(windows) {
        let o = std::process::Command::new("schtasks")
            .args([
                "/Create",
                "/F",
                "/SC",
                "ONLOGON",
                "/TN",
                "bia-bridge brain",
                "/TR",
                &format!("\"{exe}\" brain run"),
            ])
            .output()?;
        if !o.status.success() {
            bail!("schtasks: {}", String::from_utf8_lossy(&o.stderr).trim());
        }
        let _ = std::process::Command::new("schtasks")
            .args(["/Run", "/TN", "bia-bridge brain"])
            .output();
        Ok("starts at every login (Task Scheduler: bia-bridge brain)".into())
    } else {
        let dir = std::env::var("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(&hm).join(".config"))
            .join("systemd/user");
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join("bia-bridge-brain.service"),
            format!(
                "[Unit]\nDescription=bia-bridge brain: lend bia this computer's local model\nAfter=network-online.target\n\n[Service]\nExecStart={exe} brain run\nRestart=always\nRestartSec=10\n\n[Install]\nWantedBy=default.target\n"
            ),
        )?;
        let o = std::process::Command::new("systemctl")
            .args(["--user", "enable", "--now", "bia-bridge-brain.service"])
            .output()?;
        if !o.status.success() {
            bail!("systemctl --user: {}", String::from_utf8_lossy(&o.stderr).trim());
        }
        Ok("starts at every login (systemd --user bia-bridge-brain; `loginctl enable-linger` keeps it running without a login)".into())
    }
}

pub fn uninstall() -> Result<String> {
    if cfg!(target_os = "macos") {
        let plist = PathBuf::from(std::env::var("HOME").unwrap_or_default())
            .join(format!("Library/LaunchAgents/{LABEL}.plist"));
        let _ = std::process::Command::new("launchctl")
            .args(["unload", "-w", &plist.to_string_lossy()])
            .output();
        let _ = std::fs::remove_file(plist);
    } else if cfg!(windows) {
        let _ = std::process::Command::new("schtasks")
            .args(["/Delete", "/F", "/TN", "bia-bridge brain"])
            .output();
    } else {
        let _ = std::process::Command::new("systemctl")
            .args(["--user", "disable", "--now", "bia-bridge-brain.service"])
            .output();
    }
    Ok("no longer starts at login".into())
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

// ---- the link ----

fn serve_forever(mut c: Conf) {
    let mut wait = 2u64;
    loop {
        let started = std::time::Instant::now();
        match session(&mut c) {
            Ok(reason) => {
                let fatal = matches!(reason.as_str(), "revoked" | "role" | "code" | "csr");
                let msg = match reason.as_str() {
                    "revoked" => "bia revoked this computer's certificate: pair again (ask bia for a new code)".to_string(),
                    "code" => "bia refused the pairing code (used, lapsed or replaced): ask bia for a new one".to_string(),
                    "replaced" => "another computer took over as bia's brain".to_string(),
                    r => format!("bia closed the link ({r})"),
                };
                log(&c, &msg);
                c.status(json!({"state": "disconnected", "at": stamp(), "error": msg}));
                if fatal {
                    return;
                }
            }
            Err(e) => {
                let msg = format!("{e:#}");
                log(&c, &msg);
                c.status(json!({"state": "disconnected", "at": stamp(), "error": msg}));
            }
        }
        if started.elapsed() > Duration::from_secs(60) {
            wait = 2;
        }
        std::thread::sleep(Duration::from_secs(wait));
        wait = (wait * 2).min(60);
    }
}

fn stamp() -> String {
    format!("unix {}", now_secs())
}

struct Conn {
    tls: link::tlspipe::SharedTls,
    w: Mutex<()>,
}

impl Conn {
    fn send(&self, op: u8, b: &[u8]) -> Result<()> {
        let _g = self.w.lock().unwrap();
        let mut t = self.tls.clone();
        t.write_all(&link::frame(op, b))?;
        t.flush()?;
        Ok(())
    }
    fn json(&self, v: &Value) -> Result<()> {
        self.send(1, v.to_string().as_bytes())
    }
}

fn recv_json(ws: &mut Ws) -> Result<Value> {
    loop {
        let (op, b) = ws.recv()?;
        match op {
            1 => return Ok(serde_json::from_slice(&b)?),
            8 => bail!("the bia closed the connection"),
            _ => continue,
        }
    }
}

/// One connection: sign in (or pair), then serve requests. Ok(reason) when the bia said bye.
fn session(c: &mut Conf) -> Result<String> {
    let mut ws = link::ws_connect_path(&c.url, "/ws/brain")?;
    let _ = ws.tls.set_read_timeout(Some(Duration::from_secs(30)));
    let conn = Arc::new(Conn {
        tls: ws.tls.clone(),
        w: Mutex::new(()),
    });
    conn.json(&json!({"t": "hello", "proto": PROTO, "ver": env!("CARGO_PKG_VERSION")}))?;
    let ch = recv_json(&mut ws)?;
    if ch["t"] == "bye" {
        return Ok(ch["reason"].as_str().unwrap_or("").to_string());
    }
    if ch["t"] != "challenge" {
        bail!("unexpected answer from the bia: {}", ch["t"]);
    }
    let ca = c.read("ca.pem")?;
    // this bia's CA signed this TLS channel: only then does anything secret go out
    bia_pki::signin::verify_bind(
        &ca,
        ch["nonce"].as_str().unwrap_or(""),
        &ws.exporter,
        ch["bind"].as_str().unwrap_or(""),
    )
    .context("the server did not prove it is the bia this computer was paired with")?;
    if c.paired() {
        let auth = bia_pki::signin::answer_challenge(
            &ca,
            &c.read("cert.pem")?,
            &c.read("key.pem")?,
            &ws.exporter,
            &ch,
        )?;
        conn.json(&auth)?;
    } else {
        if c.code.is_empty() {
            bail!("not paired and no pairing code: ask bia for one (web_bllm_pair)");
        }
        let csr = c.read("csr.pem")?;
        conn.json(&json!({"t": "pair", "code": c.code, "csr": csr, "name": c.computer}))?;
    }
    let ready = recv_json(&mut ws)?;
    if ready["t"] == "bye" {
        return Ok(ready["reason"].as_str().unwrap_or("").to_string());
    }
    if ready["t"] != "ready" {
        bail!("unexpected answer from the bia: {}", ready["t"]);
    }
    if let Some(cert) = ready["cert"].as_str() {
        std::fs::write(c.path("cert.pem"), cert)?;
        c.code.clear();
        c.identity = ready["identity"].as_str().unwrap_or("").to_string();
        c.save()?;
        let _ = std::fs::remove_file(c.path("csr.pem"));
        log(c, &format!("paired with {} as {}", ready["bia"].as_str().unwrap_or("bia"), c.identity));
    }
    let _ = ws.tls.set_read_timeout(Some(Duration::from_secs(15)));
    let alive = Arc::new(AtomicBool::new(true));
    let upstream = Arc::new(Mutex::new(String::new()));
    // the local server and its models, now and every minute (it may start later, or change)
    {
        let (conn, alive, upstream, c2) = (conn.clone(), alive.clone(), upstream.clone(), c.clone());
        std::thread::spawn(move || {
            let mut last = String::new();
            let mut tick = 0u32;
            while alive.load(Ordering::Relaxed) {
                if tick % 12 == 0 {
                    let (up, models) = discover(&c2);
                    *upstream.lock().unwrap() = up.clone();
                    let v = json!({"t": "models", "upstream": up, "models": models});
                    let s = v.to_string();
                    if s != last {
                        if conn.json(&v).is_err() {
                            break;
                        }
                        if models.as_array().is_some_and(|a| a.is_empty()) {
                            log(&c2, "no local model server answers (start Strata, or give --to)");
                        }
                        last = s;
                    }
                }
                if conn.json(&json!({"t": "ping"})).is_err() {
                    break;
                }
                tick += 1;
                std::thread::sleep(Duration::from_secs(5));
            }
        });
    }
    log(c, &format!("connected to {}", c.url));
    c.status(json!({"state": "connected", "at": stamp(), "identity": c.identity}));
    let cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>> = Arc::default();
    let r = (|| -> Result<String> {
        loop {
            let (op, b) = ws.recv()?;
            if op == 8 {
                return Ok("closed".into());
            }
            if op != 1 {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<Value>(&b) else {
                continue;
            };
            let id = v["id"].as_u64().unwrap_or(0);
            match v["t"].as_str().unwrap_or("") {
                "req" => {
                    let stop = Arc::new(AtomicBool::new(false));
                    cancels.lock().unwrap().insert(id, stop.clone());
                    let (conn, up, key, cancels) = (
                        conn.clone(),
                        upstream.lock().unwrap().clone(),
                        c.upstream_key.clone(),
                        cancels.clone(),
                    );
                    std::thread::spawn(move || {
                        let method = v["method"].as_str().unwrap_or("POST").to_string();
                        let path = v["path"].as_str().unwrap_or("").to_string();
                        let body = v["body"].as_str().unwrap_or("").as_bytes().to_vec();
                        let err = handle(&conn, id, &up, &key, &method, &path, &body, &stop)
                            .err()
                            .map(|e| format!("{e:#}"));
                        let mut end = json!({"t": "end", "id": id});
                        if let Some(e) = err {
                            end["error"] = json!(e);
                        }
                        let _ = conn.json(&end);
                        cancels.lock().unwrap().remove(&id);
                    });
                }
                "cancel" => {
                    if let Some(s) = cancels.lock().unwrap().get(&id) {
                        s.store(true, Ordering::Relaxed);
                    }
                }
                "bye" => return Ok(v["reason"].as_str().unwrap_or("").to_string()),
                _ => {}
            }
        }
    })();
    alive.store(false, Ordering::Relaxed);
    for s in cancels.lock().unwrap().values() {
        s.store(true, Ordering::Relaxed);
    }
    ws.tls.shutdown();
    r
}

// ---- the local model server ----

/// `http://host:port` → (host, port). Only plain HTTP: it is this computer or its LAN.
fn upstream_addr(url: &str) -> Result<(String, u16)> {
    let rest = url
        .trim()
        .strip_prefix("http://")
        .ok_or_else(|| anyhow!("--to must be http://host:port (the local model server)"))?;
    let hostport = rest.split('/').next().unwrap_or("");
    let (h, p) = match hostport.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => {
            (h.trim_matches(['[', ']']).to_string(), p.parse().context("port")?)
        }
        _ => (hostport.to_string(), 80),
    };
    if h.is_empty() {
        bail!("--to has no host");
    }
    Ok((h, p))
}

/// The local server and its models: (base url, [{id, ctx}]).
fn discover(c: &Conf) -> (String, Value) {
    let tries: Vec<String> = if c.to.is_empty() {
        PORTS.iter().map(|p| format!("http://127.0.0.1:{p}")).collect()
    } else {
        vec![c.to.clone()]
    };
    for base in tries {
        if let Ok((200, body)) = get(&base, "/v1/models", &c.upstream_key) {
            if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                return (base, models_of(&v));
            }
        }
    }
    (c.to.clone(), json!([]))
}

/// Model ids and context windows from a `/v1/models` answer (OpenAI shape; the context
/// field differs per server).
fn models_of(v: &Value) -> Value {
    let list = v["data"].as_array().or_else(|| v["models"].as_array());
    let out: Vec<Value> = list
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"].as_str().or_else(|| m["name"].as_str())?;
            let ctx = [
                &m["context_length"],
                &m["context_window"],
                &m["max_model_len"],
                &m["max_context_length"],
                &m["n_ctx"],
                &m["meta"]["n_ctx"],
                &m["meta"]["n_ctx_train"],
            ]
            .iter()
            .find_map(|x| x.as_u64())
            .unwrap_or(0);
            Some(json!({"id": id, "ctx": ctx}))
        })
        .collect();
    json!(out)
}

fn open(base: &str) -> Result<TcpStream> {
    let (h, p) = upstream_addr(base)?;
    let addr = (h.as_str(), p)
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| anyhow!("{h}: no address"))?;
    let s = TcpStream::connect_timeout(&addr, Duration::from_secs(3))
        .with_context(|| format!("the local model server at {base} does not answer"))?;
    let _ = s.set_nodelay(true);
    Ok(s)
}

fn request_head(base: &str, method: &str, path: &str, key: &str, body: &[u8]) -> String {
    let host = base.trim_start_matches("http://").split('/').next().unwrap_or("");
    let mut h = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: bia-bridge\r\nAccept: */*\r\nConnection: close\r\n"
    );
    if !key.is_empty() {
        h += &format!("Authorization: Bearer {key}\r\n");
    }
    if method == "POST" {
        h += &format!("Content-Type: application/json\r\nContent-Length: {}\r\n", body.len());
    }
    h + "\r\n"
}

/// Status line and headers: (status, content type, chunked).
fn read_head(r: &mut impl BufRead) -> Result<(u16, String, bool)> {
    let mut line = String::new();
    r.read_line(&mut line)?;
    let status: u16 = line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| anyhow!("not an HTTP answer: {}", line.trim()))?;
    let (mut ctype, mut chunked) = ("application/json".to_string(), false);
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            let k = k.trim().to_ascii_lowercase();
            if k == "content-type" {
                ctype = v.trim().to_string();
            } else if k == "transfer-encoding" && v.to_ascii_lowercase().contains("chunked") {
                chunked = true;
            }
        }
    }
    Ok((status, ctype, chunked))
}

/// The body, de-chunked, piece by piece to `each` (false stops).
fn read_body(r: &mut impl BufRead, chunked: bool, each: &mut dyn FnMut(&[u8]) -> bool) -> Result<()> {
    let mut buf = vec![0u8; 16 * 1024];
    if !chunked {
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 || !each(&buf[..n]) {
                return Ok(());
            }
        }
    }
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let size = usize::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16)
            .map_err(|_| anyhow!("bad chunk size {:?}", line.trim()))?;
        if size == 0 {
            return Ok(());
        }
        let mut left = size;
        while left > 0 {
            let n = r.read(&mut buf[..left.min(16 * 1024)])?;
            if n == 0 {
                bail!("the local server stopped mid-answer");
            }
            if !each(&buf[..n]) {
                return Ok(());
            }
            left -= n;
        }
        let mut crlf = String::new();
        r.read_line(&mut crlf)?;
    }
}

fn get(base: &str, path: &str, key: &str) -> Result<(u16, Vec<u8>)> {
    let mut s = open(base)?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    s.write_all(request_head(base, "GET", path, key, b"").as_bytes())?;
    let mut r = BufReader::new(s);
    let (status, _, chunked) = read_head(&mut r)?;
    let mut out = vec![];
    read_body(&mut r, chunked, &mut |b| {
        out.extend_from_slice(b);
        out.len() < 4 << 20
    })?;
    Ok((status, out))
}

/// One request from the bia: pass it to the local server, stream the answer back.
#[allow(clippy::too_many_arguments)]
fn handle(
    conn: &Conn,
    id: u64,
    base: &str,
    key: &str,
    method: &str,
    path: &str,
    body: &[u8],
    stop: &AtomicBool,
) -> Result<()> {
    if !ALLOWED.iter().any(|(m, p)| *m == method && *p == path) {
        bail!("{method} {path} is not passed to the local server");
    }
    if base.is_empty() {
        bail!("no local model server answers on this computer (ports 8080, 11434, 1234)");
    }
    let mut s = open(base)?;
    // a long prompt on a small GPU can take minutes before the first token
    s.set_read_timeout(Some(Duration::from_secs(900)))?;
    s.write_all(request_head(base, method, path, key, body).as_bytes())?;
    s.write_all(body)?;
    s.flush()?;
    let mut r = BufReader::new(s);
    let (status, ctype, chunked) = read_head(&mut r)?;
    conn.json(&json!({"t": "head", "id": id, "status": status, "ctype": ctype}))?;
    let mut sent = Ok(());
    read_body(&mut r, chunked, &mut |b| {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let mut f = Vec::with_capacity(8 + b.len());
        f.extend_from_slice(&id.to_be_bytes());
        f.extend_from_slice(b);
        sent = conn.send(2, &f);
        sent.is_ok()
    })?;
    sent
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(upstream_addr("http://127.0.0.1:8080").unwrap(), ("127.0.0.1".into(), 8080));
        assert_eq!(upstream_addr("http://studio.local/v1").unwrap(), ("studio.local".into(), 80));
        assert_eq!(upstream_addr("http://[::1]:1234").unwrap(), ("::1".into(), 1234));
        assert!(upstream_addr("https://x").is_err());
    }

    #[test]
    fn model_lists() {
        let llama = json!({"data": [{"id": "qwen", "meta": {"n_ctx_train": 262144}}]});
        assert_eq!(models_of(&llama), json!([{"id": "qwen", "ctx": 262144}]));
        let plain = json!({"object": "list", "data": [{"id": "a"}, {"id": "b", "context_length": 32768}]});
        assert_eq!(models_of(&plain), json!([{"id": "a", "ctx": 0}, {"id": "b", "ctx": 32768}]));
    }

    #[test]
    fn chunked_bodies() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6;x=y\r\n world\r\n0\r\n\r\n";
        let mut r = BufReader::new(&raw[..]);
        let (st, ct, ch) = read_head(&mut r).unwrap();
        assert_eq!((st, ct.as_str(), ch), (200, "text/event-stream", true));
        let mut out = vec![];
        read_body(&mut r, ch, &mut |b| {
            out.extend_from_slice(b);
            true
        })
        .unwrap();
        assert_eq!(out, b"hello world");
    }
}
