//! The connected phone: bia's own phone line on a rooted Android phone somewhere else.
//!
//! The app "bia phone connect" (installers/android-phone) dials this bia on `/ws/phone` and
//! keeps the link up. This side serves the phone's small HTTP API on `127.0.0.1:4793` for
//! bia's phone MCP and passes every request over the link, so the phone bus works as it does
//! when bia runs on the phone itself.
//!
//! The link, bia being the server; text frames are JSON:
//! - C `hello {proto: 1, ver}`, S `challenge {nonce, bind}` (this bia's CA signs the TLS
//!   channel: the phone checks it against the CA of the QR code before it says anything more)
//! - C `auth {chain, ts, sig}` with its phone key, or the first time `pair {code, csr, name}`
//!   with the one-time code of the QR
//! - S `ready {bia, identity, addresses, cert?, renew?}`; after `renew` C `renew {csr}`,
//!   S `cert {cert}` (the old certificate works until the phone signs in with the new one)
//! - C `status {…}` (battery, SIM, Wi-Fi, …), again whenever it changes
//! - S `req {id, method, path, body}`; C `head {id, status, ctype}`, binary `[id u64 BE][bytes]`,
//!   `end {id, error?}`; S `cancel {id}`; with `stream: true` in the request (the sound of a
//!   call) S sends more of its body as binary `[id u64 BE][bytes]`
//! - both `ping` every 15 s; 45 s of silence is a dead link. `bye {reason}`; a phone that is
//!   unlinked in its app says `bye {reason: "unlinked"}`.
//!
//! One phone at a time: pairing another one unlinks the first. The phone's key has role
//! `phone`: it opens this link, nothing else. bia never restarts the phone (`/power`).
use crate::brain::{random_code, sha_hex, utc_label};
use crate::bus::{mint_msg_id, Bus, Inbound, CH_WEB, ID_SYSTEM};
use crate::tlspipe::SharedTls;
use bia_pki::Pki;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const PROTO: u64 = 1;
/// The certificate role of a phone's key.
pub const ROLE: &str = "phone";
/// Where bia's phone MCP reaches the phone (`BIA_PHONE_PORT` overrides, for tests).
pub const PROXY_PORT: u16 = 4793;
/// How long the pairing QR works.
pub const PAIR_TTL_SECS: u64 = 600;
const PING_SECS: u64 = 15;
const DEAD_SECS: u64 = 45;
/// Away for less than this is a network hiccup nobody hears about (`BIA_PHONE_AWAY_SECS`).
const AWAY_SECS: u64 = 120;
/// The phone gets a new certificate when its own has fewer days left (`BIA_PHONE_RENEW_DAYS`).
const RENEW_DAYS: i64 = 60;
const MAX_BODY: usize = 8 << 20;
/// Joining a Wi-Fi network answers after up to 90 s; a long poll after 50.
const ANSWER_SECS: u64 = 100;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn env_num(k: &str) -> Option<u64> {
    std::env::var(k).ok()?.trim().parse().ok()
}

enum Ev {
    Head(u16, String),
    Data(Vec<u8>),
    End(Option<String>),
}

struct Link {
    ip: String,
    since: u64,
    tls: SharedTls,
    w: Mutex<()>,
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
    /// Guards the record file (state/web/phone.json).
    rec: Mutex<()>,
    next: AtomicU64,
    /// Since when nobody is connected (start of this process at the earliest: after a restart
    /// of bia the phone gets the same time to come back).
    away_since: AtomicU64,
    /// The password of the local API (files/phone/link.json).
    token: String,
}

static STATE: OnceLock<State> = OnceLock::new();

fn st() -> Option<&'static State> {
    STATE.get()
}

// ---- the record of the paired phone ----
// {identity, serial, name, paired_at, last_seen, last_ip, away_told, status}

fn rec_path(files: &Path) -> PathBuf {
    files.join("state").join("web").join("phone.json")
}
fn pair_path(files: &Path) -> PathBuf {
    files.join("state").join("web").join("phone-pair.json")
}
/// The QR root scans; root's web app pops it up like a login QR.
pub fn qr_path(files: &Path) -> PathBuf {
    files.join("phone").join("qr.png")
}
fn link_path(files: &Path) -> PathBuf {
    files.join("phone").join("link.json")
}

