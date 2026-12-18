//! `bia-agent --memguard` (bia-memguard.service): keeps a machine short of memory answering.
//!
//! Linux kills nothing while it can still reclaim a page, so a 4 GB machine with full swap pages
//! its own programs in and out for hours: nothing fails, nothing answers. This process watches
//! /proc and, before that point, ends what uses most: a Chrome page first, then a large program
//! that is not part of bia. It also writes a memory log, so a freeze can be explained afterwards.
//!
//! It must work while the machine thrashes: its touched pages are locked, the OOM killer never
//! takes it, and the log is written by another thread (a write can wait for the disk).
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const STATE: &str = "/home/bia/files/state";
const LOG: &str = "/home/bia/files/state/memguard/memory.log";
/// Kills, one JSON a line; the agent reads it (memwatch.rs) and tells the model.
const EVENTS: &str = "/run/bia/memguard.jsonl";
const LOG_MAX: u64 = 2 << 20;
/// A page smaller than this is not worth ending.
const MIN_PAGE_KB: u64 = 40 << 10;

/// A program or Chrome with this much of the RAM is worth a warning when memory runs low.
const WARN_PCT: u64 = 25;
/// At most one warning in this time, and none before memory recovered from the last one.
const WARN_EVERY: Duration = Duration::from_secs(600);
/// The same process (or Chrome, whatever its pages) is not told again for this long.
const WARN_SAME: Duration = Duration::from_secs(6 * 3600);

/// The warnings already sent, so the model is not told the same thing again and again.
#[derive(Default)]
struct Warned(HashMap<String, Instant>);

impl Warned {
    /// Whether to warn about this process now; remembers it if so.
    fn due(&mut self, who: &str, now: Instant) -> bool {
        self.0.retain(|_, t| now.duration_since(*t) < WARN_SAME);
        if self.0.contains_key(who) || self.recent(now) {
            return false;
        }
        self.0.insert(who.into(), now);
        true
    }

    fn recent(&self, now: Instant) -> bool {
        self.0.values().any(|t| now.duration_since(*t) < WARN_EVERY)
    }
}

/// Parts of bia and of the system: never ended here, and the kernel takes them last.
const PROTECTED: &[&str] = &[
    "bia-",
    "systemd",
    "Xorg",
    "kitty",
    "kitten",
    "openbox",
    "dbus-",
    "sshd",
    "llama-server",
    "runuser",
    "x11vnc",
    "udevd",
    "(sd-",
    "fcitx5",
    "login",
    "agetty",
    "NetworkManager",
    "wpa_supplicant",
    "dhc",
    "node",
    "chrome-devtools",
];
/// What of those gets a lower OOM score than everything else.
const FIRST_CLASS: &[&str] = &["bia-agent", "bia-session", "bia-mcp-", "Xorg"];
const FIRST_CLASS_ADJ: &str = "-500";

#[derive(Clone, Copy, Default, Debug)]
struct Mem {
    total: u64,
    available: u64,
    swap_total: u64,
    swap_free: u64,
    /// PSI memory, avg10 in percent of the time.
    some: f64,
    full: f64,
}

impl Mem {
    fn read() -> Option<Mem> {
        let mut m = parse_meminfo(&fs::read_to_string("/proc/meminfo").ok()?)?;
        if let Ok(p) = fs::read_to_string("/proc/pressure/memory") {
            (m.some, m.full) = parse_psi(&p);
        }
        Some(m)
    }

    fn avail_pct(&self) -> f64 {
        self.available as f64 * 100.0 / self.total.max(1) as f64
    }

    fn swap_free_pct(&self) -> f64 {
        if self.swap_total == 0 {
            return 0.0;
        }
        self.swap_free as f64 * 100.0 / self.swap_total as f64
    }

    /// Memory is about to run out, or everything already waits for it. A machine whose local model
    /// is pinned in RAM has little available but no pressure, and is left alone.
    fn danger(&self) -> bool {
        let empty = self.avail_pct() < 10.0 && self.swap_free_pct() < 10.0 && self.some > 3.0;
        let thrash = self.avail_pct() < 20.0 && self.full > 20.0;
        empty || thrash
    }

    /// Not yet danger, but close: time to tell the model, which can still stop what grows.
    fn low(&self) -> bool {
        self.avail_pct() < 20.0
    }

