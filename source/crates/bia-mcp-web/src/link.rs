//! The web bus: WebSocket sessions per identity (a person's web apps, bia-bridge, another
//! bia), whoever opened them. A person or an agent may have several at once (tabs,
//! devices): every change goes to all of them, so they stay in step. Another bia has one
//! link (a second machine with its key is a copy, and refused). See ARCHITECTURE.md ("The web bus protocol") and
//! `linkproto.rs`.
//!
//! As the server (someone opened `GET /ws` here) this side sends the identity's chat as it
//! changes (`m` / `gone`, caught up from the client's `rx`) and runs the client's actions.
//! As the client (this bia dialed another bia with the certificate that bia gave it) it
//! applies the other bia's copy of the chat and sends its own changes as actions, kept in
//! an outbox until acknowledged. Files are pulled by the receiver over the same socket.
//! Nothing is lost while the other side is away: the store is the log on one side, the
//! outbox on the other.
use crate::bus::{mint_msg_id, Bus, Inbound, ID_SYSTEM};
use crate::linkproto::*;
use crate::tlspipe::SharedTls;
use bia_pki::{client, Pki};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn rnd_bytes<const N: usize>() -> [u8; N] {
    use ring::rand::SecureRandom;
    let mut b = [0u8; N];
    let _ = ring::rand::SystemRandom::new().fill(&mut b);
    b
}

fn rnd01() -> f64 {
    u32::from_be_bytes(rnd_bytes::<4>()) as f64 / (u32::MAX as f64 + 1.0)
}

/// The longest reason a disconnect carries.
const WHY_MAX: usize = 300;

/// A disconnect's reason as it is sent and as it is shown: one line, no control characters,
/// WHY_MAX characters at most (what another bia sends is not trusted to be so).
fn clean_why(s: &str) -> String {
    let one: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > WHY_MAX {
        let mut cut: String = one.chars().take(WHY_MAX - 1).collect();
        cut.push('…');
        cut
    } else {
        one
    }
}

/// How the other bia's reason is shown to the model: its own words, marked as such.
fn says(why: &Option<String>) -> String {
    match why {
        Some(w) => format!(" It says: “{w}”."),
        None => String::new(),
    }
}

/// A change of ours not yet acknowledged by the bia we dial.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Out {
    pub cid: String,
    /// our chat revision of the change (a state the peer acked as server covers it)
    pub rev: u64,
    pub action: Value,
}

/// What this bia remembers about one identity's link (`state/links/<identity>.json`):
/// for another bia whether to dial it and what came from it; for anyone a ban.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct LinkState {
    /// Keep a link up with this bia: dial it, redial after a loss. True for a new peer and
    /// from every link that came up (at both ends); false once either end closed it on
    /// purpose (web_peer_disconnect, a ban, revoked trust). So after a restart or a network
    /// loss only a link that was up, or still being set up, comes back by itself.
    #[serde(default)]
    pub want: bool,
    /// web_peer_connect asked for the link and it has not come up yet: the next dial says so
    /// (hello `redial: false`), and the other bia takes it even if it had disconnected.
    #[serde(default)]
    pub asked: bool,
    /// web_peer_disconnect closed the link here and no link has come up since: the other bia
    /// coming back by itself is told so. (Not simply `!want`: states written before 2.2.6 have
    /// want=false at the end that was dialed even while the link was in use.)
    #[serde(default)]
    pub closed: bool,
    /// What web_peer_disconnect gave as the reason, kept while `closed`: the
    /// other bia hears it with the bye, also when it only comes back later.
    #[serde(default)]
    pub closed_why: String,
    /// "", "root" or "model": this bia refuses the identity.
    #[serde(default)]
    pub banned_by: String,
    /// The other bia refused this one (bye banned).
    #[serde(default)]
    pub banned_us: bool,
    /// This bia has dialed it successfully at least once.
    #[serde(default)]
    pub reached: bool,
    /// Why it cannot link ("old": an older bia; "notpeer": it refused our certificate),
    /// already told; "" when fine.
    #[serde(default)]
    pub cannot: String,
    #[serde(default)]
    pub last_up: u64,
    #[serde(default)]
    pub last_down: u64,
    /// The last revision of the other bia's copy applied here (as its client).
    #[serde(default)]
    pub rx: u64,
    #[serde(default)]
    pub outbox: Vec<Out>,
    /// This peer's own idle timeout here (seconds, 0 = keep up); None = the default
    /// (`web_peer_idle`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle: Option<u64>,
    /// The last link closed for idleness (by either end): nothing redials it until a send.
    #[serde(default)]
    pub idle_closed: bool,
}

// ---------------------------------------------------------------- the writer

enum Item {
    Frame(u8, Vec<u8>),
    Stop,
}

struct Job {
    fid: String,
    raw: [u8; 32],
    path: PathBuf,
    off: u64,
    end: u64,
    acked: u64,
}

#[derive(Default)]
struct Wq {
    hi: VecDeque<(u8, Vec<u8>)>,
    jobs: VecDeque<Job>,
    rate: Rate,
    closing: bool,
    done: bool,
}

/// One link's outgoing side: JSON and control frames first, file chunks while fewer than
/// a window's worth are unacknowledged, a ping when idle.
struct Writer {
    q: Mutex<Wq>,
    cv: Condvar,
}

impl Writer {
    fn push(&self, op: u8, payload: Vec<u8>) {
        let mut q = self.q.lock().unwrap();
        if !q.closing {
            q.hi.push_back((op, payload));
        }
        self.cv.notify_all();
    }
    fn json(&self, v: &Value) {
        self.push(1, v.to_string().into_bytes());
    }
    /// Send `bye`, then stop after what is queued.
    fn close_with(&self, v: Option<&Value>) {
        let mut q = self.q.lock().unwrap();
        if let Some(v) = v {
            if !q.closing {
                q.hi.push_back((1, v.to_string().into_bytes()));
            }
        }
        q.closing = true;
        q.jobs.clear();
        self.cv.notify_all();
    }
    fn wait_done(&self, until: Instant) -> bool {
        let mut q = self.q.lock().unwrap();
        while !q.done {
            let now = Instant::now();
            if now >= until {
                return false;
            }
            q = self.cv.wait_timeout(q, until - now).unwrap().0;
        }
        true
    }

    fn next(&self, last_write: Instant) -> Item {
        let mut q = self.q.lock().unwrap();
        loop {
            if let Some((op, f)) = q.hi.pop_front() {
                return Item::Frame(op, f);
            }
            if q.closing {
                return Item::Stop;
            }
            let window = window_for(q.rate.bps);
            if let Some(i) = q
                .jobs
                .iter()
                .position(|j| j.off < j.end && j.off - j.acked < window)
            {
                let mut j = q.jobs.remove(i).unwrap();
                let n = (CHUNK as u64).min(j.end - j.off) as usize;
                let mut buf = vec![0u8; n];
                let ok = fs::File::open(&j.path)
                    .and_then(|mut f| {
                        f.seek(SeekFrom::Start(j.off))?;
                        f.read_exact(&mut buf)
                    })
                    .is_ok();
                if !ok {
                    // the file changed or went away: the receiver checks the hash anyway
                    let fid = j.fid.clone();
                    q.hi.push_back((
                        1,
                        json!({"t": "frefuse", "fid": fid, "reason": "the file is gone here"})
                            .to_string()
                            .into_bytes(),
                    ));
                    continue;
                }
                let frame = chunk_frame(&j.raw, j.off, &buf);
                j.off += n as u64;
                q.jobs.push_back(j);
                return Item::Frame(2, frame);
            }
            let idle = last_write.elapsed();
            if idle >= PING_EVERY {
                return Item::Frame(1, PING.to_vec());
            }
            q = self.cv.wait_timeout(q, PING_EVERY - idle).unwrap().0;
        }
    }

    fn acked(&self, fid: &str, off: u64) {
        let mut q = self.q.lock().unwrap();
        let mut total = 0;
        let mut finished = false;
        if let Some(j) = q.jobs.iter_mut().find(|j| j.fid == fid) {
            j.acked = off.min(j.end);
            total = j.acked;
            finished = j.acked >= j.end;
        }
        if total > 0 {
            q.rate.acked(Instant::now(), total);
        }
        if finished {
            q.jobs.retain(|j| j.fid != fid);
        }
        self.cv.notify_all();
    }

    fn drop_job(&self, fid: &str) {
        let mut q = self.q.lock().unwrap();
        q.jobs.retain(|j| j.fid != fid);
        self.cv.notify_all();
    }

    fn add_job(&self, j: Job) {
        let mut q = self.q.lock().unwrap();
        q.jobs.retain(|x| x.fid != j.fid);
        q.rate.restart();
        q.jobs.push_back(j);
        self.cv.notify_all();
    }

    fn sending(&self) -> Vec<(String, u64, u64)> {
        self.q
            .lock()
            .unwrap()
            .jobs
            .iter()
            .map(|j| (j.fid.clone(), j.acked, j.end))
            .collect()
    }
}

// ---------------------------------------------------------------- one link

pub struct Link {
    id: u64,
    /// The identity on the other side (another bia: its name in this bia's CA).
    peer: String,
    /// This bia dialed it (it is the client).
    dialed: bool,
    /// The identity's certificate has root trust (server side).
    root: bool,
    /// Its certificate's serial (server side), checked against revocation.
    serial: String,
    /// What the other bia calls this bia (client side).
    me_there: String,
    ip: String,
    instance: Mutex<String>,
    /// The tab is in front (a person's web app says so with `active`).
    active: AtomicBool,
    w: Arc<Writer>,
    tls: SharedTls,
    last_rx: Mutex<Instant>,
    their_bye: Mutex<Option<String>>,
    /// The words that came with their bye (`why`: a disconnect's reason, free text).
    their_why: Mutex<Option<String>>,
    our_bye: Mutex<Option<String>>,
    /// Replaced by another link of the same identity: closing it says nothing.
    replaced: AtomicBool,
    /// Last frame other than a ping or link metadata, either way: the idle timer.
    last_act: Mutex<Instant>,
    /// The other bia's idle timeout (its hello or `link {idle}`); None = it announced none.
    their_idle: Mutex<Option<u64>>,
    /// The other bia has dialed this one successfully before (so it can bring the link back).
    their_reached: AtomicBool,
}

impl Link {
    fn close(&self, reason: &str) {
        self.close_why(reason, "");
    }
    /// `why`: the words for the other side's model, next to the code in `reason` (older
    /// versions read only the code); "" for the code's own words.
    fn close_why(&self, reason: &str, why: &str) {
        *self.our_bye.lock().unwrap() = Some(reason.to_string());
        self.w.close_with(Some(&bye_frame(reason, why)));
        let tls = self.tls.clone();
        let w = self.w.clone();
        std::thread::spawn(move || {
            w.wait_done(Instant::now() + BYE_FLUSH);
            tls.shutdown();
        });
    }
    /// Their bye arrived: keep its code and its words.
    fn heard_bye(&self, v: &Value) {
        *self.their_bye.lock().unwrap() = v["reason"].as_str().map(str::to_string);
        *self.their_why.lock().unwrap() =
            v["why"].as_str().map(clean_why).filter(|w| !w.is_empty());
    }
    /// The other bia's link metadata (`hello` or `link`): its idle timeout and whether it
    /// has dialed this one before.
    fn take_meta(&self, v: &Value) {
        if let Some(i) = v["idle"].as_u64() {
            *self.their_idle.lock().unwrap() = Some(i);
        }
        if let Some(r) = v["reached"].as_bool() {
            self.their_reached.store(r, Ordering::Relaxed);
        }
    }
    /// A frame that counts as talk (not a ping, not link metadata): the idle timer starts over.
    fn talked(&self, t: &str) {
        if t != "ping" && t != "link" {
            *self.last_act.lock().unwrap() = Instant::now();
        }
    }
    fn silent_close(&self, reason: &str) {
        self.replaced.store(true, Ordering::Relaxed);
        self.close(reason);
    }
}

// ---------------------------------------------------------------- the registry

#[derive(Default)]
struct Rt {
    st: LinkState,
    loaded: bool,
    /// The live sessions, oldest first: one for another bia, any number (up to
    /// MAX_SESSIONS) for a person or an agent.
    links: Vec<Arc<Link>>,
    dialing: bool,
    attempts: u32,
    next_dial: Option<Instant>,
    last_err: String,
    err_at: Option<Instant>,
    /// Files being pulled from this identity: fid → what and from which session.
    pulls: HashMap<String, Pull>,
    /// Which page (session instance) sent a message's file: it is pulled from there first.
    file_from: HashMap<String, String>,
    /// Sessions (instances) that said they do not have a file.
    tried: HashMap<String, Vec<String>>,
    rate: VecDeque<Instant>,
    /// Second sessions refused while this live one talks: since when, and whether told.
    dup_since: Option<Instant>,
    dup_told: bool,
    /// m/gone frames applied since the state was last saved (client side).
    unsaved: u32,
    /// The highest chat revision any session of this identity said it has (`ack {seq}`).
    delivered: u64,
    /// `data` frames for a bia whose link is down, until it is up (not kept over a restart:
    /// the agent sends again what was not confirmed).
    data: VecDeque<Value>,
}

