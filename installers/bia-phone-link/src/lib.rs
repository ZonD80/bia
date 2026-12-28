//! The phone's side of `/ws/phone` (bia-mcp-web's phone.rs describes the link).
//!
//! The app gives this library a folder of its own, the port and password of the small HTTP
//! API it serves on 127.0.0.1, and a listener. The library pairs from the text of the QR
//! code, dials bia, keeps the connection up through network changes, and passes bia's
//! requests to that API. Nothing here listens on the network.
use anyhow::{anyhow, bail, Context, Result};
use bia_pki::client::{self, ServerTrust};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[allow(dead_code)]
#[path = "../../../source/crates/tlspipe.rs"]
mod tlspipe;
mod ws;
use ws::Ws;

uniffi::setup_scaffolding!();

const PROTO: u64 = 1;
const PING: Duration = Duration::from_secs(15);
const DEAD: Duration = Duration::from_secs(45);
const MAX_WAIT: u64 = 60;

#[derive(Debug, uniffi::Error)]
pub enum LinkError {
    /// Not a QR code of a bia.
    NotBia,
    /// The code was used, lapsed or replaced: bia makes a new QR code.
    OldCode,
    /// None of bia's addresses answered.
    Unreachable { reason: String },
    Failed { reason: String },
}
impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkError::NotBia => f.write_str("this is not a bia pairing code"),
            LinkError::OldCode => f.write_str("this code was used or is too old"),
            LinkError::Unreachable { reason } | LinkError::Failed { reason } => f.write_str(reason),
        }
    }
}
impl std::error::Error for LinkError {}

/// `state`: `off` (not linked), `connecting`, `connected`, `unlinked` (bia removed this
/// phone; the key is gone here too).
#[uniffi::export(callback_interface)]
pub trait Listener: Send + Sync {
    fn on_state(&self, state: String, detail: String);
}

/// bia's requests being answered: what stops each, and where more of its input goes.
type Reqs = Arc<Mutex<HashMap<u64, (Arc<AtomicBool>, Option<mpsc::Sender<Vec<u8>>>)>>>;

#[derive(Clone, Default)]
struct Conf {
    addresses: Vec<String>,
    ca_sha256: String,
    bia: String,
}

struct Live {
    ws: tlspipe::SharedTls,
    w: Mutex<()>,
}
impl Live {
    fn send(&self, op: u8, b: &[u8]) -> Result<()> {
        let _g = self.w.lock().unwrap();
        let mut t = self.ws.clone();
        t.write_all(&ws::frame(op, b))?;
        t.flush()?;
        Ok(())
    }
    fn json(&self, v: &Value) -> Result<()> {
        self.send(1, v.to_string().as_bytes())
    }
}

struct Inner {
    dir: PathBuf,
    port: u16,
    token: String,
    listener: Box<dyn Listener>,
    running: AtomicBool,
    /// Bumped by `kick` and `stop`: a waiting reconnect looks again at once.
    wake: (Mutex<u64>, Condvar),
    live: Mutex<Option<Arc<Live>>>,
    status: Mutex<Value>,
    state: Mutex<(String, String)>,
    /// One worker, whatever the app calls (a boot receiver and the screen both start it).
    gen: AtomicU64,
}

#[derive(uniffi::Object)]
pub struct PhoneLink {
    i: Arc<Inner>,
}