    /// Worth a line a minute.
    fn tight(&self) -> bool {
        self.avail_pct() < 25.0
            || self.some > 1.0
            || (self.swap_total > 0 && self.swap_free_pct() < 50.0)
    }
}

fn parse_meminfo(s: &str) -> Option<Mem> {
    let get = |k: &str| -> Option<u64> {
        s.lines().find_map(|l| {
            l.strip_prefix(k)?
                .strip_prefix(':')?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
    };
    Some(Mem {
        total: get("MemTotal")?,
        available: get("MemAvailable")?,
        swap_total: get("SwapTotal").unwrap_or(0),
        swap_free: get("SwapFree").unwrap_or(0),
        ..Mem::default()
    })
}

fn parse_psi(s: &str) -> (f64, f64) {
    let avg = |kind: &str| {
        s.lines()
            .find(|l| l.starts_with(kind))
            .and_then(|l| l.split_whitespace().find_map(|w| w.strip_prefix("avg10=")))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0)
    };
    (avg("some"), avg("full"))
}

#[derive(Clone, Debug)]
struct Proc {
    pid: i32,
    name: String,
    /// Private memory in RAM and in swap: what ending it gives back.
    kb: u64,
    page: bool,
}

fn status(pid: i32) -> Option<(String, u64)> {
    let s = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let name = s.lines().next()?.strip_prefix("Name:")?.trim().to_string();
    let kb = |k: &str| {
        s.lines()
            .find_map(|l| {
                l.strip_prefix(k)?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
            .unwrap_or(0)
    };
    Some((name, kb("RssAnon:") + kb("VmSwap:")))
}

fn cmdline(pid: i32) -> String {
    String::from_utf8_lossy(&fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default())
        .replace('\0', " ")
}

/// A Chrome page. The add-on's own renderer (passkeys, calls) is not one.
fn is_page(name: &str, cmd: &str) -> bool {
    name.starts_with("chrom")
        && cmd.contains("--type=renderer")
        && !cmd.contains("--extension-process")
}

/// Every process with memory of its own. cmdline is read only for Chrome: reading it can wait for
/// that process's memory to be paged in.
fn processes() -> Vec<Proc> {
    let me = std::process::id() as i32;
    let Ok(rd) = fs::read_dir("/proc") else {
        return vec![];
    };
    rd.flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .filter(|p| *p > 1 && *p != me)
        .filter_map(|pid| {
            let (name, kb) = status(pid)?;
            if kb == 0 {
                return None; // kernel threads, zombies
            }
            let page = name.starts_with("chrom") && is_page(&name, &cmdline(pid));
            Some(Proc {
                pid,
                name,
                kb,
                page,
            })
        })
        .collect()
}

fn protected(name: &str) -> bool {
    PROTECTED.iter().any(|p| name.starts_with(p))
}

/// The largest Chrome page, else the largest program outside bia if it holds a good part of the RAM.
fn victim(procs: &[Proc], total_kb: u64) -> Option<&Proc> {
    let page = procs
        .iter()
        .filter(|p| p.page && p.kb >= MIN_PAGE_KB)
        .max_by_key(|p| p.kb);
    page.or_else(|| {
        procs
            .iter()
            .filter(|p| !protected(&p.name) && p.kb > total_kb * 15 / 100)
            .max_by_key(|p| p.kb)
    })
}

/// bia's own processes score low; what they start inherits that and gets the normal score back.
fn scores() {
    let Ok(rd) = fs::read_dir("/proc") else {
        return;
    };
    for pid in rd
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
    {
        let Ok(name) = fs::read_to_string(format!("/proc/{pid}/comm")) else {
            continue;
        };
        let first = FIRST_CLASS.iter().any(|p| name.trim().starts_with(p));
        let path = format!("/proc/{pid}/oom_score_adj");
        let Ok(now) = fs::read_to_string(&path) else {
            continue;
        };
        match (first, now.trim()) {
            (true, "0") => drop(fs::write(&path, FIRST_CLASS_ADJ)),
            (false, n) if n == FIRST_CLASS_ADJ => drop(fs::write(&path, "0")),
            _ => {}
        }
    }
}

/// Chrome at its own limit and paging in and out there: the kernel can keep that up for minutes
/// before it ends a page, and the disk is busy for everyone meanwhile.
fn scope_thrashes() -> bool {
    let Ok(rd) = fs::read_dir("/sys/fs/cgroup/system.slice") else {
        return false;
    };
    rd.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("bia-chrome-"))
        .any(|e| {
            let read = |f: &str| fs::read_to_string(e.path().join(f)).unwrap_or_default();
            let num = |f: &str| read(f).trim().parse::<u64>().ok();
            let (Some(now), Some(max)) = (num("memory.current"), num("memory.max")) else {
                return false;
            };
            thrashes(now, max, parse_psi(&read("memory.pressure")).1)
        })
}

fn thrashes(now: u64, max: u64, full: f64) -> bool {
    now > max / 100 * 90 && full > 20.0
}

/// Chrome processes the kernel ended, nearly always because Chrome reached its own limit (proc.rs
/// of mcp/chrome).
fn scope_kills() -> u64 {
    let Ok(rd) = fs::read_dir("/sys/fs/cgroup/system.slice") else {
        return 0;
    };
    rd.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("bia-chrome-"))
        .filter_map(|e| fs::read_to_string(e.path().join("memory.events")).ok())
        .filter_map(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("oom_kill ")?.trim().parse::<u64>().ok())
        })
        .sum()
}

