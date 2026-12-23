//! Start, stop and restart the Google Chrome profile this MCP drives.
use std::fs;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// Chrome is not in Debian's sources: Google's .deb (amd64 and arm64) installs it and adds
/// Google's apt source, so later apt-get upgrades keep it current.
pub const MISSING: &str = "Google Chrome is not installed. It is not in Debian's sources: install the official package from Google with bash: curl -fLo /tmp/chrome.deb https://dl.google.com/linux/direct/google-chrome-stable_current_$(dpkg --print-architecture).deb && apt-get install -y /tmp/chrome.deb && rm /tmp/chrome.deb (it also adds Google's apt source for updates). Then call chrome_install again.";

const BINS: &[&str] = &[
    "/usr/bin/google-chrome-stable",
    "/usr/bin/google-chrome",
    "/opt/google/chrome/google-chrome",
    "/opt/google/chrome/chrome",
];

pub fn find_bin() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BIA_CHROME_BIN")
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    {
        return Some(p); // tests: Chromium, which Debian has for every architecture
    }
    BINS.iter()
        .map(PathBuf::from)
        .find(|p| p.is_file())
        .and_then(|p| p.canonicalize().ok().or(Some(p)))
}

pub fn require() -> Result<PathBuf, String> {
    find_bin().ok_or_else(|| MISSING.to_string())
}

pub fn running() -> bool {
    let Some(bin) = find_bin() else { return false };
    chrome_pids(&bin)
        .iter()
        .any(|pid| *pid != std::process::id())
}

/// Local CDP endpoint for chrome-devtools-mcp (`--browser-url`).
pub const DEBUG_PORT: u16 = 9222;
pub const DEBUG_URL: &str = "http://127.0.0.1:9222";

/// Non-default profile path. Chrome 136+ ignores `--remote-debugging-port` on the
/// default dir (`~/.config/google-chrome`), so automation must use another path.
pub const PROFILE: &str = "/home/bia/.config/bia-chrome";
const LEGACY_PROFILE: &str = "/home/bia/.config/google-chrome";

pub fn profile_dir() -> PathBuf {
    PathBuf::from(PROFILE)
}

pub fn status() -> Result<serde_json::Value, String> {
    let bin = require()?;
    Ok(serde_json::json!({
        "installed": true,
        "bin": bin,
        "running": running(),
        "profile": PROFILE,
        "debug_url": DEBUG_URL,
        "debug_ready": debug_ready(),
        "user": USER,
        "display": display(),
        "webgpu": webgpu(),
    }))
}

/// True when Chrome answers on the remote-debugging port.
pub fn debug_ready() -> bool {
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], DEBUG_PORT)),
        Duration::from_millis(200),
    )
    .is_ok()
}

/// Wait until the debugging port accepts connections (after start/restart).
pub fn wait_debug(secs: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if debug_ready() {
            return true;
        }
        sleep(Duration::from_millis(100));
    }
    false
}

pub fn start() -> Result<u32, String> {
    let bin = require()?;
    if running() {
        return Err(
            "Chrome is already running. Use restart to reload it with the extension.".into(),
        );
    }
    spawn(&bin)
}

pub fn stop() -> Result<String, String> {
    let bin = require()?;
    let pids = chrome_pids(&bin);
    if pids.is_empty() {
        return Ok("Chrome is not running".into());
    }
    for pid in &pids {
        signal(*pid, libc::SIGTERM);
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && running() {
        sleep(Duration::from_millis(100));
    }
    for pid in chrome_pids(&bin) {
        signal(pid, libc::SIGKILL);
    }
    let _ = fs::remove_file(pid_path());
    Ok(format!("stopped {} process(es)", pids.len()))
}

pub fn restart() -> Result<u32, String> {
    let _ = stop();
    sleep(Duration::from_millis(300));
    spawn(&require()?)
}

/// How Chrome draws without a graphics card. WebGL (maps, 3D pages) comes from Chrome's own
/// SwiftShader and costs ordinary pages nothing. WebGPU is a choice: measured with Chrome 159, its
/// canvas only shows when Mesa draws every page too (else the GPU process crashes, or the canvas
/// stays blank while sites believe it works), and then scrolling a full screen fills two cores.
fn graphics_flags(webgpu: bool) -> &'static [&'static str] {
    if webgpu {
        &["--use-angle=gl", "--ignore-gpu-blocklist", "--enable-unsafe-webgpu", "--use-webgpu-adapter=swiftshader"]
    } else {
        &["--disable-gpu", "--enable-unsafe-swiftshader"]
    }
}