#[uniffi::export]
impl PhoneLink {
    #[uniffi::constructor]
    pub fn new(dir: String, port: u16, token: String, listener: Box<dyn Listener>) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&dir);
        Arc::new(PhoneLink {
            i: Arc::new(Inner {
                dir: dir.into(),
                port,
                token,
                listener,
                running: AtomicBool::new(false),
                wake: (Mutex::new(0), Condvar::new()),
                live: Mutex::new(None),
                status: Mutex::new(Value::Null),
                state: Mutex::new(("off".into(), String::new())),
                gen: AtomicU64::new(0),
            }),
        })
    }

    /// Link with the bia of a scanned QR code (blocks up to a minute); replaces an earlier one.
    pub fn pair(&self, qr: String, name: String) -> Result<String, LinkError> {
        let (conf, code) = parse_qr(&qr).ok_or(LinkError::NotBia)?;
        self.stop();
        let r = self.i.pair(conf, &code, &name);
        if self.linked() {
            self.start();
        }
        r
    }

    pub fn linked(&self) -> bool {
        self.i.path("cert.pem").is_file() && self.i.path("conf.json").is_file()
    }

    /// The bia's name, empty when not linked.
    pub fn bia_name(&self) -> String {
        if self.linked() { self.i.conf().map(|c| c.bia).unwrap_or_default() } else { String::new() }
    }

    pub fn state(&self) -> String {
        self.i.state.lock().unwrap().0.clone()
    }
    pub fn detail(&self) -> String {
        self.i.state.lock().unwrap().1.clone()
    }

    /// Keep the link up from now on (does nothing when it already is, or nothing is linked).
    pub fn start(&self) {
        if !self.linked() || self.i.running.swap(true, Ordering::SeqCst) {
            return;
        }
        let gen = self.i.gen.fetch_add(1, Ordering::SeqCst) + 1;
        let i = self.i.clone();
        let _ = std::thread::Builder::new()
            .name("bia-link".into())
            .spawn(move || i.keep(gen));
    }

    pub fn stop(&self) {
        self.i.running.store(false, Ordering::SeqCst);
        self.i.gen.fetch_add(1, Ordering::SeqCst);
        self.i.drop_live();
        self.i.poke();
    }

    /// The network changed: check the connection now instead of waiting for silence.
    pub fn network_changed(&self) {
        self.i.drop_live();
        self.i.poke();
    }

    /// The phone's status as a JSON object; sent when it differs from the last one.
    pub fn set_status(&self, status: String) {
        let Ok(v) = serde_json::from_str::<Value>(&status) else { return };
        {
            let mut s = self.i.status.lock().unwrap();
            if *s == v {
                return;
            }
            *s = v;
        }
        self.i.send_status();
    }

    /// Unlink from bia in the app: bia is told when it is reachable, and the key goes.
    pub fn unlink(&self) {
        let live = self.i.live.lock().unwrap().clone();
        if let Some(l) = live {
            let _ = l.json(&json!({"t": "bye", "reason": "unlinked"}));
            // the frame leaves before the socket closes
            std::thread::sleep(Duration::from_millis(500));
        }
        self.stop();
        self.i.forget();
        self.i.set_state("off", "");
    }
}

/// `https://<bia>/#phone=1&a=<host:port,…>&c=<code>&k=<ca sha256>` → (conf, code).
fn parse_qr(s: &str) -> Option<(Conf, String)> {
    let (_, frag) = s.trim().split_once('#')?;
    let mut m: HashMap<&str, &str> = HashMap::new();
    for p in frag.split('&') {
        let (k, v) = p.split_once('=')?;
        m.insert(k, v);
    }
    if m.get("phone") != Some(&"1") {
        return None;
    }
    let k = m.get("k")?.to_ascii_lowercase();
    if k.len() != 64 || !k.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let addresses = urls(m.get("a")?.split(','));
    let code = m.get("c")?.to_string();
    if addresses.is_empty() || code.is_empty() {
        return None;
    }
    Some((Conf { addresses, ca_sha256: k, bia: String::new() }, code))
}

fn urls<'a>(it: impl Iterator<Item = &'a str>) -> Vec<String> {
    it.map(|a| a.trim().trim_start_matches("https://").trim_end_matches('/'))
        .filter(|a| !a.is_empty() && !a.contains('/'))
        .map(|a| format!("https://{a}"))
        .filter(|u| client::split_url(u).is_ok())
        .take(12)
        .collect()
}

fn sha_hex(b: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, b).as_ref().iter().map(|x| format!("{x:02x}")).collect()
}

/// How a connection ended.
enum End {
    /// bia closed it, with its reason.
    Bye(String),
    Lost(anyhow::Error),
}

impl Inner {
    fn path(&self, f: &str) -> PathBuf {
        self.dir.join(f)
    }

    fn conf(&self) -> Option<Conf> {
        let v: Value = serde_json::from_slice(&std::fs::read(self.path("conf.json")).ok()?).ok()?;
        Some(Conf {
            addresses: v["addresses"].as_array()?.iter().filter_map(|a| a.as_str().map(str::to_string)).collect(),
            ca_sha256: v["ca_sha256"].as_str()?.to_string(),
            bia: v["bia"].as_str().unwrap_or("bia").to_string(),
        })
    }