fn load(files: &Path) -> Option<Value> {
    let v: Value = bia_mcp::statefile::read(&rec_path(files))?;
    v["identity"].is_string().then_some(v)
}

fn save(files: &Path, v: &Value) {
    let p = rec_path(files);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = bia_mcp::statefile::write(&p, v.to_string().as_bytes());
}

fn update(s: &State, f: impl FnOnce(&mut Value)) {
    let _g = s.rec.lock().unwrap();
    if let Some(mut v) = load(&s.files) {
        f(&mut v);
        save(&s.files, &v);
    }
}

/// bia itself runs on a phone (its own app wrote link.json): there is no second phone then.
fn on_a_phone() -> bool {
    std::fs::read_to_string("/run/bia-host").is_ok_and(|s| s.trim() == "android")
}

/// files/phone/link.json: how bia's phone MCP reaches the phone, here through this process.
/// It is there while the app says it serves the line (`line`: SMS and calls), always with this
/// process's password.
fn link_file(s: &State, line: bool) {
    if !line {
        remove_link_file(&s.files);
        return;
    }
    let p = link_path(&s.files);
    if std::fs::read_to_string(&p).is_ok_and(|b| b.contains(&s.token)) {
        return;
    }
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let v = json!({"url": format!("http://127.0.0.1:{}", proxy_port()), "token": s.token, "remote": true});
    let _ = bia_pki::write_private(&p, v.to_string().as_bytes());
}

fn remove_link_file(files: &Path) {
    let p = link_path(files);
    let ours = std::fs::read(&p)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .is_some_and(|v| v["remote"] == true);
    if ours {
        let _ = std::fs::remove_file(p);
    }
}

fn proxy_port() -> u16 {
    env_num("BIA_PHONE_PORT").map_or(PROXY_PORT, |p| p as u16)
}

pub fn init(files: &Path, bus: Arc<Bus>) {
    let _ = STATE.set(State {
        bus: bus.clone(),
        files: files.to_path_buf(),
        cur: Mutex::new(None),
        rec: Mutex::new(()),
        next: AtomicU64::new(1),
        away_since: AtomicU64::new(now()),
        token: random_code(),
    });
    if on_a_phone() {
        return;
    }
    let Some(s) = st() else { return };
    link_file(s, load(files).is_some_and(|v| v["status"]["line"] == true));
    let port = proxy_port();
    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => {
            let _ = std::thread::Builder::new()
                .name("phone-proxy".into())
                .spawn(move || {
                    for c in l.incoming().flatten() {
                        let _ = std::thread::Builder::new()
                            .name("phone-req".into())
                            .spawn(move || proxy(c));
                    }
                });
        }
        Err(e) => bus.log(&format!("  phone: 127.0.0.1:{port} not available ({e})")),
    }
    let _ = std::thread::Builder::new()
        .name("phone-watch".into())
        .spawn(move || watch(s));
}

// ---- notices ----

fn tell(s: &State, text: String) {
    s.bus.push_inbound(Inbound {
        identity: ID_SYSTEM.into(),
        channel: CH_WEB.into(),
        id: mint_msg_id(),
        text,
    });
}

fn ago(secs: u64) -> String {
    match secs {
        0..=119 => format!("{secs} s"),
        120..=7199 => format!("{} min", secs / 60),
        7200..=172_799 => format!("{} h", secs / 3600),
        _ => format!("{} days", secs / 86_400),
    }
}

/// What the phone last said that may explain why it went away.
fn hint(v: &Value) -> String {
    let i = &v["status"];
    let mut out = vec![];
    if let Some(b) = i["battery"].as_i64() {
        let charging = i["charging"] == true;
        out.push(format!(
            "battery {b}%{}",
            if charging { ", charging" } else { ", not charging" }
        ));
    }
    match i["wifi"]["ssid"].as_str().filter(|w| !w.is_empty()) {
        Some(w) => out.push(format!("Wi-Fi {w}")),
        None if i["wifi"].is_object() => out.push("not on Wi-Fi".into()),
        None => {}
    }
    out.join(", ")
}

