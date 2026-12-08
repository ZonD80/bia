//! Backconnect flights: the landing machine dials the flyer.
//!
//! A bia on a server cannot reach a computer at home (behind a router, no public address).
//! So it is the other way round: `carry_fly_wait` makes a land secret here and waits on TCP
//! 4791; the home computer is set up to land (the land ISO asks for the land line, or
//! `takeover.sh --land --land-from <address> --land-secret <S>`), keeps the line in
//! `/etc/bia/land.from` next to `/etc/bia/land.secret`, and connects here. The flight is the
//! same `BIA2` as a server flight (both prove the secret, the archive travels encrypted); only
//! the TCP direction is reversed. The flyer folds after the proof, so the landing side waits
//! for it: empty frames keep the connection alive meanwhile.
//!
//! The wait is kept in `files/state/land-back.json` and resumes when the carry MCP starts
//! again (after a reboot or an update) until it lands, expires or is cancelled. That file
//! travels in the fold: a landing deletes the copy (`forget_on_landing`).
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const ARCHIVE_BACK: &str = "/var/tmp/bia-carry-back.tar.gz";
/// The flyer this machine dials when it lands (`host[:port]`), beside `land.secret`.
const LAND_FROM: &str = "/etc/bia/land.from";
const KEEPALIVE: Duration = Duration::from_secs(15);
const DEFAULT_HOURS: u32 = 72;

pub(super) fn land_from_path() -> PathBuf {
    std::env::var_os("BIA_LAND_FROM_FILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(LAND_FROM))
}

fn state_path() -> PathBuf {
    std::env::var_os("BIA_LAND_BACK")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/home/bia/files/state/land-back.json"))
}

/// A wait for a landing machine to call in.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Wait {
    secret: String,
    /// How the landing machine reaches this one: `address` or `address:port`.
    address: String,
    port: u16,
    created: u64,
    expires: u64,
    #[serde(default)]
    include_backups: bool,
}

impl Wait {
    fn line(&self) -> String {
        format!("{} {}", self.target(), self.secret)
    }
    fn target(&self) -> String {
        let h = self.address.trim();
        let h = if h.contains(':') && !h.starts_with('[') {
            format!("[{h}]")
        } else {
            h.to_string()
        };
        if self.port == TCP_PORT {
            h
        } else {
            format!("{h}:{}", self.port)
        }
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn load() -> Option<Wait> {
    serde_json::from_slice(&std::fs::read(state_path()).ok()?).ok()
}

fn save(w: &Wait) -> Result<(), String> {
    let p = state_path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(w).unwrap_or_default())
        .map_err(|e| format!("save the wait: {e}"))?;
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        if let Some(files) = p.parent().and_then(std::path::Path::parent) {
            own_like_files(&tmp, files);
        }
    }
    std::fs::rename(&tmp, &p).map_err(|e| format!("save the wait: {e}"))
}

fn clear() {
    let _ = std::fs::remove_file(state_path());
}

/// The archive that landed carries the flyer's wait: it is not this machine's.
pub fn forget_on_landing() {
    clear();
    let _ = std::fs::remove_file(land_from_path());
}

// ---- the waiting side (the flyer) ----------------------------------------------

/// The MCP's own context (not a tool call's): notices from the waiting thread go through it.
static BASE: OnceLock<Ctx> = OnceLock::new();
/// The running waiter's stop flag.
static RUNNING: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

/// At MCP start: take up a wait that was running before a restart, reboot or update.
pub fn resume(ctx: Ctx) {
    let _ = BASE.set(ctx);
    if let Some(w) = load() {
        if w.expires > now() {
            start(w);
        } else {
            clear();
        }
    }
}

fn base() -> Ctx {
    BASE.get().cloned().unwrap_or_else(Ctx::console)
}

fn notice(text: &str) {
    let ctx = base();
    ctx.log(text);
    if !ctx.plain() {
        ctx.inbound("system", "carry", "", text);
    }
}