    fn save_conf(&self, c: &Conf) -> Result<()> {
        let v = json!({"addresses": c.addresses, "ca_sha256": c.ca_sha256, "bia": c.bia});
        write(&self.path("conf.json"), v.to_string().as_bytes())
    }

    fn forget(&self) {
        for f in ["cert.pem", "key.pem", "next-key.pem", "next-cert.pem", "ca.pem", "conf.json"] {
            let _ = std::fs::remove_file(self.path(f));
        }
    }

    fn set_state(&self, state: &str, detail: &str) {
        {
            let mut s = self.state.lock().unwrap();
            if s.0 == state && s.1 == detail {
                return;
            }
            *s = (state.into(), detail.into());
        }
        self.listener.on_state(state.into(), detail.into());
    }

    fn drop_live(&self) {
        if let Some(l) = self.live.lock().unwrap().take() {
            l.ws.shutdown();
        }
    }

    fn poke(&self) {
        *self.wake.0.lock().unwrap() += 1;
        self.wake.1.notify_all();
    }

    fn send_status(&self) {
        let v = self.status.lock().unwrap().clone();
        let live = self.live.lock().unwrap().clone();
        if let (Some(l), true) = (live, v.is_object()) {
            let _ = l.json(&json!({"t": "status", "status": v}));
        }
    }

    fn pair(self: &Arc<Self>, mut c: Conf, code: &str, name: &str) -> Result<String, LinkError> {
        let fail = |e: anyhow::Error| LinkError::Failed { reason: format!("{e:#}") };
        let (key, csr) = bia_pki::new_key_csr("phone").map_err(fail)?;
        let mut last = String::new();
        for n in 0..c.addresses.len() {
            let url = c.addresses[n].clone();
            let (mut ws, ca, ch) = match hello(&url, &c.ca_sha256) {
                Ok(x) => x,
                Err(e) => {
                    last = format!("{e:#}");
                    continue;
                }
            };
            let live = Live { ws: ws.tls.clone(), w: Mutex::new(()) };
            prove(&ca, &ws, &ch).map_err(fail)?;
            live.json(&json!({"t": "pair", "code": code, "csr": csr, "name": name})).map_err(fail)?;
            let ready = ws.json().map_err(fail)?;
            if ready["t"] == "bye" {
                ws.tls.shutdown();
                return Err(match ready["reason"].as_str() {
                    Some("code") => LinkError::OldCode,
                    r => LinkError::Failed { reason: format!("bia refused: {}", r.unwrap_or("?")) },
                });
            }
            let cert = ready["cert"].as_str().ok_or_else(|| fail(anyhow!("bia sent no certificate")))?;
            c.addresses.swap(0, n);
            c.bia = ready["bia"].as_str().unwrap_or("bia").to_string();
            take_addresses(&mut c, &ready);
            self.forget();
            (|| -> Result<()> {
                write(&self.path("ca.pem"), ca.as_bytes())?;
                write(&self.path("key.pem"), key.as_bytes())?;
                self.save_conf(&c)?;
                write(&self.path("cert.pem"), cert.as_bytes())
            })()
            .map_err(fail)?;
            ws.tls.shutdown();
            return Ok(c.bia);
        }
        Err(LinkError::Unreachable { reason: last })
    }

    fn keep(self: Arc<Self>, gen: u64) {
        let on = || self.running.load(Ordering::SeqCst) && self.gen.load(Ordering::SeqCst) == gen;
        let mut wait = 1u64;
        while on() {
            let seen = *self.wake.0.lock().unwrap();
            if self.state.lock().unwrap().0 != "connecting" {
                self.set_state("connecting", "");
            }
            let t = Instant::now();
            let end = self.session(&on);
            self.drop_live();
            if !on() {
                break;
            }
            let why = match end {
                End::Bye(r) if r == "revoked" || r == "role" => {
                    self.running.store(false, Ordering::SeqCst);
                    self.forget();
                    self.set_state("unlinked", "");
                    return;
                }
                End::Bye(r) => r,
                End::Lost(e) => format!("{e:#}"),
            };
            self.set_state("connecting", &why);
            if t.elapsed() > Duration::from_secs(60) {
                wait = 1;
            }
            // until the wait is over or the network changed
            let g = self.wake.0.lock().unwrap();
            let (g, r) = self
                .wake
                .1
                .wait_timeout_while(g, Duration::from_secs(wait), |n| *n == seen && on())
                .unwrap();
            drop(g);
            wait = if r.timed_out() { (wait * 2).min(MAX_WAIT) } else { 1 };
        }
    }