/// There when WebGPU is on.
fn webgpu_path() -> PathBuf {
    log_path().with_file_name("webgpu")
}

pub fn webgpu() -> bool {
    webgpu_path().exists()
}

/// Kept across restarts and reboots; counts from the next start of Chrome.
pub fn set_webgpu(on: bool) -> Result<(), String> {
    let p = webgpu_path();
    let r = if on {
        fs::create_dir_all(p.parent().unwrap_or(Path::new("/"))).and_then(|()| fs::write(&p, "on\n"))
    } else {
        fs::remove_file(&p)
    };
    match r {
        Err(e) if on || e.kind() != std::io::ErrorKind::NotFound => Err(format!("{}: {e}", p.display())),
        _ => Ok(()),
    }
}

/// Chrome always runs as `bia` on the machine display `:0`.
const USER: &str = "bia";
pub const DISPLAY: &str = ":0";

fn spawn(bin: &Path) -> Result<u32, String> {
    let home = ensure_account()?;
    let profile = ensure_profile()?;
    crate::dialog::prepare();
    // stop() may SIGKILL Chrome; without this the next launch shows "Restore pages?".
    clear_crash_restore_flags(&profile);
    clear_singleton(&profile);
    let log = log_path();
    if let Some(d) = log.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let runtime = runtime_dir()?;
    let limit = memory_limit();
    let mut cmd = match &limit {
        Some(args) => {
            let mut c = Command::new("systemd-run");
            c.args(args).arg("runuser");
            c
        }
        None => Command::new("runuser"),
    };
    cmd.args(["-u", USER, "--", bin.to_str().unwrap_or("")])
        .args([
            &format!("--user-data-dir={}", profile.display()),
            &format!("--remote-debugging-port={DEBUG_PORT}"),
            "--remote-debugging-address=127.0.0.1",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-infobars",
            // readable as elements (screen_snapshot): its own dialogs, like Select a certificate
            "--force-renderer-accessibility",
            // the bus below has no keyring: the profile's saved logins stay readable as they are
            "--password-store=basic",
        ])
        .args(graphics_flags(webgpu()))
        .env("HOME", &home)
        .env("USER", USER)
        .env("LOGNAME", USER)
        .env("DISPLAY", DISPLAY)
        .env("XAUTHORITY", home.join(".Xauthority"))
        .env("XDG_RUNTIME_DIR", &runtime)
        .env("LANG", "C.UTF-8")
        // bia's own session bus, where accessibility lives; root's and its fcitx5 settings from
        // bia-session are not this user's
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}/bus", runtime.display()),
        )
        .env("ACCESSIBILITY_ENABLED", "1")
        .env_remove("GLFW_IM_MODULE")
        .env_remove("GTK_IM_MODULE")
        .env_remove("QT_IM_MODULE")
        .env_remove("XMODIFIERS")
        .stdin(Stdio::null());
    if webgpu() {
        cmd.env("LIBGL_ALWAYS_SOFTWARE", "1");
    }
    // bia's processes are the last the kernel ends when memory runs out (bia-memguard); Chrome is not
    unsafe {
        cmd.pre_exec(|| {
            let f = libc::open(c"/proc/self/oom_score_adj".as_ptr(), libc::O_WRONLY);
            if f >= 0 {
                libc::write(f, c"0".as_ptr().cast(), 1);
                libc::close(f);
            }
            Ok(())
        });
    }
    if let Ok(f) = fs::OpenOptions::new().create(true).append(true).open(&log) {
        if let Ok(err) = f.try_clone() {
            cmd.stdout(Stdio::from(f)).stderr(Stdio::from(err));
        }
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("start chrome as {USER}: {e}"))?;
    if limit.is_some() && !scoped(&mut child) {
        // systemd did not answer: Chrome without a limit is better than no Chrome
        let _ = child.kill();
        let _ = child.wait();
        eprintln!("chrome: no memory scope, starting without a limit");
        NO_SCOPE.store(true, Ordering::Relaxed);
        return spawn(bin);
    }
    let pid = child.id();
    remember(pid)?;
    let _ = Command::new("chown")
        .args([USER, crate::host::sock_path().to_str().unwrap_or("")])
        .status();
    let _ = Command::new("chmod")
        .args(["600", crate::host::sock_path().to_str().unwrap_or("")])
        .status();
    Ok(pid)
}