/// One file being pulled: its size and the session it comes over.
#[derive(Clone, Copy)]
struct Pull {
    size: u64,
    link: u64,
}

impl Rt {
    /// The newest session.
    fn link(&self) -> Option<Arc<Link>> {
        self.links.last().cloned()
    }
    fn find(&self, id: u64) -> Option<Arc<Link>> {
        self.links.iter().find(|l| l.id == id).cloned()
    }
}

#[derive(Default)]
struct Inner {
    rt: HashMap<String, Rt>,
    handshakes: usize,
    ip_hits: HashMap<String, VecDeque<Instant>>,
    next_id: u64,
    /// Active peers (bias with trust both ways) and their addresses.
    peers: HashMap<String, String>,
}

pub struct Links {
    bus: Arc<Bus>,
    files: PathBuf,
    /// Random per process: tells a restart from a second machine with the same key.
    instance: String,
    inner: Mutex<Inner>,
    changed: Condvar,
    closing: AtomicBool,
    ticks: AtomicU64,
    /// Idle timeout for links with other bias (seconds, 0 = keep up), `state/peer-idle.json`.
    idle_default: AtomicU64,
}

static LINKS: OnceLock<Arc<Links>> = OnceLock::new();

pub fn links() -> Option<&'static Arc<Links>> {
    LINKS.get()
}

/// Start the link manager (once): bring in old peer chats, dial peers, retire old files.
pub fn init(files: &Path, bus: Arc<Bus>) -> Arc<Links> {
    let l = LINKS
        .get_or_init(|| {
            Arc::new(Links {
                bus,
                files: files.to_path_buf(),
                instance: hex(&rnd_bytes::<8>()),
                inner: Mutex::new(Inner::default()),
                changed: Condvar::new(),
                closing: AtomicBool::new(false),
                ticks: AtomicU64::new(0),
                idle_default: AtomicU64::new(
                    bia_mcp::statefile::read::<Value>(&idle_path(files))
                        .and_then(|v| v["secs"].as_u64())
                        .map(clamp_idle)
                        .unwrap_or(IDLE_DEFAULT),
                ),
            })
        })
        .clone();
    l.import_old_peer_chats();
    l.refresh_peers();
    let t = l.clone();
    let _ = std::thread::Builder::new()
        .name("link-tick".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            if t.closing.load(Ordering::Relaxed) {
                return;
            }
            t.tick();
        });
    l
}

/// Shut every link with `bye {reason}` and wait (2 s at most) for those to go out. `moved`
/// is the HTTPS port this web app answers on next, when that is another one: the `bye` says
/// so, and every client follows it there.
pub fn shutdown_all(reason: &str, moved: Option<u16>) {
    if let Some(l) = links() {
        l.shutdown(reason, moved);
    }
}