    fn session(self: &Arc<Self>, on: &dyn Fn() -> bool) -> End {
        match self.connected(on) {
            Ok(r) => End::Bye(r),
            Err(e) => End::Lost(e),
        }
    }

    /// One connection, from dialing to its end: Ok(reason) when bia said bye.
    fn connected(self: &Arc<Self>, on: &dyn Fn() -> bool) -> Result<String> {
        self.finish_renewal()?;
        let mut c = self.conf().ok_or_else(|| anyhow!("not linked"))?;
        let ca = std::fs::read_to_string(self.path("ca.pem"))?;
        let mut last = anyhow!("no address");
        let mut open = None;
        for n in 0..c.addresses.len() {
            if !on() {
                bail!("stopped");
            }
            // another machine may answer on an old address of bia: it cannot prove itself, next
            match challenge(&c.addresses[n]).and_then(|(ws, ch)| {
                if ch["t"] == "challenge" {
                    prove(&ca, &ws, &ch)?;
                }
                Ok((ws, ch))
            }) {
                Ok(x) => {
                    open = Some(x);
                    c.addresses.swap(0, n);
                    break;
                }
                Err(e) => last = e,
            }
        }
        let Some((mut ws, ch)) = open else { return Err(last) };
        if ch["t"] == "bye" {
            // not signed by bia: never a reason to forget the key
            bail!("bia is busy ({})", ch["reason"].as_str().unwrap_or(""));
        }
        let live = Arc::new(Live { ws: ws.tls.clone(), w: Mutex::new(()) });
        let auth = bia_pki::signin::answer_challenge(
            &ca,
            &std::fs::read_to_string(self.path("cert.pem"))?,
            &std::fs::read_to_string(self.path("key.pem"))?,
            &ws.exporter,
            &ch,
        )?;
        live.json(&auth)?;
        let ready = ws.json()?;
        if ready["t"] == "bye" {
            return Ok(ready["reason"].as_str().unwrap_or("").to_string());
        }
        if ready["t"] != "ready" {
            bail!("unexpected answer from bia");
        }
        c.bia = ready["bia"].as_str().unwrap_or("bia").to_string();
        take_addresses(&mut c, &ready);
        let _ = self.save_conf(&c);
        let _ = ws.tls.set_read_timeout(Some(DEAD));
        *self.live.lock().unwrap() = Some(live.clone());
        if !on() {
            bail!("stopped");
        }
        self.set_state("connected", &c.bia);
        self.send_status();
        if ready["renew"] == true {
            let (key, csr) = bia_pki::new_key_csr("phone")?;
            write(&self.path("next-key.pem"), key.as_bytes())?;
            live.json(&json!({"t": "renew", "csr": csr}))?;
        }
        let alive = Arc::new(AtomicBool::new(true));
        {
            let (live, alive) = (live.clone(), alive.clone());
            std::thread::spawn(move || {
                let mut t = Instant::now();
                while alive.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(1));
                    if t.elapsed() >= PING {
                        t = Instant::now();
                        if live.json(&json!({"t": "ping"})).is_err() {
                            break;
                        }
                    }
                }
            });
        }
        let stops: Reqs = Arc::default();
        let r = self.serve(&mut ws, &live, &stops);
        alive.store(false, Ordering::Relaxed);
        for s in stops.lock().unwrap().values() {
            s.0.store(true, Ordering::Relaxed);
        }
        // a stream's input ends with its request
        stops.lock().unwrap().clear();
        ws.tls.shutdown();
        r
    }

    fn serve(
        self: &Arc<Self>,
        ws: &mut Ws,
        live: &Arc<Live>,
        stops: &Reqs,
    ) -> Result<String> {
        loop {
            let (op, b) = ws.recv()?;
            if op == 8 {
                bail!("bia closed the connection");
            }
            if op == 2 && b.len() >= 8 {
                // more of a stream's input
                let id = u64::from_be_bytes(b[..8].try_into().unwrap());
                if let Some((_, Some(tx))) = stops.lock().unwrap().get(&id) {
                    let _ = tx.send(b[8..].to_vec());
                }
                continue;
            }
            if op != 1 {
                continue;
            }
            let Ok(v) = serde_json::from_slice::<Value>(&b) else { continue };
            let id = v["id"].as_u64().unwrap_or(0);
            match v["t"].as_str().unwrap_or("") {
                "req" => {
                    let stop = Arc::new(AtomicBool::new(false));
                    let (tx, rx) = if v["stream"] == true {
                        let (tx, rx) = mpsc::channel();
                        (Some(tx), Some(rx))
                    } else {
                        (None, None)
                    };
                    stops.lock().unwrap().insert(id, (stop.clone(), tx));
                    let (i, live, stops) = (self.clone(), live.clone(), stops.clone());
                    std::thread::spawn(move || {
                        let mut end = json!({"t": "end", "id": id});
                        if let Err(e) = i.handle(&live, id, &v, &stop, rx) {
                            end["error"] = json!(format!("{e:#}"));
                        }
                        let _ = live.json(&end);
                        stops.lock().unwrap().remove(&id);
                    });
                }
                "cancel" => {
                    if let Some(s) = stops.lock().unwrap().remove(&id) {
                        s.0.store(true, Ordering::Relaxed);
                    }
                }
                "cert" => {
                    let cert = v["cert"].as_str().unwrap_or("");
                    if bia_pki::pem_to_cert_ders(cert).is_ok_and(|d| !d.is_empty()) && self.path("next-key.pem").is_file() {
                        // the pair changes together: a phone that dies between the two renames
                        // finds next-cert.pem and finishes (see `finish_renewal`)
                        write(&self.path("next-cert.pem"), cert.as_bytes())?;
                        self.finish_renewal()?;
                    }
                }
                "bye" => return Ok(v["reason"].as_str().unwrap_or("").to_string()),
                _ => {}
            }
        }
    }

    /// The renewed key and certificate take their places; also the rest of it after a cut.
    fn finish_renewal(&self) -> Result<()> {
        if !self.path("next-cert.pem").is_file() {
            return Ok(());
        }
        if self.path("next-key.pem").is_file() {
            std::fs::rename(self.path("next-key.pem"), self.path("key.pem"))?;
        }
        std::fs::rename(self.path("next-cert.pem"), self.path("cert.pem"))?;
        Ok(())
    }

    /// One request of bia, answered by the app's own API on 127.0.0.1.
    fn handle(&self, live: &Live, id: u64, v: &Value, stop: &AtomicBool, input: Option<mpsc::Receiver<Vec<u8>>>) -> Result<()> {
        let method = v["method"].as_str().unwrap_or("GET");
        let path = v["path"].as_str().unwrap_or("/");
        if !path.starts_with('/') || format!("{method}{path}").chars().any(|c| c.is_control() || c == ' ') {
            bail!("bad request");
        }
        let body = v["body"].as_str().unwrap_or("");
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).context("the app's phone service")?;
        s.set_read_timeout(Some(Duration::from_secs(1)))?;
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.token,
            body.len()
        )?;
        if let Some(rx) = input {
            // a call's sound: small pieces that must not wait for each other
            let _ = s.set_nodelay(true);
            let mut up = s.try_clone()?;
            std::thread::spawn(move || {
                while let Ok(b) = rx.recv() {
                    if up.write_all(&b).is_err() {
                        return;
                    }
                }
                let _ = up.shutdown(std::net::Shutdown::Write);
            });
        }
        let mut head: Vec<u8> = vec![];
        let mut sent_head = false;
        let mut buf = [0u8; 8192];
        let mut quiet = Instant::now();
        loop {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let n = match s.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    if quiet.elapsed() > Duration::from_secs(100) {
                        bail!("the app did not answer");
                    }
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            quiet = Instant::now();
            let mut data = &buf[..n];
            let rest;
            if !sent_head {
                head.extend_from_slice(data);
                let Some(p) = head.windows(4).position(|w| w == b"\r\n\r\n") else {
                    if head.len() > 64 * 1024 {
                        bail!("bad answer from the app");
                    }
                    continue;
                };
                let text = String::from_utf8_lossy(&head[..p]).to_string();
                let status: u64 = text.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(502);
                let ctype = text
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                    .map_or("application/json", |(_, v)| v.trim());
                live.json(&json!({"t": "head", "id": id, "status": status, "ctype": ctype}))?;
                sent_head = true;
                rest = head[p + 4..].to_vec();
                data = &rest;
            }
            if !data.is_empty() {
                let mut f = id.to_be_bytes().to_vec();
                f.extend_from_slice(data);
                live.send(2, &f)?;
            }
        }
        if !sent_head {
            bail!("the app closed without an answer");
        }
        Ok(())
    }
}

