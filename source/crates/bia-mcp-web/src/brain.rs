//! bllm: thinking on a computer this bia cannot reach.
//!
//! A computer at home (behind a router, no public address) runs a local model server
//! (Strata, Ollama, LM Studio, llama-server: anything with an OpenAI-style
//! `/v1/chat/completions`). `bia-bridge brain` there dials this bia on `/ws/brain` and keeps
//! the link up; this side serves the brain to the agent on `127.0.0.1:4792` (plain HTTP,
//! only this machine) as provider `bllm`, and every request travels the link.
//!
//! The link, bia being the server; text frames are JSON:
//! - C `hello {proto: 1, ver}`, S `challenge {nonce, bind}` (this bia's CA signs the TLS
//!   channel: the home side checks it against the CA it pinned before it says anything more)
//! - C `auth {chain, ts, sig}` with its brain key, or the first time `pair {code, csr, name}`
//!   with the one-time pairing code root got from web_bllm_pair
//! - S `ready {bia, identity, cert?}` (`cert`: the new certificate after a pairing)
//! - C `models {models: [{id, ctx}], upstream}`, again whenever they change
//! - S `req {id, method, path, body}`; C `head {id, status, ctype}`, then binary frames
//!   `[id u64 BE][bytes]` of the answer as the server streams it, then `end {id, error?}`
//! - S `cancel {id}` when the agent stopped reading
//! - both `ping` every 5 s; 15 s of silence is a dead link. S `bye {reason}`.
//!
//! A key made at pairing has role `brain`: it opens this link and renews itself, nothing
//! else (no chat, no web app). The home side only forwards `POST /v1/chat/completions` and
//! `GET /v1/models` to the one local address it was given.
use crate::bus::{mint_msg_id, Bus, Inbound, CH_WEB, ID_SYSTEM};
use crate::tlspipe::SharedTls;
use bia_pki::Pki;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const PROTO: u64 = 1;
/// Where the agent reaches the brain (`BIA_BLLM_PORT` overrides, for tests).
pub const PROXY_PORT: u16 = 4792;
/// The certificate role of a home computer's key.
pub const ROLE: &str = "brain";
/// A pairing code lasts a day: root runs the command at home when they get there.
const PAIR_TTL_SECS: u64 = 24 * 3600;
const MAX_BODY: usize = 32 << 20;
/// A local model on modest hardware reads a long prompt slowly before the first token.
const FIRST_BYTE_SECS: u64 = 900;
/// Silence in the middle of an answer before it is given up.
const IDLE_SECS: u64 = 300;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `YYYY-MM-DD HH:MM` (UTC) of unix seconds.
pub(crate) fn utc_label(t: u64) -> String {
    let days = (t / 86400) as i64;
    let (h, m) = ((t % 86400) / 3600, (t % 3600) / 60);
    // civil date from days since 1970-01-01 (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(mo <= 2);
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}")
}

pub fn proxy_port() -> u16 {
    std::env::var("BIA_BLLM_PORT")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(PROXY_PORT)
}

enum Ev {
    Head(u16, String),
    Data(Vec<u8>),
    End(Option<String>),
}

#[derive(Clone, Default)]
struct Model {
    id: String,
    ctx: u64,
}

struct Link {
    identity: String,
    /// The certificate it signed in with (a revoke cuts the link).
    serial: String,
    ip: String,
    since: u64,
    tls: SharedTls,
    w: Mutex<()>,
    models: Mutex<Vec<Model>>,
    upstream: Mutex<String>,
    calls: Mutex<HashMap<u64, mpsc::Sender<Ev>>>,
    alive: AtomicBool,
}

impl Link {
    fn send(&self, op: u8, payload: &[u8]) -> std::io::Result<()> {
        let _g = self.w.lock().unwrap();
        let mut t = self.tls.clone();
        crate::server::ws_send(&mut t, op, payload)
    }
    fn json(&self, v: &Value) -> std::io::Result<()> {
        self.send(1, v.to_string().as_bytes())
    }
    fn close(&self) {
        self.alive.store(false, Ordering::Relaxed);
        self.tls.shutdown();
    }
}

