//! Browser sessions for plain HTTP requests (pages, HITL, the screen, downloads, the root
//! API). A page signs in with the key it keeps: `GET /v1/auth/challenge` gives a one-time
//! nonce, `POST /v1/auth/signin` with the signed `auth` sets the `bia_s` cookie (HttpOnly,
//! so page scripts never hold it), and the page signs in again before it ends. Kept in
//! memory: after a restart the next sign-in makes a new one.

use bia_pki::ClientId;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const COOKIE: &str = "bia_s";
/// A session lasts this long; the live socket hands out a new ticket before it ends.
pub const SESSION: Duration = Duration::from_secs(3600);
const NONCE: Duration = Duration::from_secs(120);
/// Nonces kept at once; when full, the oldest tenth goes.
const NONCES_MAX: usize = 10_000;

#[derive(Default)]
struct Store {
    nonces: HashMap<String, Instant>,
    sessions: HashMap<String, (ClientId, Instant)>,
}

fn store() -> &'static Mutex<Store> {
    static S: OnceLock<Mutex<Store>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Store::default()))
}

fn token() -> String {
    use base64::Engine;
    let mut b = [0u8; 32];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

fn sweep(s: &mut Store) {
    let now = Instant::now();
    s.nonces.retain(|_, until| *until > now);
    s.sessions.retain(|_, (_, until)| *until > now);
}

/// Make room: the `n` oldest nonces go, newer sign-ins under way stay good.
fn drop_oldest(nonces: &mut HashMap<String, Instant>, n: usize) {
    let mut by_age: Vec<(Instant, String)> =
        nonces.iter().map(|(k, until)| (*until, k.clone())).collect();
    by_age.sort_unstable();
    for (_, k) in by_age.into_iter().take(n) {
        nonces.remove(&k);
    }
}

/// At most `max` tries a minute from one address.
pub struct PerMinute {
    max: usize,
    hits: Mutex<BTreeMap<String, Vec<Instant>>>,
}

impl PerMinute {
    pub const fn new(max: usize) -> Self {
        PerMinute {
            max,
            hits: Mutex::new(BTreeMap::new()),
        }
    }

    pub fn admit(&self, ip: &str) -> bool {
        let now = Instant::now();
        let mut all = self.hits.lock().unwrap();
        all.retain(|_, v| {
            v.retain(|t| now.duration_since(*t) < Duration::from_secs(60));
            !v.is_empty()
        });
        let v = all.entry(ip.to_string()).or_default();
        if v.len() >= self.max {
            return false;
        }
        v.push(now);
        true
    }
}

/// A one-time sign-in nonce (valid two minutes).
pub fn nonce() -> String {
    let mut s = store().lock().unwrap();
    sweep(&mut s);
    if s.nonces.len() >= NONCES_MAX {
        drop_oldest(&mut s.nonces, NONCES_MAX / 10);
    }
    let n = bia_pki::signin::nonce();
    s.nonces.insert(n.clone(), Instant::now() + NONCE);
    n
}

/// Use up a nonce: true when it was handed out and not used yet.
pub fn take_nonce(n: &str) -> bool {
    let mut s = store().lock().unwrap();
    sweep(&mut s);
    s.nonces.remove(n).is_some()
}

/// A new session for `id`; returns its token.
pub fn start(id: &ClientId) -> String {
    let mut s = store().lock().unwrap();
    sweep(&mut s);
    let t = token();
    s.sessions
        .insert(t.clone(), (id.clone(), Instant::now() + SESSION));
    t
}

/// Who a session token belongs to, if it is still valid.
pub fn lookup(token: &str) -> Option<ClientId> {
    let mut s = store().lock().unwrap();
    sweep(&mut s);
    s.sessions.get(token).map(|(id, _)| id.clone())
}

pub fn end(token: &str) {
    store().lock().unwrap().sessions.remove(token);
}

/// End every session of a revoked certificate.
pub fn end_serial(serial: &str) {
    let mut s = store().lock().unwrap();
    s.sessions
        .retain(|_, (id, _)| !same_serial(&id.serial_hint, serial));
}

fn same_serial(a: &str, b: &str) -> bool {
    !a.is_empty() && !b.is_empty() && (a == b || a.starts_with(b) || b.starts_with(a))
}

type Closer = Box<dyn Fn() + Send>;

/// Open websockets a session opened (root's shell and console, the screen, a call): closed
/// when their certificate is revoked. serial → (id, closer).
fn sockets() -> &'static Mutex<Vec<(String, u64, Closer)>> {
    static S: OnceLock<Mutex<Vec<(String, u64, Closer)>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Vec::new()))
}

/// Keeps a websocket in the list while it is open.
pub struct Watched(u64);