fn top(procs: &[Proc]) -> String {
    let mut by: HashMap<&str, (u64, u32)> = HashMap::new();
    for p in procs {
        let e = by.entry(p.name.as_str()).or_default();
        e.0 += p.kb;
        e.1 += 1;
    }
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
    v.iter()
        .take(8)
        .map(|(n, (kb, c))| format!("{n}x{c}={}M", kb >> 10))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The sessions a process comes from, its own first (see `lineage`).
type From<'a> = &'a dyn Fn(i32) -> Vec<i32>;

/// Parent and session of a process. stat, unlike cmdline, never waits for its memory.
fn parent_session(pid: i32) -> Option<(i32, i32)> {
    parse_stat(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

fn parse_stat(stat: &str) -> Option<(i32, i32)> {
    // after "(comm)": state ppid pgrp session
    let mut f = stat.rsplit_once(')')?.1.split_whitespace().skip(1);
    let ppid = f.next()?.parse().ok()?;
    Some((ppid, f.nth(1)?.parse().ok()?))
}

/// The sessions of a process and its parents. A bash job is a session of its own whose number is
/// the job's pid, so this finds the job also when a program in it started another session.
fn lineage(mut pid: i32) -> Vec<i32> {
    let mut out: Vec<i32> = vec![];
    for _ in 0..32 {
        let Some((ppid, sid)) = parent_session(pid).filter(|_| pid > 1) else {
            break;
        };
        if !out.contains(&sid) {
            out.push(sid);
        }
        pid = ppid;
    }
    out
}

/// Kept for what the kernel ends: by the time its log is read the process is gone.
fn all_sessions() -> HashMap<i32, i32> {
    fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .filter_map(|pid| Some((pid, parent_session(pid)?.1)))
        .collect()
}

/// Puts the job in place of the sessions. Done by the writer, as it reads a file.
fn name_jobs(v: &mut serde_json::Value, jobs: &[crate::jobs::Job]) {
    let Some(o) = v.as_object_mut() else { return };
    if let Some(sids) = o.remove("sids") {
        let job = sids
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| u32::try_from(s.as_u64()?).ok())
            .find_map(|s| jobs.iter().filter(|j| j.pid == s).max_by_key(|j| j.issued));
        if let Some(j) = job {
            o.insert(
                "job".into(),
                json!({"id": j.id, "running": j.state == "running" || j.state == "killing"}),
            );
        }
    }
    for p in o
        .get_mut("top")
        .and_then(|t| t.as_array_mut())
        .into_iter()
        .flatten()
    {
        name_jobs(p, jobs);
    }
}

/// Who holds the memory, for the model: the three largest programs, each with its largest process.
/// Without it the model sees only what was ended, often a Chrome page that was not the cause.
fn users(procs: &[Proc], total_kb: u64, from: From) -> serde_json::Value {
    let mut by: HashMap<&str, (u64, u32, &Proc)> = HashMap::new();
    for p in procs {
        let e = by.entry(p.name.as_str()).or_insert((0, 0, p));
        e.0 += p.kb;
        e.1 += 1;
        if p.kb > e.2.kb {
            e.2 = p;
        }
    }
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0));
    v.iter()
        .take(3)
        .map(|(name, (kb, n, big))| {
            let kind = if name.starts_with("chrom") {
                "chrome"
            } else if protected(name) {
                "bia"
            } else {
                "other"
            };
            json!({"name": name, "n": n, "mb": kb >> 10, "pid": big.pid, "kind": kind,
                   "pct": kb * 100 / total_kb.max(1), "sids": from(big.pid)})
        })
        .collect()
}