fn stop_running() {
    if let Some(flag) = RUNNING.lock().unwrap().take() {
        flag.store(true, Ordering::SeqCst);
    }
}

fn start(w: Wait) {
    stop_running();
    let flag = Arc::new(AtomicBool::new(false));
    *RUNNING.lock().unwrap() = Some(flag.clone());
    let _ = std::thread::Builder::new()
        .name("carry-fly-wait".into())
        .spawn(move || serve(&base(), w, &flag));
}

/// Public IPv4 addresses on this machine's interfaces.
fn public_v4() -> Vec<Ipv4Addr> {
    iface_v4(false)
        .into_iter()
        .filter(|ip| {
            let o = ip.octets();
            !(ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || (o[0] == 100 && (64..128).contains(&o[1])))
        })
        .collect()
}

/// `carry_fly_wait`: make a land secret and wait for the machine that uses it to call in.
pub fn fly_wait(
    address: Option<&str>,
    port: Option<u16>,
    hours: Option<u32>,
    include_backups: bool,
    cancel: bool,
    renew: bool,
) -> Result<String, String> {
    if cancel {
        let had = load().is_some();
        stop_running();
        clear();
        return Ok(if had {
            "stopped waiting; the land secret is deleted (a computer set up with it can no longer land here)".into()
        } else {
            "no wait was running".into()
        });
    }
    if let Some(w) = load().filter(|w| w.expires > now() && !renew) {
        let running = RUNNING.lock().unwrap().is_some();
        if !running {
            start(w.clone());
        }
        return Ok(format!(
            "already waiting (since {} min ago; renew=true makes a new secret, cancel=true stops).\n{}",
            (now().saturating_sub(w.created)) / 60,
            steps(&w)
        ));
    }
    if !include_backups {
        crate::archive::refuse_old_backups(std::path::Path::new("/"), None, "carry_fly_wait")?;
    }
    let address = match address.map(str::trim).filter(|a| !a.is_empty()) {
        Some(a) => {
            let (h, p) = split_host_port(a, 0);
            if p != 0 && port.is_some_and(|q| q != p) {
                return Err(format!("address names port {p} but port is {}", port.unwrap_or(0)));
            }
            if p != 0 {
                return fly_wait_at(&h, p, hours, include_backups);
            }
            h
        }
        None => match public_v4().first() {
            Some(ip) => ip.to_string(),
            None => {
                return Err("this machine has no public address on its interfaces (it sits behind NAT or a router): pass address = the public address or name that reaches it (the one root uses for the web app), with TCP 4791 forwarded to it".into())
            }
        },
    };
    fly_wait_at(&address, port.unwrap_or(TCP_PORT), hours, include_backups)
}

fn fly_wait_at(
    address: &str,
    port: u16,
    hours: Option<u32>,
    include_backups: bool,
) -> Result<String, String> {
    let hours = hours
        .filter(|h| *h > 0)
        .unwrap_or(DEFAULT_HOURS)
        .min(24 * 30);
    let t = now();
    let w = Wait {
        secret: new_secret()?,
        address: address.to_string(),
        port,
        created: t,
        expires: t + hours as u64 * 3600,
        include_backups,
    };
    // the port must be free now, else the steps would send root into a dead end
    drop(bind(port).map_err(|e| format!("{e} (is a carry_land or another wait using it?)"))?);
    save(&w)?;
    start(w.clone());
    Ok(format!(
        "waiting for {hours} h (also across reboots and updates).\n{}",
        steps(&w)
    ))
}