impl Drop for Watched {
    fn drop(&mut self) {
        sockets().lock().unwrap().retain(|(_, id, _)| *id != self.0);
    }
}

/// Watch a websocket signed in with `serial`; `close` cuts it.
pub fn watch(serial: &str, close: impl Fn() + Send + 'static) -> Watched {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    sockets()
        .lock()
        .unwrap()
        .push((serial.to_string(), id, Box::new(close)));
    Watched(id)
}

/// A certificate was revoked: its sessions end and everything open with it closes at once
/// (cookie websockets here, its link on /ws). How many were cut.
pub fn revoked(serial: &str) -> usize {
    end_serial(serial);
    let mut n = 0;
    for (s, _, close) in sockets().lock().unwrap().iter() {
        if same_serial(s, serial) {
            close();
            n += 1;
        }
    }
    if let Some(links) = crate::link::links() {
        n += links.close_serial(serial);
    }
    n += crate::brain::close_serial(serial);
    n += crate::phone::close_serial(serial);
    n
}

/// The `bia_s` value in a Cookie header.
pub fn from_cookie_header(h: &str) -> Option<&str> {
    h.split(';')
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.trim())
}

pub fn set_cookie(token: &str) -> String {
    format!(
        "Set-Cookie: {COOKIE}={token}; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age={}",
        SESSION.as_secs()
    )
}

pub fn clear_cookie() -> String {
    format!("Set-Cookie: {COOKIE}=; Path=/; HttpOnly; Secure; SameSite=Strict; Max-Age=0")
}

/// Whether a cookie-authenticated request comes from this bia's own page: `Origin` names
/// the host the request was sent to. Required for websockets and for anything but
/// GET/HEAD (a page elsewhere cannot use the cookie to act).
pub fn same_origin(
    origin: Option<&str>,
    host: Option<&str>,
    method: &str,
    websocket: bool,
) -> bool {
    match origin {
        Some(o) => {
            let Some(h) = host else { return false };
            o.eq_ignore_ascii_case(&format!("https://{h}"))
                || (h.ends_with(":443")
                    && o.eq_ignore_ascii_case(&format!("https://{}", h.trim_end_matches(":443"))))
        }
        None => !websocket && (method == "GET" || method == "HEAD"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(serial: &str) -> ClientId {
        ClientId {
            identity: "root".into(),
            role: "user".into(),
            trust: "root".into(),
            serial_hint: serial.into(),
            not_after: 0,
        }
    }

    #[test]
    fn a_nonce_works_once_and_a_session_ends_with_its_certificate() {
        let n = nonce();
        assert!(take_nonce(&n));
        assert!(!take_nonce(&n));
        assert!(!take_nonce("made-up"));
        let s = start(&id("s1"));
        assert_eq!(lookup(&s).unwrap().identity, "root");
        end_serial("s1");
        assert!(lookup(&s).is_none());
        assert!(lookup("nonsense").is_none());
    }

    #[test]
    fn a_full_store_drops_only_the_oldest() {
        let now = Instant::now();
        let mut m: HashMap<String, Instant> = (0..100)
            .map(|i| (i.to_string(), now + Duration::from_secs(i)))
            .collect();
        drop_oldest(&mut m, 10);
        assert_eq!(m.len(), 90);
        assert!((0..10).all(|i| !m.contains_key(&i.to_string())));
        assert!((10..100).all(|i| m.contains_key(&i.to_string())));
    }

    #[test]
    fn tries_per_minute_count_per_address() {
        let l = PerMinute::new(3);
        assert!((0..3).all(|_| l.admit("10.0.0.1")));
        assert!(!l.admit("10.0.0.1"));
        assert!(l.admit("10.0.0.2"));
    }

    #[test]
    fn cookies_and_origins() {
        assert_eq!(from_cookie_header("a=1; bia_s=xyz; b=2"), Some("xyz"));
        assert_eq!(from_cookie_header("a=1"), None);
        assert!(same_origin(
            Some("https://10.0.0.5"),
            Some("10.0.0.5"),
            "POST",
            true
        ));
        assert!(same_origin(
            Some("https://10.0.0.5:8443"),
            Some("10.0.0.5:8443"),
            "POST",
            false
        ));
        assert!(same_origin(
            Some("https://10.0.0.5"),
            Some("10.0.0.5:443"),
            "GET",
            true
        ));
        assert!(!same_origin(
            Some("https://evil.example"),
            Some("10.0.0.5"),
            "GET",
            true
        ));
        assert!(!same_origin(None, Some("10.0.0.5"), "GET", true));
        assert!(!same_origin(None, Some("10.0.0.5"), "POST", false));
        assert!(same_origin(None, Some("10.0.0.5"), "GET", false));
    }
}