/// bia's addresses as it knows them now; the one that worked stays first.
fn take_addresses(c: &mut Conf, ready: &Value) {
    let mut out: Vec<String> = c.addresses.first().cloned().into_iter().collect();
    let now = ready["addresses"].as_array().cloned().unwrap_or_default();
    // the old ones after the new ones: bia may not know a forwarded port or a name of its own
    for a in urls(now.iter().filter_map(|a| a.as_str())).into_iter().chain(c.addresses.clone()) {
        if !out.contains(&a) && out.len() < 12 {
            out.push(a);
        }
    }
    c.addresses = out;
}

fn write(p: &Path, b: &[u8]) -> Result<()> {
    let tmp = p.with_extension("tmp");
    bia_pki::write_private(&tmp, b)?;
    std::fs::rename(&tmp, p)?;
    Ok(())
}

/// Dial and say hello: the connection and bia's `challenge` (or `bye`).
fn challenge(url: &str) -> Result<(Ws, Value)> {
    let mut ws = Ws::connect(url, "/ws/phone")?;
    let _ = ws.tls.set_read_timeout(Some(Duration::from_secs(30)));
    let mut t = ws.tls.clone();
    t.write_all(&ws::frame(1, json!({"t": "hello", "proto": PROTO, "ver": env!("CARGO_PKG_VERSION")}).to_string().as_bytes()))?;
    t.flush()?;
    let ch = ws.json()?;
    if ch["t"] != "challenge" && ch["t"] != "bye" {
        bail!("unexpected answer from {url}");
    }
    Ok((ws, ch))
}