/// What root does on the computer that is to become this agent.
fn steps(w: &Wait) -> String {
    let line = w.line();
    let target = w.target();
    format!(
        "Land line (tell root exactly): {line}\n\
         Tell root, in their language, how to make the other computer (at home or anywhere with internet; everything on its disk is erased) take this agent:\n\
         A. Any PC (network cable or Wi-Fi): download https://github.com/zond80/bia/releases/latest/download/bia-land-x86_64.iso.xz (bia-land-arm64.iso.xz on ARM), write it to a USB stick with balenaEtcher (it takes the .xz as is) and boot the PC from the stick. At \"What should this computer become?\" type 2 (land, backconnect), answer the network questions, at \"Land line\" type: {line}\n\
         then type the disk to install onto. When it says so, remove the stick and press Enter: the PC restarts and calls here by itself.\n\
         B. A computer that runs Ubuntu or Debian: in its terminal run\n\
         curl -fsSL https://github.com/zond80/bia/releases/latest/download/takeover.sh | sudo bash -s -- --land --land-from {target} --land-secret {secret} --wipe <disk> --reboot\n\
         (<disk> is the disk under / in lsblk, e.g. /dev/sda or /dev/nvme0n1; the script checks first and asks before it changes anything).\n\
         When it calls in, this machine folds and sends itself (it keeps running here); a system notice on channel carry says how it went. TCP {port} must reach this machine (open it in the provider's firewall). Stop: carry_fly_wait(cancel=true).",
        secret = w.secret,
        port = w.port,
    )
}

fn bind(port: u16) -> Result<TcpListener, String> {
    TcpListener::bind(("::", port))
        .or_else(|_| TcpListener::bind(("0.0.0.0", port)))
        .map_err(|e| format!("tcp {port}: {e}"))
}

/// The waiting thread: accept, prove, fold, send. Ends when the agent flew, the wait
/// expired, was cancelled or replaced.
fn serve(ctx: &Ctx, w: Wait, stop: &AtomicBool) {
    let secret = normalize_secret(&w.secret);
    let mut listener: Option<TcpListener> = None;
    let mut bind_err = String::new();
    let mut failures = 0u32;
    ctx.log(format!(
        "fly-wait: waiting on TCP {} for a landing machine with the land secret",
        w.port
    ));
    loop {
        if stop.load(Ordering::SeqCst) || load().as_ref() != Some(&w) {
            return;
        }
        if now() >= w.expires {
            clear();
            notice("[carry] nobody called in with the land secret before the wait expired; stopped waiting (carry_fly_wait makes a new one)");
            return;
        }
        let Some(l) = listener.as_ref() else {
            match bind(w.port).and_then(|l| {
                l.set_nonblocking(true)
                    .map(|_| l)
                    .map_err(|e| e.to_string())
            }) {
                Ok(l) => listener = Some(l),
                Err(e) => {
                    if e != bind_err {
                        ctx.log(format!("fly-wait: {e}; retrying"));
                        bind_err = e;
                    }
                    std::thread::sleep(Duration::from_secs(10));
                }
            }
            continue;
        };
        let (mut stream, addr) = match l.accept() {
            Ok(pair) => pair,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(300));
                continue;
            }
            Err(e) => {
                ctx.log(format!("fly-wait: accept: {e}"));
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        };
        // the listener is dual-stack: show 10.0.0.2, not ::ffff:10.0.0.2 (the port is the caller's own)
        let addr = addr.ip().to_canonical();
        if prepare_stream(&stream).is_err() {
            continue;
        }
        ctx.log(format!("fly-wait: {addr} connected"));
        let mut ch = match handshake_secret(ctx, &mut stream, true, &secret) {
            Ok(ch) => ch,
            Err(e) => {
                failures += 1;
                ctx.log(format!("fly-wait: {addr}: {e}"));
                std::thread::sleep(Duration::from_secs(failures.min(30) as u64));
                continue;
            }
        };
        notice(&format!("[carry] {addr} called in with the land secret: folding this agent and sending it there"));
        match send_back(ctx, &mut stream, &mut ch, w.include_backups) {
            Ok(()) => {
                clear();
                notice(&format!("[carry] flew to {addr}: that computer accepted this agent and reboots as it. This machine keeps running as it is; tell root."));
                return;
            }
            Err(e) => {
                notice(&format!("[carry] the flight to {addr} failed: {e}. Still waiting: that computer calls in again by itself."));
            }
        }
    }
}