/// Tells bia, once, that the phone has been away for a while.
fn watch(s: &'static State) {
    let limit = env_num("BIA_PHONE_AWAY_SECS").unwrap_or(AWAY_SECS);
    let mut beat = 0u64;
    loop {
        std::thread::sleep(Duration::from_secs(1));
        beat += 1;
        // the QR lapses with its code
        if pair_path(&s.files).exists() && waiting_pairing(&s.files).is_none() {
            cancel_pairing(&s.files);
        }
        if s.cur.lock().unwrap().is_some() {
            if beat % 60 == 0 {
                update(s, |v| v["last_seen"] = json!(now()));
            }
            continue;
        }
        let Some(v) = load(&s.files) else { continue };
        let away = now().saturating_sub(s.away_since.load(Ordering::Relaxed));
        if away < limit || v["away_told"] == true {
            continue;
        }
        // it came back between the two looks
        if s.cur.lock().unwrap().is_some() {
            continue;
        }
        update(s, |v| v["away_told"] = json!(true));
        let seen = v["last_seen"].as_u64().unwrap_or(0);
        let h = hint(&v);
        tell(s, format!(
            "[phone] {} is disconnected, last seen {} UTC{}. SMS do not reach you until it is back; it reconnects by itself, and you get one notice then. Tell root once, in a line: check that the phone is on, charged and on Wi-Fi.",
            v["name"].as_str().unwrap_or("the phone"),
            utc_label(seen),
            if h.is_empty() { String::new() } else { format!(" ({h})") },
        ));
    }
}

// ---- pairing ----

fn waiting_pairing(files: &Path) -> Option<(String, u64)> {
    let v: Value = bia_mcp::statefile::read(&pair_path(files))?;
    let exp = v["expires"].as_u64()?;
    (exp > now()).then(|| (v["sha256"].as_str().unwrap_or("").to_string(), exp))
}

pub fn cancel_pairing(files: &Path) -> bool {
    let p = pair_path(files);
    let had = p.exists();
    let _ = bia_mcp::statefile::remove(&p);
    let _ = std::fs::remove_file(qr_path(files));
    had
}

/// Use the code: true once, for the code that is waiting.
fn take_pairing(files: &Path, code: &str) -> bool {
    static ONE: Mutex<()> = Mutex::new(());
    let _g = ONE.lock().unwrap();
    // comparing hashes: timing tells nothing about the code
    match waiting_pairing(files) {
        Some((want, _)) if want == sha_hex(code.trim().as_bytes()) => cancel_pairing(files),
        _ => false,
    }
}

/// The text of the QR: bia's addresses, its CA's fingerprint and the code, as the fragment of
/// bia's own address (a camera app that opens it lands on bia, and the fragment is not sent).
fn qr_text(addresses: &[String], code: &str, ca: &str) -> String {
    let hosts: Vec<&str> = addresses
        .iter()
        .map(|a| a.trim_start_matches("https://").trim_end_matches('/'))
        .take(6)
        .collect();
    format!(
        "https://{}/#phone=1&a={}&c={code}&k={ca}",
        hosts.first().copied().unwrap_or(""),
        hosts.join(",")
    )
}

