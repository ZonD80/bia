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
use std::io::Write;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const LOG: &str = "/home/bia/files/state/memguard/memory.log";
/// Kills, one JSON a line; mcp/chrome reads it (memwatch) and tells the model.
const EVENTS: &str = "/run/bia/memguard.jsonl";
const LOG_MAX: u64 = 2 << 20;
/// A page smaller than this is not worth ending.
const MIN_PAGE_KB: u64 = 40 << 10;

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

/// Pages the kernel ended because Chrome reached its own limit (proc.rs of mcp/chrome).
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
            Out::Event(v) => {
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
    let mut bad = 0;
    loop {
        let Some(m) = Mem::read() else { return };
        if last_scores.elapsed() >= Duration::from_secs(5) {
            scores();
            last_scores = Instant::now();
            let k = scope_kills();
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
            kills = k; // a new Chrome counts from zero
        }
        let every = if m.tight() { 60 } else { 600 };
        if last_line.elapsed() >= Duration::from_secs(every) {
            log(&m, &top(&processes()));
            last_line = Instant::now();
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
                    let what = if v.page { "page" } else { "program" };
                    let _ = tx.send(Out::Event(json!({"what": what, "why": "machine", "name": v.name, "pid": v.pid, "mb": v.kb >> 10})));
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