/// The warning before anything is ended, and whom it is about; None when only bia itself is large
/// (a local model pinned in RAM leaves little available for good, and nothing can be done).
fn low_event(m: &Mem, procs: &[Proc], from: From) -> Option<(String, serde_json::Value)> {
    let top = users(procs, m.total, from);
    let big = top
        .as_array()?
        .iter()
        .find(|p| p["kind"] != "bia" && p["pct"].as_u64() >= Some(WARN_PCT))?;
    let who = if big["kind"] == "chrome" {
        "chrome".to_string()
    } else {
        format!("{} {}", big["name"], big["pid"])
    };
    let event =
        json!({"what": "low", "left_mb": m.available >> 10, "total_mb": m.total >> 10, "top": top});
    Some((who, event))
}

/// The kernel's log, from now on: its OOM killer can be faster than this guard, and only the log
/// says what it ended.
fn kmsg() -> Option<fs::File> {
    let mut f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open("/dev/kmsg")
        .ok()?;
    f.seek(SeekFrom::End(0)).ok()?;
    Some(f)
}

/// What the kernel ended since the last call because the whole machine ran out of memory.
fn kernel_kills(log: &mut fs::File) -> Vec<Proc> {
    let mut out = vec![];
    let mut buf = [0u8; 8192]; // one record a read
    loop {
        match log.read(&mut buf) {
            Ok(0) => return out,
            Ok(n) => out.extend(parse_kill(&String::from_utf8_lossy(&buf[..n]))),
            // EPIPE: records were overwritten before they were read; the next read goes on
            Err(e) if matches!(e.kind(), ErrorKind::Interrupted | ErrorKind::BrokenPipe) => {}
            Err(_) => return out,
        }
    }
}

/// "3,812,5500,-;Out of memory: Killed process 71 (grep) total-vm:1kB, anon-rss:1kB, ...". A kill
/// in a cgroup's own limit starts with "Memory cgroup out of memory" and is not one of these.
fn parse_kill(record: &str) -> Option<Proc> {
    let s = record
        .split_once(';')?
        .1
        .strip_prefix("Out of memory: Killed process ")?;
    let (pid, s) = s.split_once(" (")?;
    let (name, s) = s.split_once(") total-vm:")?;
    let rss = s.split_once("anon-rss:")?.1.split_once("kB")?.0;
    Some(Proc {
        pid: pid.parse().ok()?,
        name: name.into(),
        kb: rss.parse().ok()?,
        page: name.starts_with("chrom"),
    })
}

fn line(m: &Mem, what: &str) -> String {
    let psi = |f: &str| {
        fs::read_to_string(f)
            .map(|s| parse_psi(&s))
            .map(|(s, f)| format!("{s:.0}/{f:.0}"))
            .unwrap_or_default()
    };
    format!(
        "avail={}M/{}M swap={}M/{}M mem={:.0}/{:.0} io={} load={} | {what}",
        m.available >> 10,
        m.total >> 10,
        (m.swap_total - m.swap_free.min(m.swap_total)) >> 10,
        m.swap_total >> 10,
        m.some,
        m.full,
        psi("/proc/pressure/io"),
        fs::read_to_string("/proc/loadavg")
            .unwrap_or_default()
            .split(' ')
            .next()
            .unwrap_or(""),
    )
}

/// One process ended because the machine ran out of memory. `procs` is from before its end.
fn ended_event(v: &Proc, procs: &[Proc], total_kb: u64, from: From) -> serde_json::Value {
    json!({"what": if v.page { "page" } else { "program" }, "why": "machine", "name": v.name,
           "pid": v.pid, "mb": v.kb >> 10, "sids": from(v.pid), "top": users(procs, total_kb, from)})
}

enum Out {
    Line(String),
    Event(serde_json::Value),
}