struct State {
    bus: Arc<Bus>,
    files: PathBuf,
    cur: Mutex<Option<Arc<Link>>>,
    /// (identity, when it went away) of the last link, for the agent's error.
    last: Mutex<Option<(String, u64)>>,
    next: AtomicU64,
    /// When the last "connected again" notice went to the agent.
    noticed: Mutex<Option<Instant>>,
}

static STATE: OnceLock<State> = OnceLock::new();

/// Start the agent's side: the local proxy. The link comes in through the web server.
pub fn init(files: &Path, bus: Arc<Bus>) {
    let _ = STATE.set(State {
        bus: bus.clone(),
        files: files.to_path_buf(),
        cur: Mutex::new(None),
        last: Mutex::new(None),
        next: AtomicU64::new(1),
        noticed: Mutex::new(None),
    });
    let port = proxy_port();
    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => {
            let _ = std::thread::Builder::new()
                .name("bllm-proxy".into())
                .spawn(move || {
                    for c in l.incoming().flatten() {
                        let _ = std::thread::Builder::new()
                            .name("bllm-req".into())
                            .spawn(move || proxy(c));
                    }
                });
        }
        Err(e) => bus.log(&format!("  bllm: 127.0.0.1:{port} not available ({e})")),
    }
}

fn st() -> Option<&'static State> {
    STATE.get()
}

// ---- pairing codes ----

fn pair_path(files: &Path) -> PathBuf {
    files.join("state").join("web").join("bllm-pair.json")
}

pub(crate) fn sha_hex(b: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, b)
        .as_ref()
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

pub(crate) fn random_code() -> String {
    use ring::rand::SecureRandom;
    const ABC: &[u8] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut b = [0u8; 24];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    b.iter().map(|x| ABC[(*x as usize) % ABC.len()] as char).collect()
}

/// A home computer's name as its identity: `brain-<name>` (never someone's chat identity).
pub fn identity_for(name: &str) -> Result<String, String> {
    let n: String = name
        .trim()
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
        .collect();
    let n = n.trim_matches('-');
    if n.is_empty() || n.len() > 40 {
        return Err("name: 1–40 letters, digits or dashes (e.g. home-pc)".into());
    }
    Ok(if n.starts_with("brain-") {
        n.to_string()
    } else {
        format!("brain-{n}")
    })
}

/// A new one-time pairing code for a home computer called `name` (replaces a waiting one).
pub fn new_pairing(files: &Path, name: &str) -> Result<(String, String, u64), String> {
    let identity = identity_for(name)?;
    let code = random_code();
    let exp = now() + PAIR_TTL_SECS;
    let v = json!({"sha256": sha_hex(code.as_bytes()), "identity": identity, "expires": exp});
    let p = pair_path(files);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    bia_mcp::statefile::write(&p, v.to_string().as_bytes()).map_err(|e| e.to_string())?;
    Ok((code, identity, exp))
}

pub fn cancel_pairing(files: &Path) -> bool {
    let p = pair_path(files);
    let had = p.exists();
    let _ = bia_mcp::statefile::remove(&p);
    had
}

/// The waiting pairing: (identity, expires).
pub fn waiting_pairing(files: &Path) -> Option<(String, u64)> {
    let v: Value = bia_mcp::statefile::read(&pair_path(files))?;
    let exp = v["expires"].as_u64()?;
    (exp > now()).then(|| (v["identity"].as_str().unwrap_or("").to_string(), exp))
}

/// Use the pairing code: the identity it was made for, once.
fn take_pairing(files: &Path, code: &str) -> Option<String> {
    let p = pair_path(files);
    let v: Value = bia_mcp::statefile::read(&p)?;
    let want = v["sha256"].as_str()?;
    let got = sha_hex(code.trim().as_bytes());
    // comparing hashes: timing tells nothing about the code
    if want != got {
        return None;
    }
    let _ = bia_mcp::statefile::remove(&p);
    if v["expires"].as_u64()? <= now() {
        return None;
    }
    v["identity"].as_str().map(str::to_string)
}

// ---- the link ----