static NO_SCOPE: AtomicBool = AtomicBool::new(false);

/// systemd-run arguments that put Chrome in a scope of its own with a memory limit: at the limit
/// the kernel ends one page (pages carry the highest OOM score) instead of the whole machine
/// slowing down. No MemoryHigh: that would slow Chrome to a crawl and keep the disk busy. The scope
/// goes with bia.service, as Chrome did when it ran inside it. None without systemd (Android).
fn memory_limit() -> Option<Vec<String>> {
    if NO_SCOPE.load(Ordering::Relaxed)
        || !Path::new("/run/systemd/system").is_dir()
        || !Path::new("/usr/bin/systemd-run").is_file()
    {
        return None;
    }
    let info = fs::read_to_string("/proc/meminfo").ok()?;
    let total: u64 = info.lines().find_map(|l| {
        l.strip_prefix("MemTotal:")?
            .split_whitespace()
            .next()?
            .parse()
            .ok()
    })?;
    let (ram, swap) = limits_mb(total);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis();
    Some(
        [
            "--scope".to_string(),
            "--quiet".into(),
            "--collect".into(),
            format!("--unit=bia-chrome-{stamp}"),
            "--property=PartOf=bia.service".into(),
            // the default would stop all of Chrome when the kernel ends one page
            "--property=OOMPolicy=continue".into(),
            format!("--property=MemoryMax={ram}M"),
            format!("--property=MemorySwapMax={swap}M"),
            "--".into(),
        ]
        .to_vec(),
    )
}

/// Chrome's share: 60 % of the RAM (at least 1 GiB) and an eighth of it in swap.
fn limits_mb(total_kb: u64) -> (u64, u64) {
    let mb = total_kb / 1024;
    ((mb * 60 / 100).max(1024), mb / 8)
}

/// systemd-run joins its scope and then becomes the command: wait until it has.
fn scoped(child: &mut std::process::Child) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return false;
        }
        let comm = fs::read_to_string(format!("/proc/{}/comm", child.id())).unwrap_or_default();
        let cg = fs::read_to_string(format!("/proc/{}/cgroup", child.id())).unwrap_or_default();
        if cg.contains("/bia-chrome-") && comm.trim() != "systemd-run" {
            return true;
        }
        sleep(Duration::from_millis(50));
    }
    false
}

#[cfg(test)]
mod tests {
    #[test]
    fn webgpu_never_goes_with_disable_gpu() {
        // together the GPU process crashes, or the canvas stays blank
        assert!(super::graphics_flags(false).contains(&"--disable-gpu"));
        let on = super::graphics_flags(true);
        assert!(on.contains(&"--enable-unsafe-webgpu") && !on.iter().any(|f| f.starts_with("--disable-gpu")));
    }

    #[test]
    fn chrome_gets_a_share_of_the_ram() {
        assert_eq!(super::limits_mb(3996176), (2341, 487));
        assert_eq!(super::limits_mb(1 << 20).0, 1024);
    }
}

/// Ensure the non-default profile exists; move the legacy default profile once if needed.
pub fn ensure_profile() -> Result<PathBuf, String> {
    let _ = ensure_account()?;
    let profile = profile_dir();
    migrate_legacy_profile(&profile)?;
    fs::create_dir_all(&profile).map_err(|e| format!("{}: {e}", profile.display()))?;
    owned(PROFILE, "700")?;
    Ok(profile)
}