/// The first contact: the CA too, checked against the fingerprint in the QR code.
fn hello(url: &str, pin: &str) -> Result<(Ws, String, Value)> {
    let r = client::request(url, "GET", "/v1/pki/ca", None, ServerTrust::Any, None)?;
    if r.status != 200 {
        bail!("{url} is not a bia (HTTP {})", r.status);
    }
    let ca = r.text();
    let ders = bia_pki::pem_to_cert_ders(&ca).context("the bia's CA")?;
    if ders.first().map(|d| sha_hex(d.as_ref())).as_deref() != Some(pin) {
        bail!("{url} is another bia than the one of this code");
    }
    let (ws, ch) = challenge(url)?;
    if ch["t"] == "bye" {
        bail!("bia is busy ({})", ch["reason"].as_str().unwrap_or(""));
    }
    Ok((ws, ca, ch))
}

/// bia's CA signed this very TLS channel: only then does anything secret go out.
fn prove(ca: &str, ws: &Ws, ch: &Value) -> Result<()> {
    bia_pki::signin::verify_bind(
        ca,
        ch["nonce"].as_str().unwrap_or(""),
        &ws.exporter,
        ch["bind"].as_str().unwrap_or(""),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr() {
        let k = "ab".repeat(32);
        let (c, code) = parse_qr(&format!("https://a.example/#phone=1&a=a.example,10.0.0.2:8443,[fd00::1]:8443&c=xyz&k={k}")).unwrap();
        assert_eq!(c.addresses, ["https://a.example", "https://10.0.0.2:8443", "https://[fd00::1]:8443"]);
        assert_eq!(code, "xyz");
        for bad in [
            "WIFI:T:WPA;S:x;P:y;;".to_string(),
            "https://a.example/#enroll=abc".into(),
            format!("https://a.example/#phone=1&a=&c=x&k={k}"),
            "https://a.example/#phone=1&a=a.example&c=x&k=12".into(),
        ] {
            assert!(parse_qr(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn addresses_follow_bia() {
        let mut c = Conf { addresses: vec!["https://b".into(), "https://a".into()], ..Default::default() };
        take_addresses(&mut c, &json!({"addresses": ["https://c", "https://b"]}));
        assert_eq!(c.addresses, ["https://b", "https://c", "https://a"]);
    }
}