fn writer(rx: mpsc::Receiver<Out>) {
    for o in rx {
        match o {
            Out::Line(l) => {
                let p = Path::new(LOG);
                if let Some(d) = p.parent() {
                    let _ = fs::create_dir_all(d);
                }
                if fs::metadata(p).map(|m| m.len() > LOG_MAX).unwrap_or(false) {
                    let _ = fs::rename(p, format!("{LOG}.1"));
                }
                if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(p) {
                    let _ = writeln!(f, "{l}");
                    let _ = f.sync_data(); // the machine may be reset next
                }
            }
            Out::Event(mut v) => {
                name_jobs(&mut v, &crate::jobs::since_boot(Path::new(STATE)));
                let _ = fs::create_dir_all("/run/bia");
                if let Ok(mut f) = fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(EVENTS)
                {
                    let _ = writeln!(f, "{v}");
                }
            }
        }
    }
}

pub fn run() {
    unsafe {
        // only pages already touched: locking the whole binary would cost what we try to save
        libc::mlockall(libc::MCL_CURRENT | libc::MCL_FUTURE | libc::MCL_ONFAULT);
    }
    let _ = fs::write("/proc/self/oom_score_adj", "-1000");
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || writer(rx));
    let stamp = || crate::clock::rfc3339_now();
    let log = |m: &Mem, what: &str| {
        let _ = tx.send(Out::Line(format!("{} {}", stamp(), line(m, what))));
    };
    if let Some(m) = Mem::read() {
        log(&m, "memguard started");
        processes(); // touch the code and the heap it needs later
    }
    let mut last_line = Instant::now();
    let mut last_scores = Instant::now() - Duration::from_secs(60);
    let mut kills = scope_kills();
    let mut klog = kmsg();
    let mut sessions = all_sessions();
    let mut warned = Warned::default();
    let mut recovered = true;
    let mut looked = Instant::now() - Duration::from_secs(60);
    let mut bad = 0;
    loop {
        let Some(m) = Mem::read() else { return };
        if last_scores.elapsed() >= Duration::from_secs(5) {
            scores();
            last_scores = Instant::now();
            let ended = klog.as_mut().map(kernel_kills).unwrap_or_default();
            if !ended.is_empty() {
                let mut procs = processes();
                procs.extend(ended.iter().cloned()); // they held it until a moment ago
                let was = |pid: i32| match lineage(pid) {
                    v if v.is_empty() => sessions.get(&pid).copied().into_iter().collect(),
                    v => v,
                };
                for v in &ended {
                    log(
                        &m,
                        &format!(
                            "the kernel ended {} pid {} ({}M): {}",
                            v.name,
                            v.pid,
                            v.kb >> 10,
                            top(&procs)
                        ),
                    );
                    let _ = tx.send(Out::Event(ended_event(v, &procs, m.total, &was)));
                }
            }
            sessions = all_sessions();
            // Chrome's counter has the kernel's kills above too
            let told = ended.iter().filter(|v| v.page).count() as u64;
            let now = scope_kills();
            let k = now.saturating_sub(told);
            if k > kills {
                log(
                    &m,
                    &format!(
                        "{} Chrome process(es) ended by Chrome's own memory limit",
                        k - kills
                    ),
                );
                let _ = tx.send(Out::Event(
                    json!({"what": "page", "why": "limit", "n": k - kills}),
                ));
            }
            kills = now; // a new Chrome counts from zero
        }
        let every = if m.tight() { 60 } else { 600 };
        if last_line.elapsed() >= Duration::from_secs(every) {
            log(&m, &top(&processes()));
            last_line = Instant::now();
        }
        recovered |= m.avail_pct() > 30.0;
        if m.low()
            && !m.danger()
            && recovered
            && !warned.recent(Instant::now())
            && looked.elapsed() >= Duration::from_secs(5)
        {
            looked = Instant::now();
            let procs = processes();
            if let Some((_, e)) =
                low_event(&m, &procs, &lineage).filter(|(who, _)| warned.due(who, Instant::now()))
            {
                log(&m, &format!("low, the model is told: {}", top(&procs)));
                let _ = tx.send(Out::Event(e));
                recovered = false;
            }
        }
        let chrome = !m.danger() && scope_thrashes();
        bad = if m.danger() || chrome { bad + 1 } else { 0 };
        // three seconds of it, or at once when next to nothing is left
        let dire = m.avail_pct() < 5.0;
        if bad >= if dire { 1 } else { 3 } {
            let procs = processes();
            // in its own limit only a page helps; a program elsewhere has nothing to do with it
            match victim(&procs, m.total).filter(|v| v.page || !chrome) {
                Some(v) => {
                    // before the kill: afterwards nothing says where it came from
                    let event = ended_event(v, &procs, m.total, &lineage);
                    unsafe { libc::kill(v.pid, libc::SIGKILL) };
                    log(
                        &m,
                        &format!(
                            "ended {} pid {} ({}M): {}",
                            v.name,
                            v.pid,
                            v.kb >> 10,
                            top(&procs)
                        ),
                    );
                    let _ = tx.send(Out::Event(event));
                    // PSI is an average over 10 s: let it see the freed memory before the next one
                    std::thread::sleep(Duration::from_secs(if dire { 1 } else { 4 }));
                }
                None => {
                    log(&m, &format!("danger, nothing to end: {}", top(&procs)));
                    std::thread::sleep(Duration::from_secs(20));
                }
            }
            bad = 0;
        }
        let calm = m.avail_pct() > 50.0 && m.some == 0.0;
        std::thread::sleep(Duration::from_secs(if calm { 3 } else { 1 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem(avail: u64, swap_free: u64, some: f64, full: f64) -> Mem {
        Mem {
            total: 3902,
            available: avail,
            swap_total: 1950,
            swap_free,
            some,
            full,
        }
    }

    #[test]
    fn danger_is_exhaustion_or_thrashing() {
        assert!(mem(311, 0, 30.0, 10.0).danger()); // Lucía, 2 Dec: 311 MB left, swap full
        assert!(mem(700, 900, 60.0, 40.0).danger()); // thrashing with swap left
        assert!(!mem(2282, 1950, 0.0, 0.0).danger());
        assert!(!mem(200, 0, 0.0, 0.0).danger()); // a pinned model: little left, nobody waits
        assert!(!mem(2000, 1950, 60.0, 40.0).danger()); // Chrome waits in its own limit
        assert!(mem(800, 1950, 0.0, 0.0).tight());
    }

    #[test]
    fn chrome_thrashes_only_at_its_limit() {
        assert!(thrashes(2400, 2464, 40.0));
        assert!(!thrashes(2400, 2464, 5.0));
        assert!(!thrashes(1000, 2464, 40.0));
    }

    #[test]
    fn proc_files_are_read() {
        let m = parse_meminfo("MemTotal:        3996176 kB\nMemFree: 1 kB\nMemAvailable:    2337152 kB\nSwapTotal: 1997820 kB\nSwapFree: 10 kB\n").unwrap();
        assert_eq!((m.total, m.available, m.swap_free), (3996176, 2337152, 10));
        assert_eq!(parse_psi("some avg10=12.50 avg60=0.00 avg300=0.00 total=325\nfull avg10=3.00 avg60=0 total=1\n"), (12.5, 3.0));
    }

    fn p(pid: i32, name: &str, mb: u64, page: bool) -> Proc {
        Proc {
            pid,
            name: name.into(),
            kb: mb << 10,
            page,
        }
    }

    #[test]
    fn pages_go_first_then_big_programs() {
        let mut v = vec![
            p(1, "chrome", 300, false),
            p(2, "chrome", 200, true),
            p(3, "chrome", 90, true),
            p(4, "python3", 1500, false),
            p(5, "bia-agent", 2000, false),
        ];
        assert_eq!(victim(&v, 3902 << 10).unwrap().pid, 2);
        v.retain(|x| !x.page);
        assert_eq!(victim(&v, 3902 << 10).unwrap().pid, 4);
        v.retain(|x| x.pid != 4);
        assert!(victim(&v, 3902 << 10).is_none());
    }

    #[test]
    fn the_event_names_who_held_the_memory() {
        let v = vec![
            p(1, "chrome", 300, true),
            p(2, "chrome", 400, false),
            p(3, "grep", 6000, false),
            p(4, "bia-agent", 200, false),
            p(5, "bash", 5, false),
        ];
        let e = ended_event(&v[0], &v, 8000 << 10, &|_| vec![]);
        assert_eq!((&e["what"], &e["mb"]), (&json!("page"), &json!(300)));
        assert_eq!(
            e["top"],
            json!([
                {"name": "grep", "n": 1, "mb": 6000, "pid": 3, "kind": "other", "pct": 75, "sids": []},
                {"name": "chrome", "n": 2, "mb": 700, "pid": 2, "kind": "chrome", "pct": 8, "sids": []},
                {"name": "bia-agent", "n": 1, "mb": 200, "pid": 4, "kind": "bia", "pct": 2, "sids": []},
            ])
        );
    }

    #[test]
    fn low_memory_is_told_before_danger() {
        let m = mem(700, 1950, 0.0, 0.0);
        assert!(m.low() && !m.danger());
        assert!(!mem(900, 1950, 0.0, 0.0).low());
        let m = Mem {
            total: 3902 << 10,
            available: 700 << 10,
            ..m
        };
        let (who, e) = low_event(&m, &[p(4, "python3", 1500, false)], &|_| vec![]).unwrap();
        assert!(who.contains("python3") && who.ends_with(" 4"), "{who}");
        let (who, _) = low_event(&m, &[p(7, "chrome", 1500, true)], &|_| vec![]).unwrap();
        assert_eq!(who, "chrome");
        assert_eq!((&e["what"], &e["left_mb"]), (&json!("low"), &json!(700)));
        assert!(low_event(&m, &[p(5, "llama-server", 3000, false)], &|_| vec![]).is_none());
    }

    #[test]
    fn a_process_is_traced_to_its_job() {
        assert_eq!(parse_stat("71 (a) b) S 70 71 69 34816 71"), Some((70, 69)));
        assert!(!lineage(std::process::id() as i32).is_empty());
        let job = |id: &str, pid: u32, state: &str| -> crate::jobs::Job {
            serde_json::from_value(json!({"id": id, "tool": "bash", "mcp": "", "jsonrpc_id": 0,
                "state": state, "issued": 1, "pid": pid}))
            .unwrap()
        };
        let jobs = [
            job("00aa", 0, "running"),
            job("00ab", 69, "running"),
            job("00ac", 50, "done"),
        ];
        let mut e =
            json!({"sids": [400, 69, 1], "top": [{"sids": [50]}, {"sids": [7, 0]}, {"sids": []}]});
        name_jobs(&mut e, &jobs[1..]);
        assert_eq!(
            e,
            json!({"job": {"id": "00ab", "running": true},
            "top": [{"job": {"id": "00ac", "running": false}}, {}, {}]})
        );
    }

    #[test]
    fn the_same_process_is_not_told_again() {
        let t = Instant::now();
        let min = |m: u64| t + Duration::from_secs(m * 60);
        let mut w = Warned::default();
        assert!(w.due("chrome", min(0)));
        assert!(!w.due("grep 3", min(5))); // too soon for any
        assert!(!w.due("chrome", min(60)));
        assert!(w.due("grep 3", min(60)));
        assert!(!w.due("grep 3", min(120)) && !w.due("chrome", min(120)));
        assert!(w.due("grep 4", min(120))); // another process
        assert!(w.due("chrome", min(361)));
    }

    #[test]
    fn kernel_kills_are_read_from_its_log() {
        let k = parse_kill("3,812,5500123,-;Out of memory: Killed process 71 (grep) total-vm:8000000kB, anon-rss:7782400kB, file-rss:0kB, shmem-rss:0kB, UID:1000 pgtables:1kB oom_score_adj:0\n").unwrap();
        assert_eq!(
            (k.pid, k.name.as_str(), k.kb >> 10, k.page),
            (71, "grep", 7600, false)
        );
        assert!(parse_kill("3,1,1,-;Memory cgroup out of memory: Killed process 71 (chrome) total-vm:1kB, anon-rss:1kB").is_none());
        assert!(parse_kill("6,1,1,-;usb 1-1: new device\n").is_none());
    }

    #[test]
    fn the_addon_is_not_a_page() {
        assert!(is_page(
            "chrome",
            "/opt/google/chrome/chrome --type=renderer --lang=en"
        ));
        assert!(!is_page(
            "chrome",
            "/opt/google/chrome/chrome --type=renderer --extension-process"
        ));
        assert!(!is_page(
            "chrome",
            "/opt/google/chrome/chrome --type=gpu-process"
        ));
        assert!(!is_page("bash", "bash --type=renderer"));
    }
}