/// Someone opened `/ws/brain` (server thread, after `101`).
pub fn accept(tls: SharedTls, mut reader: BufReader<SharedTls>, exporter: [u8; 32], ip: &str) {
    let Some(s) = st() else {
        tls.shutdown();
        return;
    };
    let send = |v: Value| {
        let mut t = tls.clone();
        crate::server::ws_send(&mut t, 1, v.to_string().as_bytes())
    };
    let bye = |reason: &str| {
        let _ = send(json!({"t": "bye", "reason": reason}));
        tls.shutdown();
    };
    let _ = tls.set_read_timeout(Some(Duration::from_secs(30)));
    let frame = |reader: &mut BufReader<SharedTls>| -> Option<Value> {
        match crate::server::ws_recv_max(reader, 256 * 1024) {
            Ok((1, b)) => serde_json::from_slice::<Value>(&b).ok(),
            _ => None,
        }
    };
    let Some(hello) = frame(&mut reader).filter(|v| v["t"] == "hello") else {
        tls.shutdown();
        return;
    };
    if hello["proto"].as_u64() != Some(PROTO) {
        bye("proto");
        return;
    }
    let Ok(pki) = Pki::load_or_create(&s.files) else {
        bye("busy");
        return;
    };
    let nonce = bia_pki::signin::nonce();
    let Ok(bind) = pki.sign_bind(&nonce, &exporter) else {
        bye("busy");
        return;
    };
    if send(json!({"t": "challenge", "proto": PROTO, "nonce": nonce, "bind": bind})).is_err() {
        tls.shutdown();
        return;
    }
    let Some(m) = frame(&mut reader) else {
        bye("auth");
        return;
    };
    let mut cert = None;
    let serial;
    let identity = match m["t"].as_str() {
        Some("auth") => match crate::link::verify_auth(&pki, &m, &nonce, &exporter, ip) {
            Ok(id) if id.role == ROLE => {
                serial = id.serial_hint;
                id.identity
            }
            Ok(_) => {
                bye("role");
                return;
            }
            Err(kind) => {
                s.bus.log(&format!("  bllm: sign-in from {ip} refused ({kind})"));
                bye(if kind == "revoked" { "revoked" } else { "auth" });
                return;
            }
        },
        // The first time: the home side checked our bind against the CA it pinned before
        // it sent the code, so the code went only to this bia, on this connection.
        Some("pair") => {
            let code = m["code"].as_str().unwrap_or("");
            let csr = m["csr"].as_str().unwrap_or("");
            let Some(identity) = take_pairing(&s.files, code) else {
                s.bus.log(&format!("  bllm: pairing from {ip} refused (unknown or used code)"));
                bye("code");
                return;
            };
            match pki.issue_csr(&identity, ROLE, "normal", csr) {
                Ok((pem, meta)) => {
                    let _ = pki.annotate(&meta.serial, "bllm pairing", "", ip);
                    s.bus.log(&format!(
                        "  bllm: {identity} paired from {ip} (certificate {})",
                        &meta.serial[..8.min(meta.serial.len())]
                    ));
                    cert = Some(pem);
                    serial = meta.serial;
                    identity
                }
                Err(e) => {
                    s.bus.log(&format!("  bllm: pairing from {ip} failed: {e:#}"));
                    bye("csr");
                    return;
                }
            }
        }
        _ => {
            bye("auth");
            return;
        }
    };
    let paired = cert.is_some();
    let mut ready = json!({"t": "ready", "proto": PROTO, "bia": pki.agent_name(), "identity": identity});
    if let Some(c) = cert {
        ready["cert"] = json!(c);
    }
    if send(ready).is_err() {
        tls.shutdown();
        return;
    }
    let link = Arc::new(Link {
        identity: identity.clone(),
        serial,
        ip: ip.to_string(),
        since: now(),
        tls: tls.clone(),
        w: Mutex::new(()),
        models: Mutex::new(vec![]),
        upstream: Mutex::new(String::new()),
        calls: Mutex::new(HashMap::new()),
        alive: AtomicBool::new(true),
    });
    // one home brain at a time: the newest wins
    if let Some(old) = s.cur.lock().unwrap().replace(link.clone()) {
        let _ = old.json(&json!({"t": "bye", "reason": "replaced"}));
        old.close();
    }
    s.bus.log(&format!("  bllm: {identity} connected from {ip}"));
    let _ = tls.set_read_timeout(Some(Duration::from_secs(15)));
    {
        let l = link.clone();
        let _ = std::thread::Builder::new()
            .name("bllm-ping".into())
            .spawn(move || {
                while l.alive.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(5));
                    if !l.alive.load(Ordering::Relaxed) || l.json(&json!({"t": "ping"})).is_err() {
                        break;
                    }
                }
            });
    }
    let mut told = false;
    let why = loop {
        let (op, b) = match crate::server::ws_recv_max(&mut reader, 16 << 20) {
            Ok(x) => x,
            Err(e) => break format!("{e}"),
        };
        match op {
            2 if b.len() >= 8 => {
                let id = u64::from_be_bytes(b[..8].try_into().unwrap());
                if let Some(tx) = link.calls.lock().unwrap().get(&id) {
                    let _ = tx.send(Ev::Data(b[8..].to_vec()));
                }
            }
            1 => {
                let Ok(v) = serde_json::from_slice::<Value>(&b) else {
                    continue;
                };
                let id = v["id"].as_u64().unwrap_or(0);
                match v["t"].as_str().unwrap_or("") {
                    "models" => {
                        let list: Vec<Model> = v["models"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(|m| {
                                        Some(Model {
                                            id: m["id"].as_str()?.to_string(),
                                            ctx: m["ctx"].as_u64().unwrap_or(0),
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        *link.models.lock().unwrap() = list;
                        *link.upstream.lock().unwrap() =
                            v["upstream"].as_str().unwrap_or("").to_string();
                        if !told {
                            told = true;
                            connected_notice(s, &link, paired);
                        }
                    }
                    "head" => {
                        if let Some(tx) = link.calls.lock().unwrap().get(&id) {
                            let _ = tx.send(Ev::Head(
                                v["status"].as_u64().unwrap_or(502) as u16,
                                v["ctype"].as_str().unwrap_or("application/json").to_string(),
                            ));
                        }
                    }
                    "end" => {
                        if let Some(tx) = link.calls.lock().unwrap().remove(&id) {
                            let _ = tx.send(Ev::End(v["error"].as_str().map(str::to_string)));
                        }
                    }
                    "bye" => break format!("bye {}", v["reason"].as_str().unwrap_or("")),
                    _ => {}
                }
            }
            8 => break "closed".into(),
            _ => {}
        }
    };
    link.close();
    for (_, tx) in link.calls.lock().unwrap().drain() {
        let _ = tx.send(Ev::End(Some(format!(
            "the link to {} broke ({why})",
            link.identity
        ))));
    }
    let mut cur = s.cur.lock().unwrap();
    if cur.as_ref().is_some_and(|c| Arc::ptr_eq(c, &link)) {
        *cur = None;
        *s.last.lock().unwrap() = Some((identity.clone(), now()));
        s.bus.log(&format!("  bllm: {identity} disconnected ({why})"));
    }
}

/// A certificate was revoked: cut the brain link that signed in with it. Returns 1 or 0.
pub fn close_serial(serial: &str) -> usize {
    let Some(l) = st().and_then(|s| s.cur.lock().unwrap().clone()) else {
        return 0;
    };
    if l.serial.is_empty() || !(l.serial == serial || l.serial.starts_with(serial) || serial.starts_with(&l.serial)) {
        return 0;
    }
    let _ = l.json(&json!({"t": "bye", "reason": "revoked"}));
    l.close();
    1
}

/// The agent's brain now (the first in models.json): (label, provider kind).
fn current_brain(files: &Path) -> (String, String) {
    let m = bia_models::Models::load(&files.join("state").join(bia_models::FILE)).unwrap_or_default();
    m.first().map(|e| (e.label(), e.kind())).unwrap_or_default()
}

/// Whether a bllm brain is among the saved brains (it thought here before).
fn used_before(files: &Path) -> bool {
    let m = bia_models::Models::load(&files.join("state").join(bia_models::FILE)).unwrap_or_default();
    m.models.iter().skip(1).any(|e| e.kind() == "bllm")
}

fn models_line(l: &Link) -> String {
    let m = l.models.lock().unwrap();
    if m.is_empty() {
        return "no models listed yet".into();
    }
    m.iter()
        .map(|m| {
            if m.ctx > 0 {
                format!("{} ({}K context)", m.id, m.ctx / 1024)
            } else {
                m.id.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Tell the agent once a home computer is here, when that changes what it should do: a new
/// pairing, or the brain it used before is back while another one thinks.
fn connected_notice(s: &State, l: &Link, paired: bool) {
    let (brain, kind) = current_brain(&s.files);
    if kind == "bllm" && !paired {
        return;
    }
    let back = !paired && used_before(&s.files);
    if !paired && !back {
        return;
    }
    {
        let mut n = s.noticed.lock().unwrap();
        if !paired && n.is_some_and(|t| t.elapsed() < Duration::from_secs(3600)) {
            return;
        }
        *n = Some(Instant::now());
    }
    let ctx = l.models.lock().unwrap().first().map_or(0, |m| m.ctx);
    let call = if ctx > 0 && ctx < 131072 {
        format!("system_model_use(provider=\"bllm\", ctx={ctx})")
    } else {
        "system_model_use(provider=\"bllm\")".into()
    };
    let text = if paired {
        format!(
            "[bllm] {} paired and connected: bia can think on its local models ({}). Tell root. If root asked bia to think there, switch with {call}; the brain now ({brain}) stays saved and answers whenever that computer is off.",
            l.identity,
            models_line(l),
        )
    } else {
        format!(
            "[bllm] {} is connected again ({}). It was your brain before; you think on {brain} now. Switch back with {call} (or system_model_pick) unless root chose otherwise since.",
            l.identity,
            models_line(l),
        )
    };
    s.bus.push_inbound(Inbound {
        identity: ID_SYSTEM.into(),
        channel: CH_WEB.into(),
        id: mint_msg_id(),
        text,
    });
}

/// For web_bllm_status.
pub fn status_text(files: &Path) -> String {
    let mut out = vec![];
    match st().and_then(|s| s.cur.lock().unwrap().clone()) {
        Some(l) => out.push(format!(
            "connected: {} from {} since {} (UTC), upstream {}; models: {}",
            l.identity,
            l.ip,
            utc_label(l.since),
            l.upstream.lock().unwrap(),
            models_line(&l)
        )),
        None => out.push(match st().and_then(|s| s.last.lock().unwrap().clone()) {
            Some((who, t)) => format!(
                "no home computer connected (the last, {who}, left at {} UTC)",
                utc_label(t)
            ),
            None => "no home computer connected".into(),
        }),
    }
    if let Some((who, exp)) = waiting_pairing(files) {
        out.push(format!(
            "pairing code waiting for {who} until {} UTC",
            utc_label(exp)
        ));
    }
    if let Ok(pki) = Pki::load_or_create(files) {
        let keys: Vec<String> = pki
            .list_issued()
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.role == ROLE && !m.revoked)
            .map(|m| format!("{} (certificate {})", m.identity, m.serial))
            .collect();
        if !keys.is_empty() {
            out.push(format!(
                "paired computers: {} (web_pki_revoke(serial) unpairs one)",
                keys.join(", ")
            ));
        }
    }
    let (p, m) = current_brain(files);
    out.push(format!(
        "your brain: {} {}; provider bllm reaches the home computer through http://127.0.0.1:{}/v1",
        if p.is_empty() { "(none)" } else { &p },
        m,
        proxy_port()
    ));
    out.join("\n")
}

// ---- the agent's side: a small HTTP server on 127.0.0.1 ----

fn respond(c: &mut TcpStream, status: u16, msg: &str) {
    let body = json!({"error": {"message": msg, "type": "bllm"}}).to_string();
    let _ = write!(
        c,
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        if status < 400 { "OK" } else { "Error" },
        body.len()
    );
}

fn not_connected() -> String {
    match st().and_then(|s| s.last.lock().unwrap().clone()) {
        Some((who, t)) => format!(
            "bllm: the home computer is not connected ({who} left at {} UTC)",
            utc_label(t)
        ),
        None => "bllm: no home computer is connected (pair one with web_bllm_pair)".into(),
    }
}

fn proxy(mut c: TcpStream) {
    let _ = c.set_read_timeout(Some(Duration::from_secs(30)));
    let mut r = BufReader::new(match c.try_clone() {
        Ok(x) => x,
        Err(_) => return,
    });
    let mut line = String::new();
    if r.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let (method, path) = (
        parts.next().unwrap_or("").to_string(),
        parts.next().unwrap_or("").to_string(),
    );
    let mut len = 0usize;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
    }
    if len > MAX_BODY {
        respond(&mut c, 413, "request too large");
        return;
    }
    let mut body = vec![0u8; len];
    if r.read_exact(&mut body).is_err() {
        return;
    }
    let path = path.split('?').next().unwrap_or("").trim_end_matches('/').to_string();
    let link = st().and_then(|s| s.cur.lock().unwrap().clone());
    match (method.as_str(), path.as_str()) {
        ("GET", "/v1/models") => {
            let Some(l) = link else {
                respond(&mut c, 503, &not_connected());
                return;
            };
            let data: Vec<Value> = l
                .models
                .lock()
                .unwrap()
                .iter()
                .map(|m| json!({"id": m.id, "object": "model", "owned_by": l.identity, "context_length": m.ctx}))
                .collect();
            let b = json!({"object": "list", "data": data}).to_string();
            let _ = write!(
                c,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
                b.len()
            );
        }
        ("POST", "/v1/chat/completions") => {
            let Some(l) = link else {
                respond(&mut c, 503, &not_connected());
                return;
            };
            // no model named (or "default"): the home computer's first one
            if let Ok(mut v) = serde_json::from_slice::<Value>(&body) {
                let m = v["model"].as_str().unwrap_or("").trim().to_string();
                if m.is_empty() || m == "default" || m == "bllm" {
                    if let Some(first) = l.models.lock().unwrap().first() {
                        v["model"] = json!(first.id);
                        body = v.to_string().into_bytes();
                    }
                }
            }
            forward(&mut c, &l, &path, body);
        }
        _ => respond(&mut c, 404, "bllm serves /v1/chat/completions and /v1/models"),
    }
}

fn forward(c: &mut TcpStream, l: &Arc<Link>, path: &str, body: Vec<u8>) {
    let Some(s) = st() else {
        return;
    };
    let id = s.next.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    l.calls.lock().unwrap().insert(id, tx);
    let req = json!({"t": "req", "id": id, "method": "POST", "path": path, "body": String::from_utf8_lossy(&body)});
    if l.json(&req).is_err() {
        l.calls.lock().unwrap().remove(&id);
        respond(c, 503, &not_connected());
        return;
    }
    let cancel = || {
        l.calls.lock().unwrap().remove(&id);
        let _ = l.json(&json!({"t": "cancel", "id": id}));
    };
    let mut started = false;
    let mut wait = Duration::from_secs(FIRST_BYTE_SECS);
    loop {
        match rx.recv_timeout(wait) {
            Ok(Ev::Head(status, ctype)) if !started => {
                started = true;
                wait = Duration::from_secs(IDLE_SECS);
                // close-delimited: the answer streams as it comes
                if write!(
                    c,
                    "HTTP/1.1 {status} {}\r\nContent-Type: {ctype}\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
                    if status < 400 { "OK" } else { "Error" }
                )
                .and_then(|_| c.flush())
                .is_err()
                {
                    cancel();
                    return;
                }
            }
            Ok(Ev::Head(..)) => {}
            Ok(Ev::Data(b)) => {
                if !started {
                    continue;
                }
                if c.write_all(&b).and_then(|_| c.flush()).is_err() {
                    cancel();
                    return;
                }
            }
            Ok(Ev::End(err)) => {
                if !started {
                    respond(
                        c,
                        502,
                        &format!(
                            "bllm: {} could not answer: {}",
                            l.identity,
                            err.unwrap_or_else(|| "no answer".into())
                        ),
                    );
                }
                // an error after the answer began: closing early cuts the stream, and the
                // agent sees an incomplete reply
                return;
            }
            Err(_) => {
                cancel();
                if !started {
                    respond(
                        c,
                        504,
                        &format!("bllm: {} did not start answering in time", l.identity),
                    );
                }
                return;
            }
        }
    }
}

// ---- MCP tools ----

/// web_bllm_pair: a one-time pairing code and the commands for root's home computer.
pub fn tool_pair(_: &bia_mcp::Ctx, args: Value) -> Result<String, String> {
    let files = crate::files_dir();
    if args["cancel"].as_bool().unwrap_or(false) {
        return Ok(if cancel_pairing(&files) {
            "the waiting pairing code is cancelled".into()
        } else {
            "no pairing code was waiting".into()
        });
    }
    let w = crate::WEB
        .get()
        .ok_or("the web server is not listening (web_status), so no computer can reach bia")?;
    let name = args["name"].as_str().unwrap_or("").trim();
    let name = if name.is_empty() { "home" } else { name };
    let address = args["address"]
        .as_str()
        .map(|a| a.trim().trim_end_matches('/').to_string())
        .filter(|a| !a.is_empty())
        .map(|a| if a.starts_with("https://") { a } else { format!("https://{a}") })
        .or_else(|| w.origins().into_iter().next())
        .ok_or("this machine knows no address of its own; pass address (how the home computer reaches bia)")?;
    let ca = w.ca_sha256();
    let (code, identity, exp) = new_pairing(&files, name)?;
    let up = |f: &str| format!("{address}/bridge/{f}");
    Ok(format!(
        "Pairing code for {identity}, valid once until {} UTC. Send root these steps for the home computer (keep the code in root's own chat: whoever runs it lends bia a brain):\n\
1. A local model server runs there with an OpenAI-style API (Strata: `strata launch`; Ollama, LM Studio or llama-server work too).\n\
2. Get bia-bridge from this bia: macOS {mac} · Windows {win} · Linux {lx} (arm64: {la}). On macOS/Linux: `chmod +x bia-bridge-*`.\n\
3. Run: bia-bridge brain {address} --code {code} --ca-sha256 {ca}\n\
   It finds the local server on ports 8080, 11434 or 1234 (else add --to http://127.0.0.1:<port>; --upstream-key <key> if the server wants one) and stays connected. `bia-bridge brain install` starts it at every login.\n\
When it connects you get a [bllm] notice; switch with system_model_use(provider=\"bllm\") once root wants bia to think there. web_bllm_status shows the link.",
        utc_label(exp),
        mac = up("bia-bridge-macos"),
        win = up("bia-bridge-windows-x86_64.exe"),
        lx = up("bia-bridge-linux-x86_64"),
        la = up("bia-bridge-linux-arm64"),
    ))
}

/// web_bllm_status.
pub fn tool_status(_: &bia_mcp::Ctx, _: Value) -> Result<String, String> {
    Ok(status_text(&crate::files_dir()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels() {
        assert_eq!(utc_label(0), "1970-01-01 00:00");
        assert_eq!(utc_label(1_797_000_000), "2026-12-11 14:40");
    }

    #[test]
    fn identities() {
        assert_eq!(identity_for("Home PC").unwrap(), "brain-home-pc");
        assert_eq!(identity_for("brain-x").unwrap(), "brain-x");
        assert!(identity_for("  ").is_err());
        assert!(identity_for("--").is_err());
    }

    #[test]
    fn pairing_code_is_one_time() {
        let d = std::env::temp_dir().join(format!("bllm-pair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (code, id, _) = new_pairing(&d, "studio").unwrap();
        assert_eq!(id, "brain-studio");
        assert_eq!(waiting_pairing(&d).map(|w| w.0), Some(id.clone()));
        assert_eq!(take_pairing(&d, "wrong"), None);
        // 120 random bits: a wrong guess leaves the pairing waiting
        assert!(waiting_pairing(&d).is_some());
        let (code2, _, _) = new_pairing(&d, "studio").unwrap();
        assert_eq!(take_pairing(&d, &code), None, "a new code replaces the old one");
        assert_ne!(code, code2);
        assert_eq!(take_pairing(&d, &code2).as_deref(), Some("brain-studio"));
        assert_eq!(take_pairing(&d, &code2), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