/// Fold (keeping the connection alive with empty frames), send, wait for the ack.
fn send_back(
    ctx: &Ctx,
    stream: &mut TcpStream,
    ch: &mut Secure,
    include_backups: bool,
) -> Result<(), String> {
    if !include_backups {
        crate::archive::refuse_old_backups(std::path::Path::new("/"), None, "carry_fly_wait")?;
    }
    let archive = PathBuf::from(ARCHIVE_BACK);
    let folding = {
        let ctx = ctx.clone();
        let archive = archive.clone();
        std::thread::spawn(move || crate::archive::fold_into(&ctx, &archive))
    };
    let result = (|| {
        let mut last = Instant::now();
        while !folding.is_finished() {
            if last.elapsed() >= KEEPALIVE {
                ch.send(stream, &[])?;
                last = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        let len = folding
            .join()
            .map_err(|_| "the fold crashed".to_string())??;
        send_archive_secret(ctx, stream, ch, &archive, len)?;
        let ack = ch.recv(ctx, stream, Duration::from_secs(300))?;
        if ack != [1u8] {
            return Err("the landing machine rejected the archive".to_string());
        }
        Ok(())
    })();
    let _ = std::fs::remove_file(&archive);
    result
}

// ---- the landing side (dials the flyer) ----------------------------------------

/// Land by calling `from` (`host[:port]`) until a flight with `secret` arrives.
pub(super) fn land_dial(
    ctx: &Ctx,
    from: &str,
    timeout: Duration,
    secret: &str,
) -> Result<String, String> {
    let path = PathBuf::from(ARCHIVE_IN);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    ctx.log(format!(
        "land: calling the bia at {from} (TCP, land secret) until it flies here"
    ));
    let start = Instant::now();
    let mut delay = 5u64;
    let mut said = String::new();
    loop {
        ctx.check_cancel()?;
        if start.elapsed() > timeout {
            return Err("timed out calling the flying bia".into());
        }
        let attempt = resolve(from, TCP_PORT).and_then(|addr| {
            let s = TcpStream::connect_timeout(&addr, Duration::from_secs(10))
                .map_err(|e| format!("{addr}: {e}"))?;
            Ok((s, addr))
        });
        let err = match attempt {
            Ok((mut stream, addr)) => {
                ctx.log(format!("land: connected to {addr}"));
                match prepare_stream(&stream)
                    .and_then(|_| land_session_secret(ctx, &mut stream, secret, &path))
                {
                    Ok(()) => break,
                    Err(e) => {
                        let _ = std::fs::remove_file(&path);
                        e
                    }
                }
            }
            Err(e) => e,
        };
        // the same failure (the flyer is not waiting yet) only once
        if err != said {
            ctx.log(format!("land: {err}; calling again"));
            said = err;
        }
        std::thread::sleep(Duration::from_secs(delay));
        delay = (delay * 2).min(60);
    }
    let _ = std::fs::remove_file(land_secret_path());
    let _ = std::fs::remove_file(land_from_path());
    ctx.log("land: archive accepted, unfolding");
    crate::archive::unfold_file(ctx, &path, crate::archive::Mode::Land)
}

/// `address[:port] secret` as typed at the land ISO (also `address:port secret`, `[v6]:port`).
pub fn parse_line(line: &str) -> Option<(String, String)> {
    let mut it = line.split_whitespace();
    let target = it.next()?.to_string();
    let secret = normalize_secret(&it.collect::<Vec<_>>().join(""));
    (secret.len() >= MIN_SECRET && !target.is_empty()).then_some((target, secret))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn land_line_reads_back() {
        let w = Wait {
            secret: "ABCD-EFGH-JKLM-NPQR-STUV-WXYZ-2345".into(),
            address: "203.0.113.7".into(),
            port: TCP_PORT,
            created: 0,
            expires: 1,
            include_backups: false,
        };
        assert_eq!(w.line(), "203.0.113.7 ABCD-EFGH-JKLM-NPQR-STUV-WXYZ-2345");
        let (t, s) = parse_line(&w.line()).unwrap();
        assert_eq!(t, "203.0.113.7");
        assert_eq!(s, "ABCDEFGHJKLMNPQRSTUVWXYZ2345");
        let w6 = Wait {
            address: "2001:db8::1".into(),
            port: 14791,
            ..w.clone()
        };
        assert_eq!(w6.target(), "[2001:db8::1]:14791");
        assert_eq!(resolve(&w6.target(), TCP_PORT).unwrap().port(), 14791);
        // typed with spaces instead of dashes, lower case
        assert_eq!(
            parse_line("bia.example.com:99 abcd efgh jklm npqr stuv wxyz 2345").unwrap(),
            (
                "bia.example.com:99".into(),
                "ABCDEFGHJKLMNPQRSTUVWXYZ2345".into()
            )
        );
        assert!(parse_line("203.0.113.7 SHORT").is_none());
        assert!(parse_line("").is_none());
    }

    /// The landing side dials, the flyer accepts, folds (here: keepalives) and sends.
    #[test]
    fn reversed_flight_with_keepalives() {
        let secret = "ABCDEFGHJKLMNPQRSTUVWXYZ2345";
        let data: Vec<u8> = (0..150_000u32).map(|i| (i * 13 % 251) as u8).collect();
        let src = std::env::temp_dir().join(format!("bia-back-src-{}", std::process::id()));
        let dst = std::env::temp_dir().join(format!("bia-back-dst-{}", std::process::id()));
        std::fs::write(&src, &data).unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let d2 = dst.clone();
        let lander = std::thread::spawn(move || {
            let mut s = TcpStream::connect(addr).unwrap();
            prepare_stream(&s).unwrap();
            land_session_secret(&Ctx::console(), &mut s, secret, &d2)
        });
        let (mut s, _) = l.accept().unwrap();
        prepare_stream(&s).unwrap();
        let ctx = Ctx::console();
        let mut ch = handshake_secret(&ctx, &mut s, true, secret).unwrap();
        for _ in 0..3 {
            ch.send(&mut s, &[]).unwrap();
        }
        send_archive_secret(&ctx, &mut s, &mut ch, &src, data.len() as u64).unwrap();
        assert_eq!(ch.recv(&ctx, &s, Duration::from_secs(10)).unwrap(), [1u8]);
        lander.join().unwrap().unwrap();
        assert_eq!(std::fs::read(&dst).unwrap(), data);
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&dst);
    }

    #[test]
    fn wait_is_kept_and_cancelled() {
        let dir = std::env::temp_dir().join(format!("bia-back-state-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("state")).unwrap();
        std::env::set_var("BIA_LAND_BACK", dir.join("state/land-back.json"));
        // a free port, so the wait can bind it (another test may take it meanwhile: try again)
        let (port, out) = (0..20)
            .find_map(|_| {
                let p = TcpListener::bind("[::]:0").ok()?.local_addr().ok()?.port();
                fly_wait_at("198.51.100.4", p, Some(1), true)
                    .ok()
                    .map(|o| (p, o))
            })
            .expect("a free port");
        let w = load().unwrap();
        assert!(
            out.contains(&format!("198.51.100.4:{port} {}", w.secret)),
            "{out}"
        );
        assert!(out.contains("--land-from 198.51.100.4:"), "{out}");
        let again = fly_wait(None, None, None, true, false, false).unwrap();
        assert!(again.starts_with("already waiting"), "{again}");
        assert!(again.contains(&w.secret), "same secret");
        assert!(fly_wait(None, None, None, true, true, false)
            .unwrap()
            .starts_with("stopped"));
        assert!(load().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