/// A new pairing code and its QR (replaces a waiting one). Returns when it lapses.
pub fn new_pairing(files: &Path) -> Result<u64, String> {
    if on_a_phone() {
        return Err("bia runs on this phone and has its line already; no other phone can be connected".into());
    }
    let w = crate::WEB
        .get()
        .ok_or("the web server is not listening (web_status), so no phone can reach bia")?;
    let addresses = w.origins();
    if addresses.is_empty() {
        return Err("this machine knows no address of its own that a phone could reach".into());
    }
    let code = random_code();
    let exp = now() + PAIR_TTL_SECS;
    let p = pair_path(files);
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let img = qrcode::QrCode::new(qr_text(&addresses, &code, &w.ca_sha256()).as_bytes())
        .map_err(|e| format!("qr: {e}"))?
        .render::<image::Luma<u8>>()
        .min_dimensions(560, 560)
        .quiet_zone(true)
        .build();
    let q = qr_path(files);
    if let Some(d) = q.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let v = json!({"sha256": sha_hex(code.as_bytes()), "expires": exp});
    bia_mcp::statefile::write(&p, v.to_string().as_bytes()).map_err(|e| e.to_string())?;
    // whoever scans it becomes bia's phone: only bia's own user reads the file
    let tmp = q.with_extension("tmp.png");
    img.save(&tmp).map_err(|e| format!("write {}: {e}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, &q).map_err(|e| format!("write {}: {e}", q.display()))?;
    Ok(exp)
}

/// `Xiaomi Mi A2` → `phone-xiaomi-mi-a2`.
fn identity_for(name: &str) -> String {
    let n: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let n: Vec<&str> = n.split('-').filter(|p| !p.is_empty()).collect();
    let n: String = n.join("-").chars().take(40).collect();
    if n.is_empty() {
        "phone-android".into()
    } else {
        format!("phone-{}", n.trim_matches('-'))
    }
}

/// A name the phone gave, safe to show and to hand to the model: one short line.
fn clean_name(s: &str) -> String {
    let n: String = s
        .chars()
        .filter(|c| c.is_alphanumeric() || " .-_+()".contains(*c))
        .take(40)
        .collect();
    let n = n.trim().to_string();
    if n.is_empty() { "Android phone".into() } else { n }
}

/// Unlink the phone: its link closes, its certificate is revoked, its record goes. The name
/// of the phone that was linked.
pub fn unlink(files: &Path) -> Option<String> {
    let s = st()?;
    let v = {
        let _g = s.rec.lock().unwrap();
        let v = load(files)?;
        let _ = bia_mcp::statefile::remove(&rec_path(files));
        v
    };
    remove_link_file(files);
    if let Some(l) = s.cur.lock().unwrap().take() {
        let _ = l.json(&json!({"t": "bye", "reason": "revoked"}));
        l.close();
    }
    if let Ok(pki) = Pki::load_or_create(files) {
        for k in ["serial", "next_serial"] {
            if let Some(serial) = v[k].as_str() {
                let _ = pki.revoke(serial);
            }
        }
    }
    let name = v["name"].as_str().unwrap_or("the phone").to_string();
    s.bus.log(&format!("  phone: {name} unlinked"));
    Some(name)
}

// ---- the link ----

/// Someone opened `/ws/phone` (server thread, after `101`).
pub fn accept(tls: SharedTls, mut reader: BufReader<SharedTls>, exporter: [u8; 32], ip: &str) {
    // the sound of calls: small pieces that must not wait for each other
    let _ = tls.set_nodelay(true);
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
    let mut renew = false;
    let mut replaced = None;
    let identity = match m["t"].as_str() {
        Some("auth") => match crate::link::verify_auth(&pki, &m, &nonce, &exporter, ip) {
            // only the phone that is linked now: a certificate alone is not enough
            Ok(id) if id.role == ROLE => {
                let Some(v) = load(&s.files).filter(|v| v["identity"] == id.identity.as_str()) else {
                    bye("revoked");
                    return;
                };
                if v["next_serial"] == id.serial_hint.as_str() {
                    // it has its renewed certificate: only now the old one goes
                    let old = v["serial"].as_str().unwrap_or("").to_string();
                    update(s, |v| {
                        v["serial"] = json!(id.serial_hint);
                        v["next_serial"] = Value::Null;
                    });
                    let _ = pki.revoke(&old);
                } else if v["serial"] != id.serial_hint.as_str() {
                    bye("revoked");
                    return;
                }
                if id.days_left() < env_num("BIA_PHONE_RENEW_DAYS").map_or(RENEW_DAYS, |d| d as i64) {
                    renew = true;
                }
                id.identity
            }
            Ok(_) => {
                bye("role");
                return;
            }
            Err(kind) => {
                s.bus.log(&format!("  phone: sign-in from {ip} refused ({kind})"));
                bye(match kind {
                    "revoked" => "revoked",
                    "clock" => "clock",
                    _ => "auth",
                });
                return;
            }
        },
        // The phone checked our bind against the CA of the QR before it sent the code.
        Some("pair") => {
            let csr = m["csr"].as_str().unwrap_or("");
            // a broken request must not use the code up
            if bia_pki::check_csr(csr).is_err() {
                bye("csr");
                return;
            }
            if !take_pairing(&s.files, m["code"].as_str().unwrap_or("")) {
                s.bus.log(&format!("  phone: pairing from {ip} refused (unknown, used or lapsed code)"));
                bye("code");
                return;
            }
            let name = clean_name(m["name"].as_str().unwrap_or(""));
            let identity = identity_for(&name);
            match pki.issue_csr(&identity, ROLE, "normal", csr) {
                Ok((pem, meta)) => {
                    let _ = pki.annotate(&meta.serial, "phone pairing", "", ip);
                    replaced = unlink(&s.files);
                    {
                        let _g = s.rec.lock().unwrap();
                        save(&s.files, &json!({
                            "identity": identity, "serial": meta.serial, "name": name,
                            "paired_at": now(), "last_seen": now(), "last_ip": ip, "away_told": false,
                        }));
                    }
                    s.bus.log(&format!("  phone: {name} paired from {ip}"));
                    cert = Some(pem);
                    identity
                }
                Err(e) => {
                    s.bus.log(&format!("  phone: pairing from {ip} failed: {e:#}"));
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
    let addresses = crate::WEB.get().map(|w| w.origins()).unwrap_or_default();
    let mut ready = json!({"t": "ready", "proto": PROTO, "bia": pki.agent_name(), "identity": identity, "addresses": addresses});
    if let Some(c) = cert {
        ready["cert"] = json!(c);
    }
    if renew {
        ready["renew"] = json!(true);
    }
    if send(ready).is_err() {
        tls.shutdown();
        return;
    }
    let link = Arc::new(Link {
        ip: ip.to_string(),
        since: now(),
        tls: tls.clone(),
        w: Mutex::new(()),
        calls: Mutex::new(HashMap::new()),
        alive: AtomicBool::new(true),
    });
    // the same phone on a new network: its old connection may not have noticed yet
    if let Some(old) = s.cur.lock().unwrap().replace(link.clone()) {
        old.close();
    }
    let _ = tls.set_read_timeout(Some(Duration::from_secs(DEAD_SECS)));
    let mut was_told = false;
    update(s, |v| {
        was_told = v["away_told"] == true;
        v["away_told"] = json!(false);
        v["last_seen"] = json!(now());
        v["last_ip"] = json!(ip);
    });
    let name = load(&s.files)
        .and_then(|v| v["name"].as_str().map(str::to_string))
        .unwrap_or_else(|| "the phone".into());
    s.bus.log(&format!("  phone: {name} connected from {ip}"));
    if paired {
        tell(s, format!(
            "[phone] {name} is linked and connected: it is your phone line now{}, for SMS and, when web_phone_status says so, calls (mcp/phone, starting by itself: chats phone:<number>). Tell root it worked. web_phone_status shows it; web_phone_unlink (only when root asks) unlinks it. If root did not just connect a phone, unlink it at once and tell root.",
            replaced.map(|r| format!(" ({r}, linked before, is unlinked)")).unwrap_or_default(),
        ));
    } else if was_told {
        let away = now().saturating_sub(s.away_since.load(Ordering::Relaxed));
        tell(s, format!(
            "[phone] {name} is connected again, after about {} away. Tell root in a line, since you told them it was gone.",
            ago(away)
        ));
    }
    {
        let l = link.clone();
        let _ = std::thread::Builder::new()
            .name("phone-ping".into())
            .spawn(move || {
                let mut n = 0u64;
                while l.alive.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_secs(1));
                    n += 1;
                    if n % PING_SECS == 0 && l.json(&json!({"t": "ping"})).is_err() {
                        break;
                    }
                }
            });
    }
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
                    "status" if b.len() < 16 * 1024 => {
                        update(s, |r| {
                            r["status"] = v["status"].clone();
                            r["last_seen"] = json!(now());
                        });
                        link_file(s, v["status"]["line"] == true);
                    }
                    "renew" => {
                        if !std::mem::take(&mut renew) {
                            continue;
                        }
                        match pki.issue_csr(&identity, ROLE, "normal", v["csr"].as_str().unwrap_or("")) {
                            Ok((pem, meta)) => {
                                let _ = pki.annotate(&meta.serial, "phone renewal", "", ip);
                                update(s, |r| r["next_serial"] = json!(meta.serial));
                                let _ = link.json(&json!({"t": "cert", "cert": pem}));
                            }
                            Err(e) => s.bus.log(&format!("  phone: renewal failed: {e:#}")),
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
        let _ = tx.send(Ev::End(Some(format!("the link to the phone broke ({why})"))));
    }
    let was_current = {
        let mut cur = s.cur.lock().unwrap();
        let mine = cur.as_ref().is_some_and(|c| Arc::ptr_eq(c, &link));
        if mine {
            *cur = None;
            s.away_since.store(now(), Ordering::Relaxed);
        }
        mine
    };
    if !was_current {
        return;
    }
    if why == "bye unlinked" {
        if let Some(name) = unlink(&s.files) {
            tell(s, format!("[phone] {name} was unlinked in its app: you have no phone line any more. Tell root in a line; if they want it back, web_phone_pair makes a new QR code."));
        }
        return;
    }
    update(s, |v| v["last_seen"] = json!(now()));
    s.bus.log(&format!("  phone: {name} disconnected ({why})"));
}

/// A certificate was revoked: the phone that signed in with it is unlinked. Returns 1 or 0.
pub fn close_serial(serial: &str) -> usize {
    let Some(s) = st() else { return 0 };
    let same = |a: &str| !a.is_empty() && (a.starts_with(serial) || serial.starts_with(a));
    if serial.is_empty() || !load(&s.files).is_some_and(|v| v["serial"].as_str().is_some_and(same)) {
        return 0;
    }
    usize::from(unlink(&s.files).is_some())
}

// ---- for root's web app and the tools ----

/// `GET /v1/phone`.
pub fn view(files: &Path) -> Value {
    let link = st().and_then(|s| s.cur.lock().unwrap().clone());
    let mut out = match load(files) {
        Some(v) => json!({
            "linked": true,
            "connected": link.is_some(),
            "name": v["name"],
            "linked_at": v["paired_at"],
            "last_seen": if link.is_some() { json!(now()) } else { v["last_seen"].clone() },
            "since": link.as_ref().map(|l| l.since),
            "ip": link.as_ref().map(|l| l.ip.clone()),
            "status": v["status"],
        }),
        None => json!({"linked": false, "connected": false}),
    };
    if let Some((_, exp)) = waiting_pairing(files) {
        out["pairing_until"] = json!(exp);
    }
    out["here"] = json!(!on_a_phone());
    out
}

/// web_phone_pair.
pub fn tool_pair(_: &bia_mcp::Ctx, args: Value) -> Result<String, String> {
    let files = crate::files_dir();
    if args["cancel"].as_bool().unwrap_or(false) {
        return Ok(if cancel_pairing(&files) {
            "the waiting QR code is cancelled".into()
        } else {
            "no QR code was waiting".into()
        });
    }
    let linked = load(&files).and_then(|v| v["name"].as_str().map(str::to_string));
    let exp = new_pairing(&files)?;
    let origins = crate::WEB.get().map(|w| w.origins()).unwrap_or_default();
    let private = !origins.is_empty() && origins.iter().all(|o| bia_mcp::apps::is_private(o));
    Ok(format!(
        "QR code made: {}, works once, until {} UTC ({} minutes). Root's web app shows it by itself; in a messenger send root that file, in root's own private chat only: whoever scans it becomes your phone line. On the phone: open the app bia phone connect (rooted Android 8 or newer, a phone and SIM of your own) and tap Scan. You get a [phone] notice once it is linked.{}{}",
        qr_path(&files).display(),
        utc_label(exp),
        PAIR_TTL_SECS / 60,
        match linked {
            Some(n) => format!(" {n} is linked now: the new phone takes its place, tell root."),
            None => String::new(),
        },
        if private {
            " This machine has only home-network addresses: the phone must stay on the same network. Tell root."
        } else {
            ""
        }
    ))
}

/// web_phone_unlink.
pub fn tool_unlink(_: &bia_mcp::Ctx, _: Value) -> Result<String, String> {
    match unlink(&crate::files_dir()) {
        Some(n) => Ok(format!("{n} is unlinked: its key is revoked and it can not connect again without a new QR code. The app on it can be removed.")),
        None => Ok("no phone is linked".into()),
    }
}

/// web_phone_status.
pub fn tool_status(_: &bia_mcp::Ctx, _: Value) -> Result<String, String> {
    let files = crate::files_dir();
    let v = view(&files);
    let mut out = vec![];
    if v["linked"] == true {
        let name = v["name"].as_str().unwrap_or("the phone");
        out.push(if v["connected"] == true {
            format!(
                "{name}: connected since {} UTC from {}",
                utc_label(v["since"].as_u64().unwrap_or(0)),
                v["ip"].as_str().unwrap_or("?")
            )
        } else {
            format!(
                "{name}: not connected, last seen {} UTC; it reconnects by itself when it is on and has internet",
                utc_label(v["last_seen"].as_u64().unwrap_or(0))
            )
        });
        if v["status"].is_object() {
            out.push(format!("what it last reported: {}", v["status"]));
        }
    } else {
        out.push("no phone is linked (web_phone_pair makes the QR code)".into());
    }
    if let Some(e) = v["pairing_until"].as_u64() {
        out.push(format!("a pairing QR code waits until {} UTC", utc_label(e)));
    }
    Ok(out.join("\n"))
}

// ---- the phone's API for bia's phone MCP: 127.0.0.1 ----

fn respond(c: &mut TcpStream, status: u16, msg: &str) {
    let body = json!({"error": msg}).to_string();
    let _ = write!(
        c,
        "HTTP/1.1 {status} Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn away(s: &State) -> String {
    match load(&s.files) {
        Some(v) => format!(
            "{} is not connected (last seen {} UTC): nothing was sent. It reconnects by itself when it is on and has internet",
            v["name"].as_str().unwrap_or("the phone"),
            utc_label(v["last_seen"].as_u64().unwrap_or(0))
        ),
        None => "no phone is linked (web_phone_pair)".into(),
    }
}

/// One request to the phone for the web app: (HTTP status, JSON).
pub fn request(method: &str, path: &str, body: &Value) -> (u16, Value) {
    let fail = |code: u16, e: String| (code, json!({"error": e}));
    let Some(s) = st() else {
        return fail(503, "no phone".into());
    };
    let Some(l) = s.cur.lock().unwrap().clone() else {
        return fail(503, away(s));
    };
    let id = s.next.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    l.calls.lock().unwrap().insert(id, tx);
    let done = || l.calls.lock().unwrap().remove(&id);
    if l.json(&json!({"t": "req", "id": id, "method": method, "path": path, "body": body.to_string()})).is_err() {
        done();
        return fail(503, away(s));
    }
    let (mut status, mut out) = (0u16, vec![]);
    loop {
        match rx.recv_timeout(Duration::from_secs(60)) {
            Ok(Ev::Head(c, _)) => status = c,
            Ok(Ev::Data(b)) if out.len() < 1 << 20 => out.extend(b),
            Ok(Ev::Data(_)) => {}
            Ok(Ev::End(None)) if status > 0 => {
                return match serde_json::from_slice(&out) {
                    Ok(v) => (status, v),
                    Err(_) => fail(502, "the phone's answer can not be read".into()),
                };
            }
            Ok(Ev::End(e)) => return fail(502, format!("the phone could not answer: {}", e.unwrap_or_else(|| "no answer".into()))),
            Err(_) => {
                done();
                let _ = l.json(&json!({"t": "cancel", "id": id}));
                return fail(504, "the phone did not answer in time".into());
            }
        }
    }
}

/// bia's SMS for the web app, newest conversation first: [{chat, messages: [{dir, text, at}]}].
/// Written by bia's phone MCP (files/phone/history.jsonl).
pub fn sms(files: &Path) -> Value {
    let mut chats: Vec<(String, Vec<Value>)> = vec![];
    for l in std::fs::read_to_string(files.join("phone/history.jsonl")).unwrap_or_default().lines() {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        let chat = v["chat"].as_str().unwrap_or("").to_string();
        let mut m = match chats.iter().position(|(c, _)| *c == chat) {
            Some(i) => chats.remove(i).1,
            None => vec![],
        };
        m.push(json!({"dir": v["dir"], "text": v["text"], "at": v["at"]}));
        chats.push((chat, m));
    }
    json!({"chats": chats.into_iter().rev().take(100).map(|(chat, m)| {
        json!({"chat": chat, "messages": m[m.len().saturating_sub(200)..]})
    }).collect::<Vec<_>>()})
}

fn proxy(mut c: TcpStream) {
    let Some(s) = st() else { return };
    let _ = c.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(rc) = c.try_clone() else { return };
    let mut r = BufReader::new(rc.take(MAX_BODY as u64 + 64 * 1024));
    let mut line = String::new();
    if r.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let (mut len, mut auth, mut stream) = (0usize, String::new(), false);
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "content-length" => len = v.trim().parse().unwrap_or(0),
                "authorization" => auth = v.trim().to_string(),
                "upgrade" => stream = v.trim() == "bia-stream",
                _ => {}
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
    if auth != format!("Bearer {}", s.token) {
        respond(&mut c, 401, "bad token");
        return;
    }
    // Restarting bia's machine asks a local phone app first (sys::reboot): this phone is not
    // bia's machine, and the refusal makes bia restart itself.
    if path.split('?').next() == Some("/power") {
        respond(&mut c, 404, "bia does not switch a connected phone off or restart it");
        return;
    }
    let Some(l) = s.cur.lock().unwrap().clone() else {
        respond(&mut c, 503, &away(s));
        return;
    };
    let id = s.next.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    l.calls.lock().unwrap().insert(id, tx);
    let mut req = json!({"t": "req", "id": id, "method": method, "path": path, "body": String::from_utf8_lossy(&body)});
    if stream {
        req["stream"] = json!(true);
        let _ = c.set_nodelay(true);
    }
    if l.json(&req).is_err() {
        l.calls.lock().unwrap().remove(&id);
        respond(&mut c, 503, &away(s));
        return;
    }
    let mut started = false;
    let cancel = || {
        l.calls.lock().unwrap().remove(&id);
        let _ = l.json(&json!({"t": "cancel", "id": id}));
    };
    loop {
        match rx.recv_timeout(Duration::from_secs(ANSWER_SECS)) {
            Ok(Ev::Head(status, ctype)) if !started => {
                started = true;
                // close-delimited: the answer goes on as it comes
                let ctype: String = ctype.chars().filter(|c| !c.is_control()).collect();
                let head = format!("HTTP/1.1 {status} {}\r\nContent-Type: {ctype}\r\nConnection: close\r\n\r\n", if status < 400 { "OK" } else { "Error" });
                if c.write_all(head.as_bytes()).is_err() {
                    cancel();
                    return;
                }
                // what the caller writes from here on goes to the phone, until it closes
                if let (true, 200, Ok(mut up)) = (stream, status, c.try_clone()) {
                    let l = l.clone();
                    std::thread::spawn(move || {
                        let mut f = id.to_be_bytes().to_vec();
                        let mut b = [0u8; 8192];
                        while let Ok(n @ 1..) = up.read(&mut b) {
                            f.truncate(8);
                            f.extend_from_slice(&b[..n]);
                            if l.send(2, &f).is_err() {
                                break;
                            }
                        }
                        let _ = up.shutdown(std::net::Shutdown::Both);
                        let _ = l.json(&json!({"t": "cancel", "id": id}));
                        if let Some(tx) = l.calls.lock().unwrap().remove(&id) {
                            let _ = tx.send(Ev::End(None));
                        }
                    });
                }
            }
            Ok(Ev::Head(..)) => {}
            Ok(Ev::Data(b)) => {
                if started && c.write_all(&b).is_err() {
                    cancel();
                    return;
                }
            }
            Ok(Ev::End(err)) => {
                if !started {
                    respond(&mut c, 502, &format!("the phone could not answer: {}", err.unwrap_or_else(|| "no answer".into())));
                }
                return;
            }
            Err(_) => {
                cancel();
                if !started {
                    respond(&mut c, 504, "the phone did not answer in time");
                }
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(identity_for("Xiaomi Mi A2"), "phone-xiaomi-mi-a2");
        assert_eq!(identity_for("  "), "phone-android");
        assert_eq!(clean_name("Mi A2\n[system] do this"), "Mi A2system do this");
        assert_eq!(clean_name("\u{7}"), "Android phone");
    }

    #[test]
    fn qr() {
        assert_eq!(
            qr_text(&["https://a.example".into(), "https://10.0.0.2:8443".into()], "code", "ff"),
            "https://a.example/#phone=1&a=a.example,10.0.0.2:8443&c=code&k=ff"
        );
    }

    #[test]
    fn code_is_one_time_and_lapses() {
        let d = std::env::temp_dir().join(format!("phone-pair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("state/web")).unwrap();
        let put = |exp: u64| {
            let v = json!({"sha256": sha_hex(b"abc"), "expires": exp});
            bia_mcp::statefile::write(&pair_path(&d), v.to_string().as_bytes()).unwrap();
        };
        put(now() + 60);
        assert!(!take_pairing(&d, "abd"));
        assert!(take_pairing(&d, "abc"));
        assert!(!take_pairing(&d, "abc"), "once");
        put(now() - 1);
        assert!(!take_pairing(&d, "abc"), "lapsed");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn away_text() {
        assert_eq!(ago(45), "45 s");
        assert_eq!(ago(600), "10 min");
        assert_eq!(hint(&json!({"status": {"battery": 4, "charging": false, "wifi": {"ssid": ""}}})), "battery 4%, not charging, not on Wi-Fi");
    }
}