/// Why this process is stopping: the agent's reason file (update), else systemd's queued
/// job (reboot, poweroff), else the agent or this MCP restarting.
pub fn shutdown_reason(files: &Path) -> String {
    // bia-update writes /run/bia/shutdown-reason (files may be folded away by then)
    for f in [
        PathBuf::from("/run/bia/shutdown-reason"),
        files.join("state").join("shutdown-reason"),
    ] {
        if let Some(r) = fs::read(&f)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(|v| reason_from_file(&v, now_secs()))
        {
            return r;
        }
    }
    let jobs = std::process::Command::new("systemctl")
        .args(["list-jobs", "--no-legend", "--no-pager"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    reason_from_jobs(&jobs).unwrap_or("restart").to_string()
}

// ---- what the chat store and the tools ask ----

/// A frame for every live session of the identity (server side). Toward a bia this bia
/// dialed, only the typing indicator goes (our changes travel as actions there).
pub fn emit(identity: &str, v: Value) {
    let Some(l) = links() else { return };
    let all = l
        .inner
        .lock()
        .unwrap()
        .rt
        .get(identity)
        .map(|r| r.links.clone())
        .unwrap_or_default();
    for link in all {
        if !link.dialed {
            link.w.json(&v);
        } else if v["t"] == "typing" {
            link.w.json(&json!({"t": "typing", "on": v["on"]}));
        }
    }
}

/// A frame for every session that came to this bia (web apps, bridges, bias that dialed in).
pub fn broadcast(v: &Value) {
    let Some(l) = links() else { return };
    let all: Vec<Arc<Link>> = l
        .inner
        .lock()
        .unwrap()
        .rt
        .values()
        .flat_map(|r| r.links.clone())
        .collect();
    for link in all.iter().filter(|k| !k.dialed) {
        link.w.json(v);
    }
}

/// Something of the identity's is connected.
pub fn online(identity: &str) -> bool {
    links().is_some_and(|l| {
        l.inner
            .lock()
            .unwrap()
            .rt
            .get(identity)
            .is_some_and(|r| !r.links.is_empty())
    })
}

/// The highest chat revision a session of `identity` acknowledged (`ack {seq}`).
pub fn delivered(identity: &str) -> u64 {
    links().map_or(0, |l| {
        l.inner
            .lock()
            .unwrap()
            .rt
            .get(identity)
            .map_or(0, |r| r.delivered)
    })
}

/// The identity is looking at the web app right now (no push needed).
pub fn active(identity: &str) -> bool {
    links().is_some_and(|l| {
        l.inner
            .lock()
            .unwrap()
            .rt
            .get(identity)
            .is_some_and(|r| r.links.iter().any(|k| k.active.load(Ordering::Relaxed)))
    })
}

/// A change this bia made in `identity`'s chat. For another bia it also waits in the
/// outbox until that bia has it (sent now when this bia is its client).
pub fn local_change(identity: &str, action: Value, rev: u64) {
    let Some(l) = links() else { return };
    l.queue_out(identity, action, rev);
}

impl Links {
    fn pki(&self) -> Result<Pki, String> {
        Pki::load_or_create(&self.files).map_err(|e| format!("pki: {e:#}"))
    }

    fn me(&self) -> String {
        self.pki()
            .map(|p| p.agent_name())
            .unwrap_or_else(|_| "bia".into())
    }

    fn state_path(&self, name: &str) -> PathBuf {
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || "-_.@".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.files
            .join("state")
            .join("links")
            .join(format!("{safe}.json"))
    }

    fn inbox_dir(&self, name: &str) -> PathBuf {
        self.files.join(crate::chat::inbox_rel(name))
    }

    fn part_path(&self, name: &str, fid: &str) -> PathBuf {
        self.inbox_dir(name).join(".part").join(fid)
    }

    /// This process runs as root; what it writes under files belongs to the files owner
    /// (bia's backups and tools run as that user). `p` and its folders up to files.
    fn own(&self, p: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let Ok(m) = fs::metadata(&self.files) else {
                return;
            };
            if unsafe { libc::geteuid() } != 0 || m.uid() == 0 {
                return;
            }
            let mut cur = Some(p);
            while let Some(c) = cur {
                if c == self.files || !c.starts_with(&self.files) {
                    break;
                }
                let _ = std::os::unix::fs::chown(c, Some(m.uid()), Some(m.gid()));
                cur = c.parent();
            }
        }
    }

    fn load_state(&self, name: &str) -> Option<LinkState> {
        bia_mcp::statefile::read(&self.state_path(name))
    }

    fn save_state(&self, name: &str, st: &LinkState) {
        let p = self.state_path(name);
        if bia_mcp::statefile::write_json(&p, st).is_ok() {
            self.own(&p);
            self.own(&bia_mcp::statefile::backup_path(&p));
        }
    }

    /// The runtime record of `name`, loaded from disk the first time.
    fn rt<'a>(&self, inner: &'a mut Inner, name: &str) -> &'a mut Rt {
        let is_peer = inner.peers.contains_key(name);
        let rt = inner.rt.entry(name.to_string()).or_default();
        if !rt.loaded {
            rt.loaded = true;
            match self.load_state(name) {
                Some(st) => rt.st = st,
                None if is_peer => {
                    // a new peer: keep a link up from the start
                    rt.st.want = true;
                    self.save_state(name, &rt.st);
                }
                None => {}
            }
        }
        rt
    }

    /// A notice for the model about a link (system, on web).
    fn tell(&self, name: &str, text: &str) {
        if self.closing.load(Ordering::Relaxed) {
            return;
        }
        self.bus.log(&format!(
            "  link {name}: {}",
            text.lines().next().unwrap_or("")
        ));
        self.bus.push_inbound(Inbound {
            identity: ID_SYSTEM.into(),
            channel: crate::bus::CH_WEB.into(),
            id: mint_msg_id(),
            text: format!("[web link {name}] {text}"),
        });
    }

    /// Bias with trust both ways (from the trust store).
    fn refresh_peers(&self) {
        let Ok(pki) = self.pki() else { return };
        let peers: HashMap<String, String> = pki
            .peers()
            .into_iter()
            .filter(|p| p.status == "active")
            .map(|p| (p.name, p.url))
            .collect();
        self.inner.lock().unwrap().peers = peers;
    }

    fn is_peer(&self, name: &str) -> bool {
        self.inner.lock().unwrap().peers.contains_key(name)
    }

    /// Chats of the peer links before 1.9 (`state/peers/<name>/`) become those bias'
    /// web chats, once; their link state carries over.
    fn import_old_peer_chats(&self) {
        let dir = self.files.join("state").join("peers");
        let Ok(rd) = fs::read_dir(&dir) else { return };
        for e in rd.flatten() {
            let d = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if !d.is_dir() || d.join("imported").exists() {
                continue;
            }
            let n = crate::chat::import_peer_log(&name, &d.join("chat.jsonl"));
            if let Some(old) = fs::read(d.join("link.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            {
                if self.load_state(&name).is_none() {
                    let st = LinkState {
                        want: old["want"].as_bool().unwrap_or(true),
                        banned_by: old["banned_by"].as_str().unwrap_or("").into(),
                        reached: old["reached"].as_bool().unwrap_or(false),
                        ..Default::default()
                    };
                    self.save_state(&name, &st);
                }
            }
            let _ = fs::write(
                d.join("imported"),
                format!("{n} messages into the web chat\n"),
            );
            self.own(&d.join("imported"));
            if n > 0 {
                self.bus.log(&format!(
                    "  link {name}: {n} messages of the old peer chat are now its web chat"
                ));
            }
        }
    }

    // ---- the outbox (our changes for a bia this bia dials) ----

    fn queue_out(&self, name: &str, action: Value, rev: u64) {
        let mut inner = self.inner.lock().unwrap();
        if !inner.peers.contains_key(name) {
            return;
        }
        let rt = self.rt(&mut inner, name);
        // a message (not an edit, reaction or read mark) brings a link that is down up
        let message = action["t"] == "send";
        let o = Out {
            cid: format!("o{}", hex(&rnd_bytes::<6>())),
            rev,
            action,
        };
        rt.st.outbox.push(o.clone());
        if message && rt.links.is_empty() {
            bring_up(rt, Instant::now());
        }
        self.save_state(name, &rt.st);
        if let Some(l) = rt.links.iter().find(|l| l.dialed) {
            l.w.json(&out_frame(&o));
        }
        drop(inner);
        self.changed.notify_all();
    }

    // ---- admission (server side, before the WebSocket upgrade) ----

    /// Handshakes from `ip`: at most IP_HANDSHAKES_PER_MIN a minute. Err = HTTP status.
    pub fn admit(&self, ip: &str) -> Result<(), u16> {
        let mut inner = self.inner.lock().unwrap();
        let now = Instant::now();
        let hits = inner.ip_hits.entry(ip.to_string()).or_default();
        while hits
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
        {
            hits.pop_front();
        }
        if hits.len() >= IP_HANDSHAKES_PER_MIN {
            return Err(429);
        }
        hits.push_back(now);
        Ok(())
    }

    /// Someone opened `/ws` here (server thread, after `101`): sign them in, then run the
    /// session. `exporter` is this TLS connection's channel binding.
    pub fn accept(
        self: &Arc<Self>,
        tls: SharedTls,
        mut reader: BufReader<SharedTls>,
        exporter: [u8; 32],
        ip: &str,
    ) {
        let refuse = |code: &str| {
            let mut t = tls.clone();
            let _ = t.write_all(&encode_frame(
                1,
                bye_frame(code, "").to_string().as_bytes(),
                None,
            ));
            let _ = t.flush();
            tls.shutdown();
        };
        let _ = tls.set_read_timeout(Some(Duration::from_secs(30)));
        let frame = |reader: &mut BufReader<SharedTls>| -> Option<Value> {
            match crate::server::ws_recv_max(reader, MAX_FRAME) {
                Ok((1, b)) => serde_json::from_slice::<Value>(&b).ok(),
                _ => None,
            }
        };
        // the client's hello first, then our challenge, then its auth
        let Some(hello) = frame(&mut reader).filter(|v| v["t"] == "hello") else {
            tls.shutdown();
            return;
        };
        if hello["proto"].as_u64() != Some(PROTO) {
            refuse("proto");
            return;
        }
        let Ok(pki) = self.pki() else {
            refuse("busy");
            return;
        };
        let nonce = bia_pki::signin::nonce();
        let Ok(bind) = pki.sign_bind(&nonce, &exporter) else {
            refuse("busy");
            return;
        };
        {
            let mut t = tls.clone();
            let ch = json!({"t": "challenge", "proto": PROTO, "nonce": nonce, "bind": bind});
            if t.write_all(&encode_frame(1, ch.to_string().as_bytes(), None))
                .and_then(|_| t.flush())
                .is_err()
            {
                tls.shutdown();
                return;
            }
        }
        let Some(auth) = frame(&mut reader).filter(|v| v["t"] == "auth") else {
            refuse("auth");
            return;
        };
        let id = match verify_auth(&pki, &auth, &nonce, &exporter, ip) {
            // a home computer's brain key opens /ws/brain only, a phone's /ws/phone
            Ok(id) if id.role == crate::brain::ROLE || id.role == crate::phone::ROLE => {
                refuse("role");
                return;
            }
            Ok(id) => id,
            Err(kind) => {
                self.bus
                    .log(&format!("  web: sign-in from {ip} refused ({kind})"));
                refuse(if kind == "revoked" { "revoked" } else { "auth" });
                return;
            }
        };
        let root = id.trust == "root";
        let busy = {
            let inner = self.inner.lock().unwrap();
            inner.rt.values().map(|r| r.links.len()).sum::<usize>() >= MAX_LINKS
                && !inner
                    .rt
                    .get(&id.identity)
                    .is_some_and(|r| !r.links.is_empty())
        };
        if busy || self.closing.load(Ordering::Relaxed) {
            refuse("busy");
            return;
        }
        self.run_link(
            id.identity.clone(),
            Side::Server {
                root,
                serial: id.serial_hint.clone(),
            },
            tls,
            Box::new(reader),
            ip.to_string(),
            Some(hello),
        );
    }

    // ---- dialing another bia ----

    fn dial(self: &Arc<Self>, name: &str) -> Result<(), String> {
        let pki = self.pki()?;
        let p = pki.peer(name).ok_or_else(|| format!("no peer {name}"))?;
        let (ca, cert, key) = pki.peer_tls(name).map_err(|e| format!("{e:#}"))?;
        let (conn, tcp) = client::connect(&p.url).map_err(|e| format!("{e:#}"))?;
        let exporter = client::exporter(&conn).map_err(|e| format!("{e:#}"))?;
        let signin = Signin {
            ca,
            cert,
            key,
            exporter,
        };
        set_sndbuf(&tcp);
        let ip = tcp
            .peer_addr()
            .map(|a| a.ip().to_string())
            .unwrap_or_default();
        let (host, port) = client::split_url(&p.url).map_err(|e| format!("{e:#}"))?;
        let tls = SharedTls::new(conn, tcp).map_err(|e| e.to_string())?;
        let key = base64_std(&rnd_bytes::<16>());
        let hosthdr = if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        let req = format!(
            "GET /ws HTTP/1.1\r\nHost: {hosthdr}\r\nUser-Agent: bia-link\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
        );
        let mut w = tls.clone();
        w.write_all(req.as_bytes())
            .map_err(|e| format!("send: {e}"))?;
        w.flush().map_err(|e| format!("send: {e}"))?;
        let mut reader = BufReader::new(tls.clone());
        let mut status = String::new();
        reader
            .read_line(&mut status)
            .map_err(|e| format!("read: {e}"))?;
        let mut len = 0usize;
        loop {
            let mut h = String::new();
            if reader.read_line(&mut h).map_err(|e| format!("read: {e}"))? == 0
                || h.trim().is_empty()
            {
                break;
            }
            if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                len = v.trim().parse().unwrap_or(0);
            }
        }
        let code: u16 = status
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        if code != 101 {
            let mut body = vec![0u8; len.min(4096)];
            let _ = reader.read_exact(&mut body);
            tls.shutdown();
            let body = String::from_utf8_lossy(&body);
            return Err(match code {
                // a bia before 2.3 wants a TLS client certificate (401/403); a 1.8 one has
                // no /ws for bias (404). A newer bia signs in inside the socket.
                401 | 403 | 404 => {
                    let _ = body;
                    "OLD".into()
                }
                other => format!("{} answered HTTP {other}", p.url),
            });
        }
        {
            let mut inner = self.inner.lock().unwrap();
            let rt = self.rt(&mut inner, name);
            if !rt.st.reached {
                rt.st.reached = true;
                self.save_state(name, &rt.st);
            }
        }
        let me_there = if p.my_identity.is_empty() {
            self.me()
        } else {
            p.my_identity.clone()
        };
        let me = self.clone();
        let name = name.to_string();
        let _ = std::thread::Builder::new()
            .name(format!("link-{name}"))
            .spawn(move || {
                me.run_link(
                    name,
                    Side::Client { me_there, signin },
                    tls,
                    Box::new(reader),
                    ip,
                    None,
                )
            });
        Ok(())
    }

    fn start_dial(self: &Arc<Self>, name: &str) {
        let me = self.clone();
        let name = name.to_string();
        let _ = std::thread::Builder::new().name(format!("link-dial-{name}")).spawn(move || {
            let r = me.dial(&name);
            let mut inner = me.inner.lock().unwrap();
            inner.handshakes = inner.handshakes.saturating_sub(1);
            let rt = me.rt(&mut inner, &name);
            rt.dialing = false;
            let mut tell = None;
            match r {
                Ok(()) => {
                    // the hello is on its way; do not dial again meanwhile
                    rt.next_dial = Some(Instant::now() + backoff(0, rnd01()));
                    if !rt.st.cannot.is_empty() {
                        rt.st.cannot.clear();
                        me.save_state(&name, &rt.st);
                    }
                }
                Err(e) if e == "OLD" => {
                    rt.last_err = format!("{name} runs an older bia (before 1.9)");
                    rt.err_at = Some(Instant::now());
                    rt.next_dial = Some(Instant::now() + Duration::from_secs(3600));
                    if rt.st.cannot.is_empty() {
                        rt.st.cannot = "old".into();
                        me.save_state(&name, &rt.st);
                        tell = Some(format!("{name} runs an older bia: it must update (to bia 1.9 or newer) before you can talk; what you send waits here meanwhile. This bia tries again every hour."));
                    }
                }
                Err(e) if e == "NOTPEER" => {
                    rt.err_at = Some(Instant::now());
                    rt.next_dial = Some(Instant::now() + backoff(rt.attempts.min(4), rnd01()));
                    rt.attempts = rt.attempts.saturating_add(1);
                    if !rt.st.reached {
                        // trust was just set up: it has not collected its certificate yet
                        rt.last_err = format!("{name} does not know this bia yet");
                    } else {
                        rt.last_err = format!("{name} does not accept this bia's certificate any more");
                        if rt.st.cannot.is_empty() {
                            rt.st.cannot = "notpeer".into();
                            rt.next_dial = Some(Instant::now() + Duration::from_secs(3600));
                            me.save_state(&name, &rt.st);
                            tell = Some(format!("{name} refused this bia's certificate (it no longer trusts this bia). Tell root; trust must be set up again to talk. This bia tries again every hour."));
                        }
                    }
                }
                Err(e) => {
                    rt.last_err = e;
                    rt.err_at = Some(Instant::now());
                    rt.next_dial = Some(Instant::now() + backoff(rt.attempts, rnd01()));
                    rt.attempts = rt.attempts.saturating_add(1);
                }
            }
            drop(inner);
            if let Some(t) = tell {
                me.tell(&name, &t);
            }
            me.changed.notify_all();
        });
    }

    // ---- the link itself (runs in its reader thread) ----

    fn run_link(
        self: &Arc<Self>,
        name: String,
        side: Side,
        tls: SharedTls,
        mut reader: Box<dyn Read + Send>,
        ip: String,
        // the client's hello, already read while it signed in (server side)
        first: Option<Value>,
    ) {
        let _ = tls.set_read_timeout(Some(DEAD_AFTER));
        let _ = tls.set_nodelay(true);
        let id = {
            let mut inner = self.inner.lock().unwrap();
            inner.next_id += 1;
            inner.next_id
        };
        let dialed = matches!(side, Side::Client { .. });
        let w = Arc::new(Writer {
            q: Mutex::new(Wq::default()),
            cv: Condvar::new(),
        });
        let (root, serial, me_there, signin) = match side {
            Side::Server { root, serial } => (root, serial, String::new(), None),
            Side::Client { me_there, signin } => (false, String::new(), me_there, Some(signin)),
        };
        let link = Arc::new(Link {
            id,
            peer: name.clone(),
            dialed,
            root,
            serial,
            me_there,
            ip,
            instance: Mutex::new(String::new()),
            active: AtomicBool::new(false),
            w: w.clone(),
            tls: tls.clone(),
            last_rx: Mutex::new(Instant::now()),
            their_bye: Mutex::new(None),
            their_why: Mutex::new(None),
            our_bye: Mutex::new(None),
            replaced: AtomicBool::new(false),
            last_act: Mutex::new(Instant::now()),
            their_idle: Mutex::new(None),
            their_reached: AtomicBool::new(false),
        });
        // writer thread
        {
            let mut out = tls.clone();
            let w = w.clone();
            let _ = std::thread::Builder::new()
                .name(format!("link-w-{name}"))
                .spawn(move || {
                    let mut last = Instant::now();
                    loop {
                        match w.next(last) {
                            Item::Frame(op, payload) => {
                                let mask = if dialed { Some(rnd_bytes::<4>()) } else { None };
                                let f = encode_frame(op, &payload, mask);
                                if out.write_all(&f).and_then(|_| out.flush()).is_err() {
                                    break;
                                }
                                last = Instant::now();
                            }
                            Item::Stop => break,
                        }
                    }
                    let mut q = w.q.lock().unwrap();
                    q.done = true;
                    q.closing = true;
                    w.cv.notify_all();
                });
        }
        // the client says hello first; the server answers with hello once it took the
        // session (or bye when it refuses: banned, a second live session)
        if dialed {
            let (rx, asked, idle) = {
                let mut inner = self.inner.lock().unwrap();
                let rt = self.rt(&mut inner, &name);
                let idle = rt.st.idle;
                (
                    rt.st.rx,
                    rt.st.asked,
                    idle.unwrap_or(self.idle_default.load(Ordering::Relaxed)),
                )
            };
            // redial: this bia comes back by itself (after a restart, a loss, as a new peer),
            // nobody here asked for the link just now. idle/reached: the link metadata (this
            // bia's idle timeout; it can dial the other one, which it just did)
            w.json(&json!({"t": "hello", "proto": PROTO, "name": link.me_there, "ver": env!("CARGO_PKG_VERSION"), "instance": self.instance, "rx": rx, "redial": !asked,
                           "idle": idle, "reached": true}));
        }
        // the other side's hello: the client's came while it signed in; a server first
        // challenges this bia, which checks the server's bind and answers with auth
        let mut first = first;
        let mut challenged = false;
        let registered = loop {
            let v = match first.take() {
                Some(v) => Ok(v),
                None => match crate::server::ws_recv_max(&mut reader, MAX_FRAME) {
                    Ok((1, b)) => serde_json::from_slice::<Value>(&b).map_err(|_| ()),
                    _ => Err(()),
                },
            };
            match v {
                Ok(v) if v["t"] == "challenge" && dialed && !challenged => {
                    challenged = true;
                    let answer = signin
                        .as_ref()
                        .ok_or_else(|| "no sign-in".to_string())
                        .and_then(|s| s.answer(&v));
                    match answer {
                        Ok(a) => w.json(&a),
                        Err(e) => {
                            self.bus.log(&format!("  link {name}: {e}"));
                            link.silent_close("auth");
                            break Err(());
                        }
                    }
                }
                Ok(v) if v["t"] == "hello" => break self.register(&link, &v),
                Ok(v) if v["t"] == "bye" => {
                    link.heard_bye(&v);
                    break Err(());
                }
                _ => break Err(()),
            }
        };
        if registered.is_ok() {
            loop {
                match crate::server::ws_recv_max(&mut reader, MAX_FRAME) {
                    Ok((op, payload)) => {
                        if op != 10 {
                            *link.last_rx.lock().unwrap() = Instant::now();
                        } else if link.last_rx.lock().unwrap().elapsed() > DEAD_AFTER {
                            // only pongs for a while: nothing behind them is alive
                            break;
                        }
                        match op {
                            1 => {
                                if let Ok(v) = serde_json::from_slice::<Value>(&payload) {
                                    if dialed {
                                        self.on_server_frame(&link, &v);
                                    } else {
                                        self.on_client_frame(&link, &v);
                                    }
                                }
                            }
                            2 => {
                                link.talked("chunk");
                                self.on_chunk(&link, &payload)
                            }
                            9 => w.push(10, payload),
                            10 => {}
                            8 => break,
                            _ => {}
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        w.close_with(None);
        // a refusal's bye goes out before the socket closes
        w.wait_done(Instant::now() + BYE_FLUSH);
        tls.shutdown();
        if registered.is_ok() {
            self.on_closed(&link);
        } else {
            self.on_rejected(&link);
        }
    }

    /// The other side's hello: take the session, or refuse it (banned, a second live
    /// session, a copy of a bia).
    fn register(self: &Arc<Self>, link: &Arc<Link>, hello: &Value) -> Result<(), ()> {
        let name = &link.peer;
        let instance = hello["instance"]
            .as_str()
            .filter(|i| !i.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| hex(&rnd_bytes::<8>()));
        let proto = hello["proto"].as_u64().unwrap_or(0);
        if proto != PROTO {
            if link.dialed {
                // the server is a bia before 1.9 (its chat socket speaks the old way)
                link.silent_close("proto");
                let mut inner = self.inner.lock().unwrap();
                let rt = self.rt(&mut inner, name);
                rt.next_dial = Some(Instant::now() + Duration::from_secs(3600));
                let first = rt.st.cannot.is_empty();
                rt.st.cannot = "old".into();
                self.save_state(name, &rt.st);
                drop(inner);
                if first {
                    self.tell(name, &format!("{name} runs an older bia: it must update (to bia 1.9 or newer) before you can talk; what you send waits here meanwhile."));
                }
            } else {
                link.close("proto");
            }
            return Err(());
        }
        *link.instance.lock().unwrap() = instance.clone();
        link.take_meta(hello);
        let me = self.me();
        let mut inner = self.inner.lock().unwrap();
        if self.closing.load(Ordering::Relaxed) {
            drop(inner);
            link.silent_close("shutdown");
            return Err(());
        }
        let is_peer = inner.peers.contains_key(name);
        let rt = self.rt(&mut inner, name);
        if !rt.st.banned_by.is_empty() {
            drop(inner);
            link.close("banned");
            return Err(());
        }
        if !link.dialed && is_peer && rt.st.closed && hello["redial"] == true {
            // this bia closed the link on purpose while the other was away (it never heard):
            // it comes back by itself, and learns now that the link is closed. Only its own
            // web_peer_connect (or ours) opens it again.
            let why = rt.st.closed_why.clone();
            drop(inner);
            link.close_why("disconnect", &why);
            return Err(());
        }
        if !link.dialed && !is_peer {
            // a person or an agent: another tab or device joins the ones open. The same page
            // again (a reconnect) replaces its stale session; past MAX_SESSIONS the one heard
            // from least recently goes.
            let mut gone: Vec<Arc<Link>> = vec![];
            rt.links.retain(|o| {
                let same = !o.dialed && *o.instance.lock().unwrap() == instance;
                if same {
                    gone.push(o.clone());
                }
                !same
            });
            while rt.links.len() >= MAX_SESSIONS {
                let i = (0..rt.links.len())
                    .min_by_key(|&i| *rt.links[i].last_rx.lock().unwrap())
                    .unwrap_or(0);
                gone.push(rt.links.remove(i));
            }
            for o in gone {
                o.silent_close("duplicate");
            }
        } else if let Some(old) = rt.link() {
            let old_instance = old.instance.lock().unwrap().clone();
            if old_instance == instance {
                if old.dialed != link.dialed {
                    // two bias dialed each other at once: both keep the link the lower
                    // name dialed
                    let winner = keep_dialed_by(&me, name);
                    let new_wins = if link.dialed {
                        winner == me
                    } else {
                        winner == name.as_str()
                    };
                    if !new_wins {
                        drop(inner);
                        link.silent_close("duplicate");
                        return Err(());
                    }
                }
                // otherwise the old one is stale (a reload, NAT rebinding, a half-open socket)
                old.silent_close("duplicate");
            } else if old.last_rx.lock().unwrap().elapsed() < DEAD_AFTER {
                // another installation while the live one talks: a second tab or device,
                // or a copy using the same key. It may try again once this one is gone.
                let copy = {
                    let since = *rt.dup_since.get_or_insert_with(Instant::now);
                    let report = since.elapsed() >= COPY_AFTER && !rt.dup_told;
                    rt.dup_told |= report;
                    report
                };
                drop(inner);
                link.silent_close("duplicate_key");
                if copy && self.is_peer(name) {
                    self.tell(name, &format!(
                        "A second machine (from {}) keeps trying to connect as {name} while {name} is connected from {}. It was refused. Tell root now: one of the two machines is a copy using {name}'s key.",
                        link.ip, old.ip
                    ));
                } else {
                    self.bus.log(&format!(
                        "  link {name}: a second session from {} refused (one is live from {})",
                        link.ip, old.ip
                    ));
                }
                return Err(());
            } else {
                // the old one went silent: it is gone
                old.silent_close("duplicate");
            }
        }
        let rt = self.rt(&mut inner, name);
        if link.dialed || is_peer {
            // another bia: this link replaces whatever was there
            rt.links.clear();
        }
        rt.links.push(link.clone());
        let data = std::mem::take(&mut rt.data);
        let sessions = rt.links.iter().filter(|l| !l.dialed).count();
        rt.dup_since = None;
        rt.dup_told = false;
        rt.dialing = false;
        rt.attempts = 0;
        rt.next_dial = None;
        rt.st.banned_us = false;
        rt.st.cannot.clear();
        rt.st.last_up = now_secs();
        rt.st.asked = false;
        rt.st.closed = false;
        rt.st.closed_why.clear();
        rt.st.idle_closed = false;
        let meta = (
            rt.st
                .idle
                .unwrap_or(self.idle_default.load(Ordering::Relaxed)),
            rt.st.reached,
        );
        if is_peer {
            // a link both ends took is wanted again at both, whoever closed the last one:
            // after a loss or a restart either may bring it back
            rt.st.want = true;
        }
        if link.dialed {
            let rev = hello["rev"].as_u64().unwrap_or(0);
            if rev < rt.st.rx {
                // the other bia's copy is younger than what we saw (it was reinstalled)
                rt.st.rx = rev;
            }
            for o in &rt.st.outbox {
                link.w.json(&out_frame(o));
            }
        }
        self.save_state(name, &rt.st);
        drop(inner);
        if !link.dialed {
            let mut h = json!({"t": "hello", "proto": PROTO, "name": me, "ver": env!("CARGO_PKG_VERSION"), "instance": self.instance,
                               "me": {"identity": name, "root": link.root},
                               // what root called this bia ("" while unnamed): the web app's title
                               "called": self.pki().ok().and_then(|p| p.chosen_name()).unwrap_or_default(),
                               // its own web app icon ("" = the built-in one)
                               "icon": crate::icon::rev(),
                               // live sessions of this identity, this one included
                               "sessions": sessions});
            if is_peer {
                // the link metadata for another bia: this end's idle timeout, and whether it
                // can dial that bia (so an idle close can be undone from here too)
                h["idle"] = json!(meta.0);
                h["reached"] = json!(meta.1);
            }
            if let Some(o) = crate::chat::hello_info(name).as_object() {
                for (k, v) in o {
                    h[k] = v.clone();
                }
            }
            link.w.json(&h);
            match hello["rx"].as_u64() {
                Some(rx) => match crate::chat::since(name, rx) {
                    Some(frames) => {
                        for f in &frames {
                            link.w.json(f);
                        }
                    }
                    None => link.w.json(&json!({"t": "reset"})),
                },
                None => {}
            }
        }
        if !link.dialed && sessions > 1 {
            self.tell_sessions(name, Some(link.id));
        }
        self.bus.web_opened(name, &link.ip);
        for f in &data {
            link.w.json(f);
        }
        self.changed.notify_all();
        self.pump(name);
        if link.dialed {
            self.renew_there(name);
        }
        Ok(())
    }

    /// Our certificate at a peer: renewed over HTTPS 30 days before it expires.
    fn renew_there(&self, name: &str) {
        let Ok(pki) = self.pki() else { return };
        if !pki
            .peer_cert_days_left(name)
            .is_some_and(|d| d < RENEW_WITHIN_DAYS)
        {
            return;
        }
        let name = name.to_string();
        let files = self.files.clone();
        let bus = self.bus.clone();
        std::thread::spawn(move || {
            let r = (|| -> Result<(), String> {
                let pki = Pki::load_or_create(&files).map_err(|e| format!("{e:#}"))?;
                let p = pki.peer(&name).ok_or("no such peer")?;
                let (ca, cert, key) = pki.peer_tls(&name).map_err(|e| format!("{e:#}"))?;
                let csr = pki.agent_renew_csr().map_err(|e| format!("{e:#}"))?;
                let r = client::request(
                    &p.url,
                    "POST",
                    "/v1/pki/renew",
                    Some(&json!({"csr": csr})),
                    client::ServerTrust::Ca(&ca),
                    Some((&cert, &key)),
                )
                .map_err(|e| format!("{e:#}"))?;
                if r.status != 200 {
                    return Err(format!("HTTP {} {}", r.status, r.text().trim()));
                }
                pki.peer_save_cert(&name, &r.text())
                    .map_err(|e| format!("{e:#}"))
            })();
            match r {
                Ok(()) => bus.log(&format!(
                    "  link {name}: this bia's certificate there was renewed"
                )),
                Err(e) => bus.log(&format!("  link {name}: renewal there failed: {e}")),
            }
        });
    }

    fn on_rejected(&self, link: &Arc<Link>) {
        if !link.dialed {
            return;
        }
        let bye = link.their_bye.lock().unwrap().clone();
        let why = link.their_why.lock().unwrap().clone();
        let name = &link.peer;
        let Some(reason) = bye else { return };
        let mut inner = self.inner.lock().unwrap();
        let rt = self.rt(&mut inner, name);
        let text = match reason.as_str() {
            "banned" => {
                rt.st.banned_us = true;
                rt.st.want = false;
                Some(format!("{name} banned this bia: it refuses the link. What you send waits here until it lifts the ban."))
            }
            "duplicate_key" => {
                // our own old session there may still count as live (a crash and a quick
                // restart): try again once it has gone quiet; only lasting refusals mean a copy
                rt.next_dial = Some(Instant::now() + DEAD_AFTER + Duration::from_secs(1));
                let since = *rt.dup_since.get_or_insert_with(Instant::now);
                if since.elapsed() >= COPY_AFTER && !rt.dup_told {
                    rt.dup_told = true;
                    Some(format!("{name} keeps refusing this connection: another machine using this bia's key is connected to it. Tell root now: one of the two machines is a copy."))
                } else {
                    None
                }
            }
            "busy" => {
                rt.next_dial = Some(Instant::now() + backoff(rt.attempts.max(3), rnd01()));
                None
            }
            "disconnect" => {
                // it closed the link while this bia was away: do not come back by itself
                rt.st.want = false;
                rt.next_dial = None;
                Some(format!("{name} closed the link while this bia was away, so it stays closed.{} What you send waits here, and sending to {name} asks it for the link again (so does web_peer_connect).", says(&why)))
            }
            _ => None,
        };
        self.save_state(name, &rt.st);
        drop(inner);
        if let Some(t) = text {
            self.tell(name, &t);
        }
        self.changed.notify_all();
    }

    fn on_closed(self: &Arc<Self>, link: &Arc<Link>) {
        let name = link.peer.clone();
        let mut inner = self.inner.lock().unwrap();
        let is_peer = inner.peers.contains_key(&name);
        let rt = self.rt(&mut inner, &name);
        let was = rt.links.len();
        rt.links.retain(|l| l.id != link.id);
        let removed = rt.links.len() != was;
        // the identity's last session went (for another bia: its one link)
        let current = removed && rt.links.is_empty();
        // files coming over it are asked again over another session (or the next one); it
        // may have been replaced already (a reconnect of the same page)
        let pulls = rt.pulls.len();
        rt.pulls.retain(|_, p| p.link != link.id);
        let repull = rt.pulls.len() != pulls && !rt.links.is_empty();
        if current {
            rt.st.last_down = now_secs();
            rt.unsaved = 0;
        }
        let others = removed && !rt.links.is_empty() && !link.dialed;
        let theirs = link.their_bye.lock().unwrap().clone();
        let why = link.their_why.lock().unwrap().clone();
        let ours = link.our_bye.lock().unwrap().clone();
        let mut tell = None;
        if current
            && !link.replaced.load(Ordering::Relaxed)
            && !self.closing.load(Ordering::Relaxed)
        {
            match (theirs.as_deref(), ours.as_deref()) {
                (Some(r), _) if BYE_RESTARTS.contains(&r) => {
                    rt.attempts = 0;
                    rt.next_dial = Some(Instant::now() + backoff(0, rnd01()));
                }
                // whichever side dialed: another bia closed the link for good
                (Some("banned"), _) => {
                    rt.st.want = false;
                    rt.st.banned_us = true;
                    tell = Some(format!("{name} banned this bia: it refuses the link. What you send waits here until it lifts the ban."));
                }
                (Some("revoked"), _) => {
                    rt.st.want = false;
                    tell = Some(format!("{name} no longer trusts this bia (its certificate there was revoked). Tell root; trust must be set up again (web_peer_add) to talk."));
                }
                // quiet past the idle timeout both ends run on: no redial; a send brings it back
                (Some("idle"), _) | (_, Some("idle")) => {
                    rt.st.want = false;
                    rt.st.idle_closed = true;
                    rt.next_dial = None;
                }
                (Some("disconnect"), _) => {
                    rt.st.want = false;
                    if is_peer {
                        tell = Some(format!("{name} closed the link, so it stays closed.{} What you send waits here, and sending to {name} asks it for the link again (so does web_peer_connect).", says(&why)));
                    }
                }
                (_, Some(_)) => {}
                _ => {
                    // network loss: redial at once (jittered)
                    rt.attempts = 0;
                    rt.next_dial = Some(
                        Instant::now() + Duration::from_millis(500 + (rnd01() * 2500.0) as u64),
                    );
                }
            }
        }
        self.save_state(&name, &rt.st);
        drop(inner);
        crate::bus::Bus::web_closed(&self.bus, &name);
        if let Some(t) = tell {
            self.tell(&name, &t);
        }
        if others {
            self.tell_sessions(&name, None);
        }
        if repull {
            self.pump(&name);
        }
        self.changed.notify_all();
    }

    /// The other bia's agent sent ours something for the program, not for the chat (signed
    /// rules, colleague checks): only from a bia trusted both ways.
    fn on_data(&self, name: &str, v: &Value) {
        if self.is_peer(name) && v["data"].is_object() {
            self.bus
                .event(json!({"t": "peer_data", "peer": name, "data": v["data"]}));
        }
    }

    /// Our agent's `data` for another bia: over the link that is up, or kept (the newest
    /// DATA_KEPT) while the link is brought up. Returns whether it went out now.
    fn send_data(&self, name: &str, data: Value) -> Result<bool, String> {
        self.require_peer(name)?;
        let f = json!({"t": "data", "data": data});
        let mut inner = self.inner.lock().unwrap();
        let rt = self.rt(&mut inner, name);
        if let Some(l) = rt.link() {
            l.w.json(&f);
            return Ok(true);
        }
        // a program's exchange does not open again what somebody closed on purpose: a message
        // does. (An idle close is nobody's purpose.)
        if rt.st.closed || (!rt.st.want && !rt.st.idle_closed) {
            return Err(format!("the link with {name} was closed on purpose"));
        }
        if rt.data.len() >= DATA_KEPT {
            rt.data.pop_front();
        }
        rt.data.push_back(f);
        let dialing = bring_up(rt, Instant::now());
        self.save_state(name, &rt.st);
        drop(inner);
        self.changed.notify_all();
        if dialing {
            Ok(false)
        } else {
            Err(format!("{name} cannot be reached now"))
        }
    }

    /// The identity's sessions learn how many are open now (`sessions {n}`), all but `skip`
    /// (which had it in its hello).
    fn tell_sessions(&self, name: &str, skip: Option<u64>) {
        let all: Vec<Arc<Link>> = self
            .inner
            .lock()
            .unwrap()
            .rt
            .get(name)
            .map(|r| r.links.iter().filter(|l| !l.dialed).cloned().collect())
            .unwrap_or_default();
        let f = json!({"t": "sessions", "n": all.len()});
        for l in all.iter().filter(|l| Some(l.id) != skip) {
            l.w.json(&f);
        }
    }

    // ---- frames ----

    /// What a client sent this server: actions, acks, file transfer.
    fn on_client_frame(self: &Arc<Self>, link: &Arc<Link>, v: &Value) {
        let name = link.peer.as_str();
        link.talked(v["t"].as_str().unwrap_or(""));
        match v["t"].as_str().unwrap_or("") {
            "ping" | "typing" => {}
            "data" => self.on_data(name, v),
            "link" => link.take_meta(v),
            "active" => link
                .active
                .store(v["on"].as_bool().unwrap_or(false), Ordering::Relaxed),
            "ack" => {
                // a session has the chat up to seq (delivered: no push needed for it); a bia
                // that dialed us has our changes up to seq: its outbox here is done
                let seq = v["seq"].as_u64().unwrap_or(0);
                let mut inner = self.inner.lock().unwrap();
                {
                    let rt = self.rt(&mut inner, name);
                    rt.delivered = rt.delivered.max(seq);
                }
                if inner.peers.contains_key(name) {
                    let rt = self.rt(&mut inner, name);
                    let n = rt.st.outbox.len();
                    rt.st.outbox.retain(|o| o.rev > seq);
                    if rt.st.outbox.len() != n {
                        self.save_state(name, &rt.st);
                    }
                }
            }
            "bye" => {
                // the client is leaving (a tab closing): its session ends now, so the
                // next one of this identity is not kept waiting
                link.heard_bye(v);
                self.peer_moved(link, v);
                link.tls.shutdown();
            }
            "fget" | "fack" | "fdone" | "frefuse" | "fcancel" => self.on_file_frame(link, v),
            _ => {
                if self.slow_down(name) {
                    std::thread::sleep(Duration::from_secs(1));
                }
                let cid = v.get("cid").cloned().unwrap_or(Value::Null);
                let ack = match crate::chat::action(name, link.root, v) {
                    Ok(r) => json!({"t": "ack", "cid": cid, "ok": true, "r": r}),
                    Err(e) => json!({"t": "ack", "cid": cid, "ok": false, "error": e}),
                };
                link.w.json(&ack);
                if v["t"] == "send" {
                    // its files are pulled from this page first (another tab may not have them)
                    let instance = link.instance.lock().unwrap().clone();
                    let mut inner = self.inner.lock().unwrap();
                    let rt = self.rt(&mut inner, name);
                    for f in v["files"].as_array().into_iter().flatten() {
                        if let Some(fid) = f["fid"].as_str() {
                            rt.file_from
                                .entry(fid.to_ascii_lowercase())
                                .or_insert_with(|| instance.clone());
                        }
                    }
                    drop(inner);
                    self.pump(name);
                }
            }
        }
    }

    /// What the bia this one dialed sent: its copy of the chat, acks of our actions,
    /// file transfer.
    fn on_server_frame(self: &Arc<Self>, link: &Arc<Link>, v: &Value) {
        let name = link.peer.as_str();
        link.talked(v["t"].as_str().unwrap_or(""));
        match v["t"].as_str().unwrap_or("") {
            "link" => link.take_meta(v),
            "data" => self.on_data(name, v),
            "m" | "gone" => {
                let seq = v["seq"].as_u64().unwrap_or(0);
                if v["t"] == "m" {
                    if let Err(e) = crate::chat::apply_remote(name, &link.me_there, &v["m"]) {
                        self.bus.log(&format!("  link {name}: {e}"));
                    }
                } else {
                    let ids: Vec<String> = v["ids"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect();
                    crate::chat::apply_remote_gone(name, &ids);
                }
                link.w.json(&json!({"t": "ack", "seq": seq}));
                {
                    let mut inner = self.inner.lock().unwrap();
                    let rt = self.rt(&mut inner, name);
                    if seq > rt.st.rx {
                        rt.st.rx = seq;
                    }
                    rt.unsaved += 1;
                    if rt.unsaved >= 20 {
                        rt.unsaved = 0;
                        self.save_state(name, &rt.st);
                    }
                }
                self.pump(name);
            }
            "reset" => {
                // we are behind its tombstones: take its latest messages as they are
                link.w
                    .json(&json!({"t": "hist", "cid": "reset", "limit": 200}));
            }
            "ack" => {
                let cid = v["cid"].as_str().unwrap_or("");
                if cid == "reset" {
                    for m in v["r"]["messages"].as_array().into_iter().flatten() {
                        let _ = crate::chat::apply_remote(name, &link.me_there, m);
                    }
                    let rev = v["r"]["rev"].as_u64().unwrap_or(0);
                    let mut inner = self.inner.lock().unwrap();
                    let rt = self.rt(&mut inner, name);
                    rt.st.rx = rt.st.rx.max(rev);
                    self.save_state(name, &rt.st);
                    drop(inner);
                    self.pump(name);
                    return;
                }
                if v["ok"] != true {
                    self.bus.log(&format!(
                        "  link {name}: refused {cid}: {}",
                        v["error"].as_str().unwrap_or("")
                    ));
                }
                let mut inner = self.inner.lock().unwrap();
                let rt = self.rt(&mut inner, name);
                rt.st.outbox.retain(|o| o.cid != cid);
                rt.unsaved = 0;
                self.save_state(name, &rt.st);
            }
            "bye" => {
                link.heard_bye(v);
                self.peer_moved(link, v);
            }
            "fget" | "fack" | "fdone" | "frefuse" | "fcancel" => self.on_file_frame(link, v),
            _ => {}
        }
    }

    /// An identity sending more than RATE_PER_MIN actions a minute is slowed, not cut off.
    fn slow_down(&self, name: &str) -> bool {
        let mut inner = self.inner.lock().unwrap();
        let rt = self.rt(&mut inner, name);
        let now = Instant::now();
        while rt
            .rate
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(60))
        {
            rt.rate.pop_front();
        }
        rt.rate.push_back(now);
        rt.rate.len() > RATE_PER_MIN
    }

    // ---- files ----

    fn on_file_frame(self: &Arc<Self>, link: &Arc<Link>, v: &Value) {
        let name = link.peer.as_str();
        let fid = v["fid"].as_str().unwrap_or("").to_ascii_lowercase();
        match v["t"].as_str().unwrap_or("") {
            "fget" => {
                let off = v["off"].as_u64().unwrap_or(0);
                let Some(raw) = unhex32(&fid) else { return };
                match crate::chat::file_by_fid(name, &fid) {
                    Some((path, size)) => link.w.add_job(Job {
                        fid,
                        raw,
                        path,
                        off: off.min(size),
                        end: size,
                        acked: off.min(size),
                    }),
                    None => link
                        .w
                        .json(&json!({"t": "frefuse", "fid": fid, "reason": "no such file here"})),
                }
            }
            "fack" => link.w.acked(&fid, v["off"].as_u64().unwrap_or(0)),
            "fdone" => link.w.drop_job(&fid),
            "frefuse" => {
                link.w.drop_job(&fid);
                // a file we were pulling over this session that it cannot give: another
                // session of the identity may have it (the page that sent it, which may come
                // back); only when none is left to ask does the message go without it
                let give_up = {
                    let mut inner = self.inner.lock().unwrap();
                    let rt = self.rt(&mut inner, name);
                    if rt.pulls.get(&fid).is_some_and(|p| p.link == link.id) {
                        rt.pulls.remove(&fid);
                        let instance = link.instance.lock().unwrap().clone();
                        let tried = rt.tried.entry(fid.clone()).or_default();
                        if !tried.contains(&instance) {
                            tried.push(instance);
                        }
                        let tried = tried.clone();
                        let untried_live = rt
                            .links
                            .iter()
                            .any(|l| !tried.contains(&*l.instance.lock().unwrap()));
                        let owner_away = rt.file_from.get(&fid).is_some_and(|o| !tried.contains(o));
                        Some(!untried_live && !owner_away)
                    } else {
                        None
                    }
                };
                match give_up {
                    Some(true) => {
                        let why = v["reason"]
                            .as_str()
                            .unwrap_or("the sender refused it")
                            .to_string();
                        self.settle(name, &fid, None, &why);
                    }
                    Some(false) => self.pump(name),
                    None => {}
                }
            }
            "fcancel" => self.settle(name, &fid, None, "the sender cancelled it"),
            _ => {}
        }
    }

    /// Start pulling what the identity listed and is not here yet.
    fn pump(self: &Arc<Self>, name: &str) {
        let want = crate::chat::pending_pulls(name);
        if want.is_empty() {
            return;
        }
        let mut refuse = vec![];
        {
            let mut inner = self.inner.lock().unwrap();
            let total: usize = inner.rt.values().map(|r| r.pulls.len()).sum();
            let rt = self.rt(&mut inner, name);
            if rt.links.is_empty() {
                return;
            }
            let mut pulling = total;
            for (fid, _fname, size) in want {
                if rt.pulls.contains_key(&fid) {
                    continue;
                }
                let have = fs::metadata(self.part_path(name, &fid))
                    .map(|m| m.len())
                    .unwrap_or(0);
                let free = free_bytes(&self.files);
                if free < size.saturating_sub(have) + DISK_MARGIN {
                    refuse.push((
                        fid,
                        format!("not enough disk space here ({} MB free)", free >> 20),
                    ));
                    continue;
                }
                if rt.pulls.len() >= PULLS_PER_LINK || pulling >= PULLS_TOTAL {
                    continue;
                }
                // the page that sent it, else the newest session that has not refused it
                let tried = rt.tried.get(&fid).cloned().unwrap_or_default();
                let owner = rt.file_from.get(&fid).cloned();
                let live: Vec<&Arc<Link>> = rt
                    .links
                    .iter()
                    .filter(|l| !tried.contains(&*l.instance.lock().unwrap()))
                    .collect();
                let Some(link) = live
                    .iter()
                    .find(|l| owner.as_deref() == Some(l.instance.lock().unwrap().as_str()))
                    .or(live.last())
                    .map(|l| (*l).clone())
                else {
                    continue;
                };
                rt.pulls.insert(
                    fid.clone(),
                    Pull {
                        size,
                        link: link.id,
                    },
                );
                pulling += 1;
                if size == 0 {
                    // nothing to pull: an empty file is complete
                    let part = self.part_path(name, &fid);
                    let _ = fs::create_dir_all(part.parent().unwrap());
                    let _ = fs::write(&part, b"");
                    refuse.push((fid, String::new()));
                    continue;
                }
                link.w.json(&json!({"t": "fget", "fid": fid, "off": have}));
            }
        }
        for (fid, why) in refuse {
            if why.is_empty() {
                let part = self.part_path(name, &fid);
                self.finish_pull(name, &fid, &part);
            } else {
                let all = self
                    .inner
                    .lock()
                    .unwrap()
                    .rt
                    .get(name)
                    .map(|r| r.links.clone())
                    .unwrap_or_default();
                for l in all {
                    l.w.json(&json!({"t": "frefuse", "fid": fid, "reason": why}));
                }
                self.settle(name, &fid, None, &why);
            }
        }
    }

    fn on_chunk(self: &Arc<Self>, link: &Arc<Link>, b: &[u8]) {
        let name = link.peer.as_str();
        let Some((fid, off, data)) = parse_chunk(b) else {
            return;
        };
        let Some(size) = self
            .inner
            .lock()
            .unwrap()
            .rt
            .get(name)
            .and_then(|r| r.pulls.get(&fid).copied())
            .filter(|p| p.link == link.id)
            .map(|p| p.size)
        else {
            return;
        };
        let part = self.part_path(name, &fid);
        let _ = fs::create_dir_all(part.parent().unwrap());
        let have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
        if off != have {
            // out of step (after a reconnect): ask again from what is here
            if off > have {
                link.w.json(&json!({"t": "fget", "fid": fid, "off": have}));
            }
            return;
        }
        let take = (data.len() as u64).min(size.saturating_sub(have)) as usize;
        let ok = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part)
            .and_then(|mut f| f.write_all(&data[..take]))
            .is_ok();
        if !ok {
            link.w.json(
                &json!({"t": "frefuse", "fid": fid, "reason": "the receiver could not write it"}),
            );
            self.settle(name, &fid, None, "could not write it here");
            return;
        }
        if have == 0 {
            self.own(&part);
        }
        let have = have + take as u64;
        link.w.json(&json!({"t": "fack", "fid": fid, "off": have}));
        if have >= size {
            self.finish_pull(name, &fid, &part);
        }
    }

    /// A pull is complete: check the hash, move it into the inbox.
    fn finish_pull(self: &Arc<Self>, name: &str, fid: &str, part: &Path) {
        let link = self.inner.lock().unwrap().rt.get(name).and_then(|r| {
            r.pulls
                .get(fid)
                .and_then(|p| r.find(p.link))
                .or_else(|| r.link())
        });
        let sum = crate::chat::sha256_file(part).unwrap_or_default();
        if sum != fid {
            let _ = fs::remove_file(part);
            if let Some(l) = &link {
                l.w.json(&json!({"t": "frefuse", "fid": fid, "reason": "it arrived damaged (checksum mismatch)"}));
            }
            self.settle(name, fid, None, "it arrived damaged (checksum mismatch)");
            return;
        }
        if let Some(l) = &link {
            l.w.json(&json!({"t": "fdone", "fid": fid}));
        }
        self.settle(name, fid, Some(part), "");
    }

    /// A pull ended: the file (from `part`) or why not reaches the chat store.
    fn settle(self: &Arc<Self>, name: &str, fid: &str, part: Option<&Path>, err: &str) {
        let fname = crate::chat::pending_pulls(name)
            .into_iter()
            .find(|(f, _, _)| f == fid)
            .map(|(_, n, _)| n)
            .unwrap_or_else(|| "file".into());
        {
            let mut inner = self.inner.lock().unwrap();
            if let Some(rt) = inner.rt.get_mut(name) {
                rt.pulls.remove(fid);
                rt.file_from.remove(fid);
                rt.tried.remove(fid);
            }
        }
        match part {
            Some(p) => {
                let dest = bia_mcp::inbox::claim(&self.inbox_dir(name), &fname)
                    .ok()
                    .filter(|d| {
                        let moved = fs::rename(p, d).is_ok();
                        if !moved {
                            let _ = fs::remove_file(d);
                        }
                        moved
                    });
                if let Some(dest) = dest {
                    self.own(&dest);
                    crate::chat::file_settled(name, fid, Ok(&dest));
                } else {
                    crate::chat::file_settled(name, fid, Err("could not move it into the inbox"));
                }
            }
            None => crate::chat::file_settled(name, fid, Err(err)),
        }
        self.pump(name);
    }

    // ---- the timer ----

    fn tick(self: &Arc<Self>) {
        let n = self.ticks.fetch_add(1, Ordering::Relaxed);
        // peers set up or removed (at either end), every 5 s
        if n % 5 == 0 {
            let before: HashSet<String> =
                self.inner.lock().unwrap().peers.keys().cloned().collect();
            self.refresh_peers();
            let mut inner = self.inner.lock().unwrap();
            let now: Vec<String> = inner.peers.keys().cloned().collect();
            for name in &now {
                let fresh = !before.contains(name)
                    && !inner.rt.contains_key(name)
                    && self.load_state(name).is_none();
                let rt = self.rt(&mut inner, name);
                if fresh {
                    rt.next_dial = Some(Instant::now());
                }
            }
            // a removed peer's links go (it may still come back as an ordinary client)
            let gone: Vec<Arc<Link>> = inner
                .rt
                .iter_mut()
                .filter(|(k, _)| before.contains(*k) && !now.contains(k))
                .flat_map(|(_, r)| std::mem::take(&mut r.links))
                .collect();
            drop(inner);
            for l in gone {
                l.close("revoked");
            }
        }
        let now = Instant::now();
        let mut dial = vec![];
        {
            let mut inner = self.inner.lock().unwrap();
            let mut hs = inner.handshakes;
            let names: Vec<String> = inner.peers.keys().cloned().collect();
            for name in names {
                let has_url = inner.peers.get(&name).is_some_and(|u| !u.is_empty());
                let rt = self.rt(&mut inner, &name);
                if !rt.links.is_empty() || !has_url {
                    continue;
                }
                let can = rt.st.want && rt.st.banned_by.is_empty() && !rt.dialing;
                if can && rt.next_dial.is_none_or(|t| now >= t) && hs < MAX_HANDSHAKES {
                    // wanted but never scheduled (start-up): dial now
                    rt.dialing = true;
                    rt.next_dial = None;
                    hs += 1;
                    dial.push(name.clone());
                }
            }
            inner.handshakes = hs;
        }
        for name in dial {
            self.start_dial(&name);
        }
        self.close_idle();
        // sessions silent for DEAD_AFTER (only pongs, or nothing) are gone
        let silent: Vec<Arc<Link>> = self
            .inner
            .lock()
            .unwrap()
            .rt
            .values()
            .flat_map(|r| r.links.clone())
            .filter(|l| l.last_rx.lock().unwrap().elapsed() > DEAD_AFTER)
            .collect();
        for l in silent {
            l.tls.shutdown();
        }
        // sessions whose certificate here was revoked or expired go
        if n % 30 == 0 {
            if let Ok(pki) = self.pki() {
                let links: Vec<Arc<Link>> = self
                    .inner
                    .lock()
                    .unwrap()
                    .rt
                    .values()
                    .flat_map(|r| r.links.clone())
                    .filter(|l| !l.dialed && !l.serial.is_empty())
                    .collect();
                for l in links {
                    let ok = pki.issued_meta(&l.serial).is_none_or(|m| {
                        // a renewed certificate's link stays: it moves to the new one next time
                        (!m.revoked || pki.renewed(&m.serial))
                            && (m.not_after == 0 || m.not_after > now_secs())
                    });
                    if !ok {
                        l.close("revoked");
                    }
                }
            }
        }
        if n % 3600 == 60 {
            self.cleanup();
        }
    }

    /// Unfinished transfers older than 3 days.
    fn cleanup(&self) {
        let now = now_secs();
        let Ok(rd) = fs::read_dir(self.files.join("inbox").join("web")) else {
            return;
        };
        for d in rd.flatten() {
            if let Ok(parts) = fs::read_dir(d.path().join(".part")) {
                for e in parts.flatten() {
                    if e.metadata()
                        .is_ok_and(|m| now.saturating_sub(mtime(&m)) > KEEP_PARTIAL_SECS)
                    {
                        let _ = fs::remove_file(e.path());
                    }
                }
            }
        }
    }

    /// Another bia said in its `bye` that its web app moves to `v["port"]`.
    fn peer_moved(&self, link: &Link, v: &Value) {
        let Some(port) = v["port"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p > 0)
        else {
            return;
        };
        match self.pki().and_then(|pki| {
            pki.peer_moved(&link.peer, port)
                .map_err(|e| format!("{e:#}"))
        }) {
            Ok(Some(url)) => self
                .bus
                .log(&format!("  web: {} moved its web app to {url}", link.peer)),
            Ok(None) => {}
            Err(e) => self.bus.log(&format!(
                "  web: {} moved to port {port}, not saved: {e}",
                link.peer
            )),
        }
    }

    fn shutdown(&self, reason: &str, moved: Option<u16>) {
        if self.closing.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut bye = bye_frame(reason, "");
        if let Some(port) = moved {
            bye["port"] = port.into();
        }
        let links: Vec<Arc<Link>> = self
            .inner
            .lock()
            .unwrap()
            .rt
            .values()
            .flat_map(|r| r.links.clone())
            .collect();
        for l in &links {
            *l.our_bye.lock().unwrap() = Some(reason.to_string());
            l.w.close_with(Some(&bye));
        }
        let until = Instant::now() + BYE_FLUSH;
        for l in &links {
            l.w.wait_done(until);
            l.tls.shutdown();
        }
        if !links.is_empty() {
            self.bus.log(&format!(
                "  web: said bye ({reason}) to {}",
                links
                    .iter()
                    .map(|l| l.peer.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }

    // ---- what the tools do ----

    /// The idle timeout this end runs on with `name` (its own setting, else the default).
    fn my_idle(&self, rt: &Rt) -> u64 {
        rt.st
            .idle
            .unwrap_or(self.idle_default.load(Ordering::Relaxed))
    }

    /// Close links with other bias that carried nothing but pings for the timeout both ends
    /// run on. Only when either end can bring it back (each has dialed the other before),
    /// and nothing is still on its way (outbox, files).
    fn close_idle(&self) {
        let mut close = vec![];
        {
            let mut inner = self.inner.lock().unwrap();
            let names: Vec<String> = inner.peers.keys().cloned().collect();
            for name in names {
                let has_url = inner.peers.get(&name).is_some_and(|u| !u.is_empty());
                let rt = self.rt(&mut inner, &name);
                let Some(l) = rt.link() else { continue };
                let secs = idle_of_link(self.my_idle(rt), *l.their_idle.lock().unwrap());
                if secs == 0 || l.last_act.lock().unwrap().elapsed() < Duration::from_secs(secs) {
                    continue;
                }
                let we_can = l.dialed || (rt.st.reached && has_url);
                let they_can = !l.dialed || l.their_reached.load(Ordering::Relaxed);
                let busy =
                    !rt.st.outbox.is_empty() || !rt.pulls.is_empty() || !l.w.sending().is_empty();
                if !we_can || !they_can || busy {
                    continue;
                }
                rt.st.want = false;
                rt.st.idle_closed = true;
                rt.next_dial = None;
                self.save_state(&name, &rt.st);
                close.push((name, l, secs));
            }
        }
        for (name, l, secs) in close {
            self.bus
                .log(&format!("  link {name}: closed after {secs} s idle"));
            *l.our_bye.lock().unwrap() = Some("idle".into());
            l.w.close_with(Some(
                &json!({"t": "bye", "reason": "idle", "idle": secs, "why": idle_why(secs)}),
            ));
            let (tls, w) = (l.tls.clone(), l.w.clone());
            std::thread::spawn(move || {
                w.wait_done(Instant::now() + BYE_FLUSH);
                tls.shutdown();
            });
        }
    }

    /// `web_peer_idle`: set the idle timeout for all peers (`peer` None) or one (`secs`
    /// None = back to the default). The other bia hears it at once (`link {idle}`).
    pub fn set_idle(&self, peer: Option<&str>, secs: Option<u64>) -> Result<String, String> {
        let secs = secs.map(|s| if s == 0 { 0 } else { clamp_idle(s) });
        let names: Vec<String> = match peer {
            Some(p) => {
                self.require_peer(p)?;
                self.refresh_peers();
                vec![p.to_string()]
            }
            None => {
                let s = secs.ok_or("seconds is required without a peer")?;
                let p = idle_path(&self.files);
                bia_mcp::statefile::write_json(&p, &json!({"secs": s}))
                    .map_err(|e| format!("{}: {e}", p.display()))?;
                self.own(&p);
                self.idle_default.store(s, Ordering::Relaxed);
                self.inner.lock().unwrap().peers.keys().cloned().collect()
            }
        };
        let mut inner = self.inner.lock().unwrap();
        for name in &names {
            let rt = self.rt(&mut inner, name);
            if peer.is_some() {
                rt.st.idle = secs;
                self.save_state(name, &rt.st);
            }
            let mine = self.my_idle(rt);
            if let Some(l) = rt.link() {
                l.w.json(&json!({"t": "link", "idle": mine, "reached": rt.st.reached || l.dialed}));
            }
        }
        drop(inner);
        let what = |s: u64| {
            if s == 0 {
                "kept up while idle".to_string()
            } else {
                format!("closed after {s} s without messages")
            }
        };
        Ok(match (peer, secs) {
            (Some(p), Some(s)) => format!("the link with {p} is {} from this end (the other bia is told; with 0 at either end it stays up, otherwise the longer timeout counts)", what(s)),
            (Some(p), None) => format!("the link with {p} uses the default again: {}", what(self.idle_default.load(Ordering::Relaxed))),
            (None, Some(s)) => format!("links with other bias are {} by default (peers told; a peer's own setting still counts)", what(s)),
            (None, None) => unreachable!(),
        })
    }

    fn require_peer(&self, name: &str) -> Result<(), String> {
        let pki = self.pki()?;
        match pki.peer(name) {
            Some(p) if p.status == "active" => Ok(()),
            Some(p) => Err(format!(
                "{name} is not an active peer ({}); see web_peer_list",
                p.status
            )),
            None => Err(format!("no peer {name}; peers: {}", {
                let n: Vec<String> = pki.peers().into_iter().map(|p| p.name).collect();
                if n.is_empty() {
                    "(none)".to_string()
                } else {
                    n.join(", ")
                }
            })),
        }
    }

    /// Open (or keep) the link with a peer; waits up to 15 s for it.
    pub fn connect(self: &Arc<Self>, name: &str) -> Result<String, String> {
        self.require_peer(name)?;
        self.refresh_peers();
        let start = Instant::now();
        {
            let mut inner = self.inner.lock().unwrap();
            let rt = self.rt(&mut inner, name);
            if !rt.st.banned_by.is_empty() {
                return Err(format!(
                    "{name} is banned here (by {}); web_peer_unban first",
                    rt.st.banned_by
                ));
            }
            if !rt.links.is_empty() {
                return Ok(format!("{name} is already connected"));
            }
            rt.st.want = true;
            rt.st.asked = true;
            rt.st.closed = false;
            rt.st.closed_why.clear();
            rt.st.banned_us = false;
            rt.attempts = 0;
            rt.next_dial = Some(Instant::now());
            self.save_state(name, &rt.st);
        }
        let mut inner = self.inner.lock().unwrap();
        loop {
            let rt = self.rt(&mut inner, name);
            if !rt.links.is_empty() {
                return Ok(format!("connected to {name}"));
            }
            if rt.st.banned_us {
                return Err(format!(
                    "{name} banned this bia; what you send waits here until it lifts the ban"
                ));
            }
            if rt.err_at.is_some_and(|t| t > start) && !rt.dialing {
                let e = rt.last_err.clone();
                let nat = if rt.st.reached {
                    ""
                } else {
                    " This bia has never reached it directly: if it is behind NAT, only it can open the link."
                };
                return Ok(format!("not connected yet: {e}. This bia keeps trying (backing off up to 10 min); what you send waits until the link is up.{nat}"));
            }
            let left = Duration::from_secs(15).saturating_sub(start.elapsed());
            if left.is_zero() {
                return Ok(format!("{name} has not answered yet; this bia keeps trying, and what you send waits until the link is up"));
            }
            inner = self
                .changed
                .wait_timeout(inner, left.min(Duration::from_millis(500)))
                .unwrap()
                .0;
        }
    }

    /// `why`: what the other bia's model is told with it.
    pub fn disconnect(&self, name: &str, why: &str) -> Result<String, String> {
        self.require_peer(name)?;
        let why = clean_why(why);
        if why.is_empty() {
            return Err(format!(
                "reason is required: one line telling {name} why the link is closed"
            ));
        }
        let link = {
            let mut inner = self.inner.lock().unwrap();
            let rt = self.rt(&mut inner, name);
            rt.st.want = false;
            rt.st.asked = false;
            rt.st.closed = true;
            rt.st.closed_why = why.clone();
            rt.next_dial = None;
            self.save_state(name, &rt.st);
            rt.links.clone()
        };
        Ok(match link.is_empty() {
            false => {
                for l in &link {
                    l.close_why("disconnect", &why);
                }
                format!("disconnected from {name} and told it why. Neither bia brings the link back by itself, also after a restart; {name} can still ask for it again with its own web_peer_connect (web_peer_ban keeps it out). What you send meanwhile waits")
            }
            true => format!("{name} was not connected; this bia stopped trying to reach it, and when {name} comes back by itself it is told the link is closed and why"),
        })
    }

    /// Refuse an identity's sessions (anyone: a person, an agent, a bia).
    pub fn ban(&self, name: &str, by: &str) -> Result<String, String> {
        if name.is_empty() || name == crate::bus::ID_ROOT {
            return Err("root cannot be banned".into());
        }
        let link = {
            let mut inner = self.inner.lock().unwrap();
            let rt = self.rt(&mut inner, name);
            if rt.st.banned_by == "root" && by != "root" {
                return Ok(format!("{name} is already banned by root"));
            }
            rt.st.banned_by = by.to_string();
            rt.st.want = false;
            self.save_state(name, &rt.st);
            rt.links.clone()
        };
        for l in link {
            l.close("banned");
        }
        Ok(format!("banned {name}: its sessions are refused until web_peer_unban; it is told when it tries"))
    }

    pub fn unban(self: &Arc<Self>, name: &str, by: &str) -> Result<String, String> {
        {
            let mut inner = self.inner.lock().unwrap();
            let rt = self.rt(&mut inner, name);
            if rt.st.banned_by.is_empty() {
                return Ok(format!("{name} is not banned"));
            }
            if rt.st.banned_by == "root" && by != "root" {
                return Err(format!("root banned {name}; only root can unban it"));
            }
            rt.st.banned_by.clear();
            self.save_state(name, &rt.st);
        }
        if self.require_peer(name).is_ok() {
            let r = self.connect(name)?;
            return Ok(format!("unbanned {name}; {r}"));
        }
        Ok(format!("unbanned {name}; it can connect again"))
    }

    /// Stop the files of one of our messages from going to a peer.
    pub fn cancel(&self, name: &str, message_id: &str) -> Result<String, String> {
        let all = self
            .inner
            .lock()
            .unwrap()
            .rt
            .get(name)
            .map(|r| r.links.clone())
            .unwrap_or_default();
        let sending: Vec<String> = all
            .iter()
            .flat_map(|l| l.w.sending().into_iter().map(|(f, _, _)| f))
            .collect();
        let fids = crate::chat::message_fids(name, message_id);
        let hit: Vec<&String> = fids.iter().filter(|f| sending.contains(f)).collect();
        if hit.is_empty() {
            return Err(format!(
                "no file of message {message_id} is going to {name} now"
            ));
        }
        for l in &all {
            let theirs: Vec<String> = l.w.sending().into_iter().map(|(f, _, _)| f).collect();
            for fid in hit.iter().filter(|f| theirs.contains(f)) {
                l.w.drop_job(fid);
                l.w.json(&json!({"t": "fcancel", "fid": fid}));
            }
        }
        Ok(format!(
            "stopped {} file(s) of {message_id}; {name} gets the message without them",
            hit.len()
        ))
    }

    /// Close at once every link signed in here with certificate `serial` (it was revoked).
    pub fn close_serial(&self, serial: &str) -> usize {
        let links: Vec<Arc<Link>> = self
            .inner
            .lock()
            .unwrap()
            .rt
            .values()
            .flat_map(|r| r.links.clone())
            .filter(|l| {
                !l.dialed
                    && !l.serial.is_empty()
                    && (l.serial == serial
                        || l.serial.starts_with(serial)
                        || serial.starts_with(&l.serial))
            })
            .collect();
        for l in &links {
            l.close("revoked");
        }
        links.len()
    }

    /// Forget a peer's link state (the trust part is done by the caller).
    pub fn forget(&self, name: &str) {
        let link = self
            .inner
            .lock()
            .unwrap()
            .rt
            .remove(name)
            .map(|r| r.links)
            .unwrap_or_default();
        for l in link {
            l.close("revoked");
        }
        let _ = fs::remove_file(self.state_path(name));
        self.refresh_peers();
    }

    /// The link of one identity (+ transfers), for web_peer_list and root's views.
    pub fn describe(&self, name: &str) -> Value {
        let mut inner = self.inner.lock().unwrap();
        let rt = self.rt(&mut inner, name);
        let st = &rt.st;
        let link = rt.link();
        let sessions = rt.links.len();
        let state = if !st.banned_by.is_empty() {
            format!("banned by {}", st.banned_by)
        } else if st.banned_us {
            "banned this bia".into()
        } else if let Some(l) = &link {
            format!(
                "online since {} ({} {}{})",
                crate::bus::rfc3339_unix(st.last_up),
                if l.dialed { "dialed to" } else { "dialed from" },
                l.ip,
                if sessions > 1 {
                    format!("; {sessions} sessions open")
                } else {
                    String::new()
                }
            )
        } else if st.cannot == "old" {
            "runs an older bia (before 1.9)".into()
        } else if st.cannot == "notpeer" {
            "does not accept this bia's certificate".into()
        } else if rt.dialing {
            "connecting".into()
        } else if st.last_down > 0 {
            format!(
                "offline since {}{}",
                crate::bus::rfc3339_unix(st.last_down),
                if st.want {
                    " (reconnecting)"
                } else if st.idle_closed {
                    " (closed while idle; sending opens it again)"
                } else {
                    ""
                }
            )
        } else {
            format!("offline{}", if st.want { " (connecting)" } else { "" })
        };
        let mut transfers = vec![];
        for (fid, Pull { size, .. }) in &rt.pulls {
            let have = fs::metadata(self.part_path(name, fid))
                .map(|m| m.len())
                .unwrap_or(0);
            transfers.push(format!(
                "from {name}: {} {}% ({}/{})",
                &fid[..12.min(fid.len())],
                pct(have, *size),
                human_bytes(have),
                human_bytes(*size)
            ));
        }
        for l in &rt.links {
            for (fid, acked, end) in l.w.sending() {
                transfers.push(format!(
                    "to {name}: {} {}% ({}/{})",
                    &fid[..12.min(fid.len())],
                    pct(acked, end),
                    human_bytes(acked),
                    human_bytes(end)
                ));
            }
        }
        json!({
            "name": name,
            "online": link.is_some(),
            "sessions": sessions,
            "state": state,
            "want": st.want,
            "banned_by": st.banned_by,
            "banned_us": st.banned_us,
            "reached": st.reached,
            "idle_secs": self.my_idle(rt),
            "idle_link_secs": link.as_ref().map(|l| idle_of_link(self.my_idle(rt), *l.their_idle.lock().unwrap())),
            "idle_closed": st.idle_closed && link.is_none(),
            "waiting": st.outbox.len(),
            "last_error": rt.last_err,
            "instance": link.as_ref().map(|l| l.instance.lock().unwrap().clone()).unwrap_or_default(),
            "transfers": transfers,
        })
    }
}

/// Which end of the link this bia is.
enum Side {
    /// Someone opened `/ws` here and signed in.
    Server { root: bool, serial: String },
    /// This bia dialed another bia, which knows it as `me_there`, and signs in there.
    Client { me_there: String, signin: Signin },
}

/// What a dialing bia needs to sign in at a peer: the peer's CA (to check its `bind`),
/// our certificate and key there, and this connection's channel binding.
pub struct Signin {
    pub ca: String,
    pub cert: String,
    pub key: String,
    pub exporter: [u8; 32],
}

impl Signin {
    /// The `auth` answer to a server's `challenge`, after checking the server's `bind`.
    fn answer(&self, challenge: &Value) -> Result<Value, String> {
        bia_pki::signin::answer_challenge(
            &self.ca,
            &self.cert,
            &self.key,
            &self.exporter,
            challenge,
        )
        .map_err(|e| format!("{e:#}"))
    }
}

fn out_frame(o: &Out) -> Value {
    let mut f = o.action.clone();
    f["cid"] = json!(o.cid);
    f
}

// ---------------------------------------------------------------- helpers

fn set_sndbuf(tcp: &std::net::TcpStream) {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        // a small kernel buffer keeps messages from waiting behind megabytes of file
        let v: libc::c_int = 64 * 1024;
        unsafe {
            libc::setsockopt(
                tcp.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_SNDBUF,
                &v as *const _ as *const libc::c_void,
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            );
        }
    }
}

pub fn set_sndbuf_shared(tls: &SharedTls) {
    tls.with_tcp(set_sndbuf);
}

fn free_bytes(p: &Path) -> u64 {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(p.as_os_str().as_bytes()).unwrap_or_default();
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(c.as_ptr(), &mut s) } == 0 {
            return (s.f_bavail as u64).saturating_mul(s.f_frsize as u64);
        }
    }
    u64::MAX
}

fn mtime(m: &fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn pct(a: u64, b: u64) -> u64 {
    if b == 0 {
        100
    } else {
        a.saturating_mul(100) / b
    }
}

pub(crate) fn human_bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1_048_575 => format!("{} KB", n >> 10),
        1_048_576..=1_073_741_823 => format!("{:.1} MB", n as f64 / 1_048_576.0),
        _ => format!("{:.2} GB", n as f64 / 1_073_741_824.0),
    }
}

fn base64_std(b: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(b)
}

// ---------------------------------------------------------------- tool handlers

fn l() -> Result<&'static Arc<Links>, String> {
    links().ok_or_else(|| "web links are not running".to_string())
}

fn peer_arg(args: &Value) -> Result<String, String> {
    let p = bia_mcp::arg_str_opt(args, "peer")
        .unwrap_or_default()
        .trim()
        .trim_start_matches("peer:")
        .to_string();
    if p.is_empty() {
        return Err("peer is required (a name from web_peer_list)".into());
    }
    Ok(p)
}

pub fn tool_connect(_: &bia_mcp::Ctx, args: Value) -> Result<String, String> {
    l()?.connect(&peer_arg(&args)?)
}

pub fn tool_disconnect(_: &bia_mcp::Ctx, args: Value) -> Result<String, String> {
    l()?.disconnect(
        &peer_arg(&args)?,
        bia_mcp::arg_str_opt(&args, "reason").unwrap_or_default(),
    )
}

pub fn tool_idle(_: &bia_mcp::Ctx, args: Value) -> Result<String, String> {
    let peer = bia_mcp::arg_str_opt(&args, "peer")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let secs = match &args["seconds"] {
        Value::Null => None,
        v => match v.as_i64() {
            Some(-1) if peer.is_some() => None,
            Some(n) if n >= 0 => Some(n as u64),
            _ => {
                return Err(
                    "seconds: 0 (keep up), 10 or more, or -1 with peer (back to the default)"
                        .into(),
                )
            }
        },
    };
    if peer.is_some() && args["seconds"].is_null() {
        return Err("seconds is required (-1 for the default)".into());
    }
    l()?.set_idle(peer.as_deref(), secs)
}

pub fn tool_ban(_: &bia_mcp::Ctx, args: Value) -> Result<String, String> {
    l()?.ban(&peer_arg(&args)?, "model")
}

pub fn tool_unban(_: &bia_mcp::Ctx, args: Value) -> Result<String, String> {
    l()?.unban(&peer_arg(&args)?, "model")
}

pub fn tool_cancel(_: &bia_mcp::Ctx, args: Value) -> Result<String, String> {
    let id = bia_mcp::arg_str_opt(&args, "message_id")
        .unwrap_or_default()
        .trim()
        .to_string();
    l()?.cancel(&peer_arg(&args)?, &id)
}

/// The agent's own data for another bia (`peer_data`, never offered to the model).
pub fn tool_data(_: &bia_mcp::Ctx, args: Value) -> Result<String, String> {
    let name = peer_arg(&args)?;
    if !args["data"].is_object() {
        return Err("data is required".into());
    }
    if args["data"].to_string().len() as u64 > crate::linkproto::MAX_FRAME / 2 {
        return Err("data is too big for one frame".into());
    }
    Ok(if l()?.send_data(&name, args["data"].clone())? {
        "sent"
    } else {
        "waiting for the link"
    }
    .into())
}

/// Root's controls (console /peer, web Settings): bans by root outrank the model's.
pub fn tool_root(_: &bia_mcp::Ctx, args: Value) -> Result<String, String> {
    let action = bia_mcp::arg_str_opt(&args, "action")
        .unwrap_or_default()
        .trim()
        .to_string();
    let links = l()?;
    if action == "list" {
        return crate::pki::peer_list_text();
    }
    let name = peer_arg(&args)?;
    match action.as_str() {
        "connect" => links.connect(&name),
        "disconnect" => links.disconnect(
            &name,
            bia_mcp::arg_str_opt(&args, "reason")
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .unwrap_or("root closed the link here"),
        ),
        "ban" => links.ban(&name, "root"),
        "unban" => links.unban(&name, "root"),
        other => Err(format!(
            "unknown action {other}: list, connect, disconnect, ban, unban"
        )),
    }
}

/// A message is sent to a peer whose link is down (edits, reactions and read marks only wait): bring the link up now, as
/// `web_peer_connect` does. A link either end closed on purpose is asked for again (the
/// other bia may close it again, with a reason); after a network loss the backoff wait is
/// cut short, at most once every SEND_REDIAL. Not while a ban stands on either side, nor
/// for a bia that cannot link (older, refused our certificate): those retry hourly.
/// Returns whether a dial is (now) on its way.
fn bring_up(rt: &mut Rt, now: Instant) -> bool {
    if !rt.st.banned_by.is_empty() || rt.st.banned_us || !rt.st.cannot.is_empty() {
        return false;
    }
    if rt.dialing {
        return true;
    }
    if !rt.st.want || rt.st.closed {
        rt.st.want = true;
        rt.st.asked = true;
        rt.st.closed = false;
        rt.st.closed_why.clear();
        rt.attempts = 0;
        rt.next_dial = Some(now);
        return true;
    }
    let recent = rt
        .err_at
        .is_some_and(|t| now.saturating_duration_since(t) < SEND_REDIAL);
    if !recent && rt.next_dial.is_none_or(|t| t > now) {
        rt.next_dial = Some(now);
    }
    true
}

/// `data` frames kept for a bia whose link is down.
const DATA_KEPT: usize = 20;

/// Sends to a peer that is down dial it again at most this often (the regular backoff goes on).
const SEND_REDIAL: Duration = Duration::from_secs(5);

/// For a send to `identity` while it is not connected: whether this bia is bringing the
/// link up (a peer it can dial), so the tool can say so.
pub fn bringing_up(identity: &str) -> bool {
    links().is_some_and(|l| {
        let inner = l.inner.lock().unwrap();
        inner.peers.get(identity).is_some_and(|u| !u.is_empty())
            && inner.rt.get(identity).is_some_and(|r| {
                r.links.is_empty()
                    && r.st.want
                    && r.st.banned_by.is_empty()
                    && !r.st.banned_us
                    && r.st.cannot.is_empty()
            })
    })
}

fn idle_path(files: &Path) -> PathBuf {
    files.join("state").join("peer-idle.json")
}

fn clamp_idle(s: u64) -> u64 {
    if s == 0 {
        0
    } else {
        s.clamp(IDLE_MIN, IDLE_MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_timeout_both_ends_share() {
        // an older bia announces none: never closed for idleness
        assert_eq!(idle_of_link(60, None), 0);
        // 0 at either end keeps it up
        assert_eq!(idle_of_link(0, Some(60)), 0);
        assert_eq!(idle_of_link(60, Some(0)), 0);
        // otherwise the longer one
        assert_eq!(idle_of_link(60, Some(300)), 300);
        assert_eq!(idle_of_link(120, Some(60)), 120);
        assert_eq!(
            (
                clamp_idle(0),
                clamp_idle(3),
                clamp_idle(90),
                clamp_idle(u64::MAX)
            ),
            (0, IDLE_MIN, 90, IDLE_MAX)
        );
        assert!(idle_why(60).contains("60 s"));
    }

    #[test]
    fn an_idle_closed_link_comes_back_on_send() {
        let now = Instant::now();
        let mut rt = Rt::default();
        rt.st.idle_closed = true; // want=false after the idle close
        assert!(bring_up(&mut rt, now));
        assert!(rt.st.want && rt.st.asked && rt.next_dial == Some(now));
    }

    #[test]
    fn disconnect_reason_words() {
        assert_eq!(
            clean_why("  moving\nto a\tnew  host\u{7} "),
            "moving to a new host"
        );
        assert_eq!(clean_why(" \n "), "");
        let long = clean_why(&"é".repeat(WHY_MAX + 50));
        assert_eq!(long.chars().count(), WHY_MAX);
        assert!(long.ends_with('…'));
        assert_eq!(says(&Some("back at 5".into())), " It says: “back at 5”.");
        assert_eq!(says(&None), "");
        // every bye carries words: the model's for a disconnect, else the code's own
        let b = bye_frame("disconnect", "back at 5");
        assert_eq!(
            (b["reason"].as_str(), b["why"].as_str()),
            (Some("disconnect"), Some("back at 5"))
        );
        for code in [
            "banned",
            "revoked",
            "busy",
            "proto",
            "duplicate",
            "duplicate_key",
            "update",
            "restart",
            "anything",
        ] {
            let b = bye_frame(code, "");
            assert_eq!(b["reason"], code);
            assert!(
                b["why"]
                    .as_str()
                    .is_some_and(|w| !w.is_empty() && w != code),
                "{code}"
            );
        }
    }

    #[test]
    fn names_and_paths() {
        let d = std::env::temp_dir().join(format!("bia-link-u-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.txt"), "x").unwrap();
        assert_eq!(bia_mcp::inbox::claim(&d, "a.txt").unwrap(), d.join("a-2.txt"));
        assert_eq!(human_bytes(1536), "1 KB");
        assert_eq!(pct(1, 4), 25);
        let o = Out {
            cid: "o1".into(),
            rev: 3,
            action: json!({"t": "edit", "id": "b1", "text": "x"}),
        };
        assert_eq!(
            out_frame(&o),
            json!({"t": "edit", "id": "b1", "text": "x", "cid": "o1"})
        );
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn sending_brings_a_link_up() {
        let now = Instant::now();
        // closed on purpose (either end): asked for again, at once
        let mut rt = Rt::default();
        rt.st.closed = true;
        rt.st.closed_why = "away".into();
        rt.attempts = 6;
        assert!(bring_up(&mut rt, now));
        assert!(rt.st.want && rt.st.asked && !rt.st.closed && rt.st.closed_why.is_empty());
        assert_eq!((rt.attempts, rt.next_dial), (0, Some(now)));
        let mut rt = Rt::default(); // the other bia closed it: want=false, closed=false here
        assert!(bring_up(&mut rt, now));
        assert!(rt.st.want && rt.st.asked && rt.next_dial == Some(now));

        // a network loss waiting out its backoff: dial now, keep the backoff count
        let mut rt = Rt::default();
        rt.st.want = true;
        rt.attempts = 5;
        rt.next_dial = Some(now + Duration::from_secs(300));
        rt.err_at = Some(now - Duration::from_secs(60));
        assert!(bring_up(&mut rt, now));
        assert_eq!(
            (rt.attempts, rt.next_dial, rt.st.asked),
            (5, Some(now), false)
        );
        // ... but not again right after a failed dial
        rt.next_dial = Some(now + Duration::from_secs(300));
        rt.err_at = Some(now - Duration::from_secs(1));
        assert!(bring_up(&mut rt, now));
        assert_eq!(rt.next_dial, Some(now + Duration::from_secs(300)));

        // bans and bias that cannot link stay as they are
        for f in [
            |r: &mut Rt| r.st.banned_by = "root".into(),
            |r: &mut Rt| r.st.banned_us = true,
            |r: &mut Rt| r.st.cannot = "old".into(),
        ] {
            let mut rt = Rt::default();
            rt.st.closed = true;
            f(&mut rt);
            assert!(!bring_up(&mut rt, now));
            assert!(!rt.st.want && rt.st.closed && rt.next_dial.is_none());
        }
    }
}

/// Check a client's `auth` frame. A certificate with role `agent` (another bia,
/// bia-bridge) must bind its signature to this TLS connection; a browser cannot read the
/// exporter and signs without it.
pub fn verify_auth(
    pki: &bia_pki::Pki,
    auth: &Value,
    nonce: &str,
    exporter: &[u8],
    ip: &str,
) -> Result<bia_pki::ClientId, &'static str> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let chain: Vec<Vec<u8>> = auth["chain"]
        .as_array()
        .ok_or("invalid")?
        .iter()
        .map(|c| c.as_str().and_then(|s| b64.decode(s).ok()))
        .collect::<Option<Vec<_>>>()
        .filter(|c| !c.is_empty())
        .ok_or("invalid")?;
    let ts = auth["ts"].as_i64().ok_or("invalid")?;
    let sig = auth["sig"]
        .as_str()
        .and_then(|s| b64.decode(s).ok())
        .ok_or("invalid")?;
    let now = now_secs() as i64;
    let peer = bia_pki::parse_ip(ip).ok();
    match pki.verify_auth(&chain, nonce, ts, exporter, &sig, now, peer) {
        Ok(id) => Ok(id),
        Err(p) if p.kind == "signature" => {
            let id = pki
                .verify_auth(&chain, nonce, ts, &[], &sig, now, peer)
                .map_err(|p| p.kind)?;
            // only a browser cannot read the exporter: bias, bridges and brains bind
            if id.role != "user" {
                return Err("unbound");
            }
            Ok(id)
        }
        Err(p) => Err(p.kind),
    }
}