fn profile_populated(dir: &Path) -> bool {
    dir.join("Default").is_dir() || dir.join("Local State").is_file()
}

fn migrate_legacy_profile(profile: &Path) -> Result<(), String> {
    if profile_populated(profile) {
        return Ok(());
    }
    let legacy = PathBuf::from(LEGACY_PROFILE);
    if !profile_populated(&legacy) {
        return Ok(());
    }
    // Prefer rename so cookies/sessions stay on the same inode tree.
    if profile.exists() {
        let _ = fs::remove_dir(profile); // only succeeds if empty
    }
    match fs::rename(&legacy, profile) {
        Ok(()) => {
            let _ = owned(PROFILE, "700");
            Ok(())
        }
        Err(e) => Err(format!(
            "move Chrome profile {} → {}: {e}",
            legacy.display(),
            profile.display()
        )),
    }
}

fn ensure_account() -> Result<PathBuf, String> {
    let home = PathBuf::from("/home/bia");
    let exists = Command::new("id")
        .arg(USER)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !exists {
        let st = Command::new("adduser")
            .args([
                "--disabled-password",
                "--gecos",
                "",
                "--home",
                "/home/bia",
                "--shell",
                "/bin/bash",
                USER,
            ])
            .status()
            .map_err(|e| format!("adduser: {e}"))?;
        if !st.success() {
            return Err("could not create user bia".into());
        }
    }
    let dirs: &[(&str, &str)] = &[
        ("/home/bia", "755"),
        ("/home/bia/.config", "700"),
        (PROFILE, "700"),
        ("/home/bia/.local", "700"),
        ("/home/bia/.local/share", "700"),
    ];
    for (path, mode) in dirs {
        fs::create_dir_all(path).map_err(|e| format!("{path}: {e}"))?;
        owned(path, mode)?;
    }
    let _ = runtime_dir()?;
    Ok(home)
}

fn runtime_dir() -> Result<PathBuf, String> {
    let out = Command::new("id")
        .args(["-u", USER])
        .output()
        .map_err(|e| format!("id: {e}"))?;
    if !out.status.success() {
        return Err("user bia has no uid".into());
    }
    let uid = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let dir = PathBuf::from(format!("/run/user/{uid}"));
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    owned(dir.to_str().unwrap_or(""), "700")?;
    Ok(dir)
}

fn owned(path: &str, mode: &str) -> Result<(), String> {
    let st = Command::new("chown")
        .args(["bia:bia", path])
        .status()
        .map_err(|e| format!("chown {path}: {e}"))?;
    if !st.success() {
        return Err(format!("chown {path} failed"));
    }
    let st = Command::new("chmod")
        .args([mode, path])
        .status()
        .map_err(|e| format!("chmod {path}: {e}"))?;
    if !st.success() {
        return Err(format!("chmod {path} failed"));
    }
    Ok(())
}

pub fn wait_connected(connected: impl Fn() -> bool, secs: u64) -> bool {
    let deadline = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < deadline {
        if connected() {
            return true;
        }
        sleep(Duration::from_millis(200));
    }
    connected()
}

fn display() -> String {
    DISPLAY.into()
}

/// spawn runs only when no Chrome is up, so the profile lock is a leftover. Chrome reads
/// `SingletonLock -> <hostname>-<pid>` and, when the hostname differs (the machine was
/// renamed, or the profile came from another one), takes the profile as in use elsewhere:
/// it does not open the debug port.
fn clear_singleton(profile: &Path) {
    for f in ["SingletonLock", "SingletonSocket", "SingletonCookie"] {
        let _ = fs::remove_file(profile.join(f));
    }
}

/// Pretend the last exit was clean so Chrome skips the "Restore pages?" interstitial.
/// Flags like `--disable-session-crashed-bubble` were removed from Chromium; editing
/// these prefs is the supported workaround after SIGKILL/restart.
fn clear_crash_restore_flags(profile: &Path) {
    let local_state = profile.join("Local State");
    let prefs = profile.join("Default/Preferences");
    patch_json_file(&local_state, |v| {
        let Some(obj) = v.as_object_mut() else {
            return;
        };
        let profile = obj
            .entry("profile")
            .or_insert_with(|| serde_json::json!({}));
        if let Some(p) = profile.as_object_mut() {
            p.insert("exited_cleanly".into(), serde_json::Value::Bool(true));
        }
    });
    patch_json_file(&prefs, |v| {
        let Some(obj) = v.as_object_mut() else {
            return;
        };
        let profile = obj
            .entry("profile")
            .or_insert_with(|| serde_json::json!({}));
        if let Some(p) = profile.as_object_mut() {
            p.insert(
                "exit_type".into(),
                serde_json::Value::String("Normal".into()),
            );
        }
    });
    // MCP often runs as root; Chrome runs as bia — keep ownership correct.
    for path in [&local_state, &prefs] {
        if path.is_file() {
            let _ = owned(path.to_str().unwrap_or(""), "600");
        }
    }
}

fn patch_json_file(path: &Path, f: impl FnOnce(&mut serde_json::Value)) {
    let Ok(raw) = fs::read_to_string(path) else {
        return;
    };
    if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&raw) {
        if v.is_object() {
            f(&mut v);
            if let Ok(out) = serde_json::to_vec(&v) {
                let _ = fs::write(path, out);
            }
            return;
        }
    }
    // Fallback if Preferences isn't strict JSON for some reason.
    let patched = raw
        .replace("\"exited_cleanly\":false", "\"exited_cleanly\":true")
        .replace("\"exited_cleanly\": false", "\"exited_cleanly\": true");
    let patched = regex_replace_exit_type(&patched);
    if patched != raw {
        let _ = fs::write(path, patched);
    }
}

fn regex_replace_exit_type(s: &str) -> String {
    // "exit_type":"Crashed" / "exit_type": "Crashed" → Normal
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("\"exit_type\"") {
        out.push_str(&rest[..i]);
        let after = &rest[i + "\"exit_type\"".len()..];
        let trimmed = after.trim_start();
        if let Some(colon) = trimmed.strip_prefix(':') {
            let v = colon.trim_start();
            if let Some(rest_v) = v.strip_prefix('"') {
                if let Some(end) = rest_v.find('"') {
                    out.push_str("\"exit_type\": \"Normal\"");
                    rest = &rest_v[end + 1..];
                    continue;
                }
            }
        }
        out.push_str("\"exit_type\"");
        rest = after;
    }
    out.push_str(rest);
    out
}

fn pid_path() -> PathBuf {
    PathBuf::from("/run/bia/chrome.pid")
}

fn log_path() -> PathBuf {
    let files = std::env::var("BIA_FILES").unwrap_or_else(|_| "/home/bia/files".into());
    PathBuf::from(files)
        .join("state")
        .join("chrome")
        .join("chrome.log")
}

fn remember(pid: u32) -> Result<(), String> {
    if let Some(d) = pid_path().parent() {
        let _ = fs::create_dir_all(d);
    }
    let mut f = fs::File::create(pid_path()).map_err(|e| e.to_string())?;
    write!(f, "{pid}").map_err(|e| e.to_string())
}

fn signal(pid: u32, sig: i32) {
    unsafe { libc::kill(pid as i32, sig) };
}

fn chrome_pids(bin: &Path) -> Vec<u32> {
    let name = bin.file_name().and_then(|s| s.to_str()).unwrap_or("chrome");
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return out;
    };
    for ent in entries.flatten() {
        let pid: u32 = match ent.file_name().to_string_lossy().parse() {
            Ok(n) => n,
            Err(_) => continue,
        };
        let cmd = fs::read(ent.path().join("cmdline")).unwrap_or_default();
        let text = String::from_utf8_lossy(&cmd);
        // Chromium rewrites its title, arguments and all, into one string
        let exe = text.split(['\0', ' ']).next().unwrap_or("");
        if exe.ends_with(name)
            || exe.ends_with("/chrome")
            || exe.contains("/opt/google/chrome/")
            || exe.contains("google-chrome")
        {
            out.push(pid);
        }
    }
    out
}
