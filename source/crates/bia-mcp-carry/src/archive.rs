//! Fold this machine's choices into a gzip tar. Unfold applies that archive on any architecture.
use bia_mcp::Ctx;
use serde_json::{json, Value};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const HOME: &str = "/home/bia";

const STATE_SKIP: &[&str] = &["boot_notice", "last_exit", "screen", "chrome", "dl", "hitl"];
const MCP_ARCHS: &[&str] = &["aarch64", "x86_64"];
/// Fold + markers for OS update/rescue/morph — outside /home/bia so the OS copy never rewrites it.
const UPDATE_DIR: &str = "/bia-update";
const CHROME_SKIP: &[&str] = &[
    "Cache",
    "Code Cache",
    "GPUCache",
    "ShaderCache",
    "GrShaderCache",
    "Crash Reports",
    "BrowserMetrics",
    "Safe Browsing",
    "optimization_guide_hint_cache",
    "optimization_guide_model_store",
    "GraphiteDawnCache",
];

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Restore,
    Land,
    /// Same machine after its OS was replaced by a newer image. Keeps identity, skips mcp.json.
    Update,
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Where the uncompressed copy of a fold/unfold lives: next to the archive (same disk,
/// e.g. /bia-update), or /var/tmp when the archive sits inside the home being folded.
/// Never /tmp: on Debian it is RAM, and the copy can be as large as the model.
fn scratch_dir(near: &Path, home: &Path, tag: &str) -> PathBuf {
    let name = format!(".bia-carry-{tag}-{}", std::process::id());
    if near.as_os_str().is_empty() || near.starts_with(home) {
        Path::new("/var/tmp").join(name)
    } else {
        near.join(name)
    }
}

fn files_root() -> PathBuf {
    PathBuf::from(std::env::var("BIA_FILES").unwrap_or_else(|_| format!("{HOME}/files")))
}

/// Fold and unfold read and write all of /home/bia, /etc and dpkg, root's 0600 files too;
/// as another user tar would leave those out without a word.
fn require_root(what: &str) -> Result<(), String> {
    if unsafe { libc::geteuid() } == 0 {
        Ok(())
    } else {
        Err(format!("{what} must run as root: another user cannot read every file under /home/bia. As user bia (schedules by default) run it with sudo."))
    }
}

fn rel_ok(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !path.is_absolute()
        && path.components().all(|c| matches!(c, Component::Normal(_)))
}

pub fn fold(
    ctx: &Ctx,
    path: Option<&str>,
    force: bool,
    include_backups: bool,
) -> Result<String, String> {
    let dest = match path.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => under_files(Path::new(p))?,
        None => {
            let secs = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            under_files(Path::new(&format!("carry/fold-{secs}.tar.gz")))?
        }
    };
    if !include_backups {
        refuse_old_backups(Path::new("/"), Some(&dest), "carry_fold")?;
    }
    let packed = fold_shared(
        ctx,
        Path::new("/"),
        &dest,
        force,
        true,
        Some("carry_fold"),
        false,
    )?;
    ctx.log(format!("fold: {}", packed.path.display()));
    Ok(format!(
        "{}\n{} bytes gzip, {} bytes when unfolded\nThe archive holds /home/bia, including keys, passwords, and sessions.",
        packed.path.display(),
        packed.gzip_len,
        packed.unpacked
    ))
}

/// Earlier fold archives under /home/bia/files (carry/*.tar.gz, any *.unfold-<bytes>.tar.gz),
/// biggest first: a new fold would pack each of them again.
pub fn old_backups(base: &Path, dest: Option<&Path>) -> Vec<(PathBuf, u64)> {
    let files = base.join("home/bia/files");
    let carry = files.join("carry");
    let mut out = vec![];
    let mut stack = vec![files.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(m) = fs::symlink_metadata(&p) else {
                continue;
            };
            if m.is_dir() {
                stack.push(p);
                continue;
            }
            if !m.is_file() || dest.is_some_and(|d| same_file(&p, d)) {
                continue;
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if (p.starts_with(&carry) && name.ends_with(".tar.gz")) || unfolded_size(&p).is_some() {
                out.push((p, m.len()));
            }
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1));
    out
}

/// A fold refuses while older backups sit inside what it packs: the model asks the owner
/// (or follows its rules) to delete them, or folds them in with include_backups=true.
pub fn refuse_old_backups(base: &Path, dest: Option<&Path>, tool: &str) -> Result<(), String> {
    refuse_old_backups_as(
        base,
        dest,
        &format!("call {tool} again"),
        &format!("call {tool} with include_backups=true"),
    )
}

/// `refuse_old_backups` worded for another caller: `again` is how to start it again,
/// `include` how to pack the backups in as well (e.g. "type /update backups").
pub fn refuse_old_backups_as(
    base: &Path,
    dest: Option<&Path>,
    again: &str,
    include: &str,
) -> Result<(), String> {
    let tool = again;
    let old = old_backups(base, dest);
    if old.is_empty() {
        return Ok(());
    }
    let total: u64 = old.iter().map(|(_, n)| n).sum();
    let home = base.join("home/bia");
    let list = old
        .iter()
        .take(10)
        .map(|(p, n)| {
            format!(
                "  {} ({})",
                p.strip_prefix(&home).unwrap_or(p).display(),
                crate::fly::human_bytes(*n)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let more = if old.len() > 10 {
        format!("\n  … and {} more", old.len() - 10)
    } else {
        String::new()
    };
    Err(format!(
        "not started: /home/bia/files holds {} earlier backup(s), {} in all, and they would be packed into this archive too:\n{list}{more}\n\
         Ask the owner whether to delete them (copies kept elsewhere, such as a cloud drive, make them safe to remove), or do what your rules say about old backups. \
         Delete the ones that may go (rm), then {tool}; or {include} to pack them in as well.",
        old.len(),
        crate::fly::human_bytes(total)
    ))
}

/// The nightly fold: one archive outside /home/bia, so a command that damages the home leaves
/// it whole. An OS update keeps the folder (rescue/rescue, android/android-apply exclude it).
const DAILY_DIR: &str = "/bia-archive";
/// Left free next to it, for work and the next system update.
const DAILY_RESERVE: u64 = 8 << 30;

/// What the daily archive holds: not what can be downloaded or made again (local models,
/// caches), nor earlier backups. Unfolding adds files and deletes none, so nothing is lost.
fn daily_keeps(rel: &str) -> bool {
    let rel = rel.strip_prefix("home/bia/").unwrap_or(rel);
    let chrome = rel.starts_with(".config/bia-chrome/");
    !(rel.ends_with(".gguf")
        || rel.starts_with(".cache/")
        || rel.starts_with("files/tmp/")
        || (rel.starts_with("files/carry/") && rel.ends_with(".tar.gz"))
        || unfolded_size(Path::new(rel)).is_some()
        || (chrome && rel.split('/').any(|c| CHROME_SKIP.contains(&c))))
}

/// The parts of the home that hold files: MCPs/<name>, files/<folder>, else the first name.
fn daily_parts(m: &Members, base: &Path) -> std::collections::BTreeSet<String> {
    let mut out = std::collections::BTreeSet::new();
    for p in &m.list {
        let Ok(rel) = p.strip_prefix("home/bia") else {
            continue;
        };
        let names: Vec<_> = rel.iter().map(|n| n.to_string_lossy()).collect();
        let part = match names.as_slice() {
            [] => continue,
            [top, name, _, ..] if top == "MCPs" || top == "files" => format!("{top}/{name}"),
            [top, _] if top == "MCPs" || top == "files" => continue,
            [top, ..] => top.to_string(),
        };
        if !out.contains(&part) && !base.join(p).is_dir() {
            out.insert(part);
        }
    }
    out
}

fn daily_archive(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.starts_with("daily.") && unfolded_size(p).is_some()
        })
}

pub fn fold_daily(ctx: &Ctx, replace: bool) -> Result<String, String> {
    fold_daily_at(
        ctx,
        Path::new("/"),
        Path::new(DAILY_DIR),
        DAILY_RESERVE,
        replace,
    )
}

fn fold_daily_at(
    ctx: &Ctx,
    base: &Path,
    dir: &Path,
    reserve: u64,
    replace: bool,
) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    require_root("fold")?;
    let mode = |p: &Path, m: u32| {
        fs::set_permissions(p, fs::Permissions::from_mode(m))
            .map_err(|e| format!("{}: {e}", p.display()))
    };
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    mode(dir, 0o700)?;
    let old = daily_archive(dir);
    let mut now = Members::default();
    now.walk(base, Path::new("home/bia"), None, &daily_keeps)?;
    let parts = daily_parts(&now, base);
    let index = dir.join("daily.json");
    // A fold made after an accident must not replace the one from before it.
    if let (Some(old), false) = (&old, replace) {
        let was: Value = fs::read(&index)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let gone: Vec<&str> = was["parts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .filter(|p| !parts.contains(*p))
            .collect();
        let files = was["files"].as_u64().unwrap_or(0);
        if !gone.is_empty() || now.files < files / 2 {
            return Err(format!(
                "not replaced yet, you decide: since {} was made, /home/bia lost {}(files: {files} then, {} now). \
                 Look at what is gone and why (your memory, notes, recent work). \
                 Fine to lose (you or root removed, moved or renamed it): call carry_fold with daily=true and replace=true, and the new archive takes its place. \
                 Not meant, or you cannot tell: keep the archive, take back what is missing (sudo tar -xzf {} -C <an empty folder> home/bia/<path>, then copy it to its place), tell root what happened, then fold again.",
                old.display(),
                if gone.is_empty() { "many files ".into() } else { format!("{} ", gone.join(", ")) },
                now.files,
                old.display()
            ));
        }
    }
    let free = free_bytes(dir)?;
    if free < now.bytes + reserve {
        return Err(format!(
            "no daily archive today: it needs up to {} and {} must stay free, there is {}. {}Do not delete anything of root's for it; tell root once that the disk is too full for a daily backup.",
            crate::fly::human_bytes(now.bytes),
            crate::fly::human_bytes(reserve),
            crate::fly::human_bytes(free),
            match &old {
                Some(p) => format!("The last one stays: {}. ", p.display()),
                None => String::new(),
            }
        ));
    }
    // Written under another name first: until the new one is whole, the old one stays.
    let new = dir.join("new.tar.gz");
    let packed = match fold_shared(ctx, base, &new, true, false, None, true) {
        Ok(p) => p,
        Err(e) => {
            let _ = fs::remove_file(&new);
            return Err(e);
        }
    };
    mode(&new, 0o600)?;
    let dest = named_with_unfolded(&dir.join("daily.tar.gz"), packed.unpacked);
    fs::rename(&new, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    if let Some(old) = old.filter(|p| *p != dest) {
        let _ = fs::remove_file(old);
    }
    let _ = fs::write(
        &index,
        json!({"files": now.files, "parts": parts}).to_string(),
    );
    ctx.log(format!("fold: daily archive {}", dest.display()));
    Ok(format!(
        "{}\n{} gzip, {} files. It replaced the last one; without local models (.gguf), caches, earlier backups and Docker. It holds passwords: root only.",
        dest.display(),
        crate::fly::human_bytes(packed.gzip_len),
        now.files
    ))
}

/// Write an archive at an absolute path (used when flying; the file is not a user backup).
pub fn fold_into(ctx: &Ctx, dest: &Path) -> Result<u64, String> {
    Ok(fold_shared(ctx, Path::new("/"), dest, false, false, None, false)?.gzip_len)
}

pub fn unfold(ctx: &Ctx, path: &str, mode: Mode, force: bool) -> Result<String, String> {
    let src = match daily_archive(Path::new(DAILY_DIR)) {
        Some(d) if path.trim() == "daily" || Path::new(path.trim()) == d => d,
        _ => under_files(Path::new(path.trim()))?,
    };
    if !force {
        let Some(need) = unfolded_size(&src) else {
            return Err("this is an older backup, so the unpacked size is not in the file name and free space cannot be checked. It can still be unfolded. Ask the user to confirm, then call carry_unfold again with force=true only after they confirm.".into());
        };
        let home = Path::new(HOME);
        if !home.exists() {
            fs::create_dir_all(home).map_err(|e| e.to_string())?;
        }
        let near = src.parent().unwrap_or_else(|| Path::new("/var/tmp"));
        guard_space(
            "unfold",
            need,
            &scratch_dir(near, home, "out"),
            home,
            false,
            Some("carry_unfold"),
        )?;
    }
    unfold_file(ctx, &src, mode)
}

pub fn finish_update(ctx: &Ctx, tar: &Path, stash: &Path) -> Result<String, String> {
    unfold_inner(ctx, tar, Mode::Update, Some(stash))
}

pub fn unfold_file(ctx: &Ctx, src: &Path, mode: Mode) -> Result<String, String> {
    unfold_inner(ctx, src, mode, None)
}

fn unfold_inner(ctx: &Ctx, src: &Path, mode: Mode, stash: Option<&Path>) -> Result<String, String> {
    require_root("unfold")?;
    let len = fs::metadata(src)
        .map(|m| m.len())
        .map_err(|e| format!("{}: {e}", src.display()))?;
    ctx.log(format!("unfold: reading {} ({} bytes)", src.display(), len));
    let near = src.parent().unwrap_or_else(|| Path::new("/var/tmp"));
    let stage = Scratch(scratch_dir(near, Path::new(HOME), "out"));
    let _ = fs::remove_dir_all(&stage.0);
    fs::create_dir_all(&stage.0).map_err(|e| e.to_string())?;
    tar_extract(src, &stage.0)?;
    let manifest: Value = {
        let p = stage.0.join("manifest.json");
        let bytes = fs::read(&p).map_err(|e| format!("manifest.json: {e}"))?;
        serde_json::from_slice(&bytes).map_err(|e| format!("manifest.json: {e}"))?
    };
    if manifest.get("format").and_then(|v| v.as_str()) != Some("bia-carry") {
        return Err("not a carry archive".into());
    }
    let packages = manifest_packages(&manifest);
    ctx.log(format!(
        "unfold: {} manually installed packages",
        packages.len()
    ));
    let custom = manifest_custom(&manifest);
    let custom_set: std::collections::HashSet<String> = custom.iter().cloned().collect();
    let image = image_files_at(Path::new("/")).unwrap_or_default();
    if mode == Mode::Update {
        let etc = stage.0.join("etc");
        if etc.is_dir() {
            apply_etc(&etc, Mode::Update, &custom_set)?;
            ctx.log("unfold: restored this machine's network before installing packages");
            let _ = Command::new("ifup").args(["-a"]).status();
        }
    }
    // Links from system paths into the home (apt sources, a site's config, data folders)
    // go back before packages install: apt needs its own sources to find them.
    let links = manifest_links(&manifest);
    // Users and groups first: packages then find theirs with the ids their data has.
    restore_accounts(ctx, &manifest);
    let lost_links = restore_links(ctx, &links, &stage.0, Path::new("/"));
    // The owner's apt sources and keys too: without them apt cannot find their packages.
    let mut not_kept = apply_custom(
        ctx,
        &stage.0,
        Path::new("/"),
        &custom,
        &image,
        mode,
        &|rel| custom_before_apt(rel),
    );
    let debs_dir = {
        let staged = stage.0.join(crate::debs::STORE_REL);
        if staged.is_dir() {
            staged
        } else {
            Path::new("/").join(crate::debs::STORE_REL)
        }
    };
    let mut apt_problems = Vec::new();
    let failed_names = apt_install(ctx, &packages, &debs_dir, &mut apt_problems);
    let failed: Vec<String> = failed_names
        .iter()
        .map(|n| {
            packages
                .iter()
                .find(|p| &p.name == n)
                .map(pkg_label)
                .unwrap_or_else(|| n.clone())
        })
        .collect();
    ctx.log("unfold: copying files");
    apply_tree(ctx, &stage.0, mode, &custom_set)?;
    // after the packages: the owner's version of a package's config wins over the fresh one
    not_kept.extend(apply_custom(
        ctx,
        &stage.0,
        Path::new("/"),
        &custom,
        &image,
        mode,
        &|rel| !custom_before_apt(rel),
    ));
    for rel in manifest_left_out(&manifest) {
        if !not_kept.contains(&rel) {
            not_kept.push(rel);
        }
    }
    if mode == Mode::Update {
        if let Some(dir) = stash {
            restore_stashed_mcps(ctx, dir)?;
        }
    }
    let host = rewrite_native_host();
    ctx.log(&host);
    // Every file in the home keeps the owner and mode it was folded with (a database's
    // folder is its service's); what the archive does not have (the image's own files) is
    // bia's. Nothing chowns them later (sys.rs leaves owners alone after a home's first boot). The ids mean the same here: the accounts were
    // merged above. An archive without accounts, or from a machine where bia had another
    // id, gives the home to bia as before, except what system paths link to.
    let kept: Vec<PathBuf> = links.iter().map(|(_, target)| target.clone()).collect();
    let staged_home = stage.0.join("home/bia");
    match same_bia(&manifest, Path::new("/")) {
        Some(bia) if staged_home.is_dir() => {
            // moved out of the extracted archive whole (restore_link): already right
            let moved: Vec<PathBuf> = kept
                .iter()
                .filter(|t| {
                    t.strip_prefix("/")
                        .is_ok_and(|rel| fs::symlink_metadata(stage.0.join(rel)).is_err())
                })
                .cloned()
                .collect();
            settle_owners(&staged_home, Path::new(HOME), bia, &moved);
        }
        _ => {
            for target in &kept {
                restore_owners(&stage.0, target, Path::new("/"));
            }
            chown_home(Path::new(HOME), &kept);
        }
    }
    // Docker after the packages (docker itself) and the home (bind mounts, compose files)
    let docker_line = crate::docker::import(
        ctx,
        &stage.0.join(crate::docker::DIR),
        &crate::docker::keep_dir(&files_root()),
    );
    let mut missing_bins = Vec::new();
    if mode != Mode::Update {
        let staged = stage.0.join("mcps");
        let live = PathBuf::from(format!("{HOME}/MCPs"));
        for miss in copy_arch_bins(&staged, &live) {
            ctx.log(format!("unfold: {miss}"));
            missing_bins.push(miss);
        }
    }
    for gap in missing_mcp_bins(&PathBuf::from(format!("{HOME}/MCPs"))) {
        ctx.log(&gap);
        if !missing_bins.iter().any(|s| s == &gap) {
            missing_bins.push(gap);
        }
    }
    let custom = if mode == Mode::Update {
        fs::read_to_string(Path::new(UPDATE_DIR).join("lead"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| s.contains("this boot restored"))
    } else {
        None
    };
    let base = custom.unwrap_or_else(|| match mode {
        Mode::Land => "this boot landed from another machine".into(),
        Mode::Restore => "this boot restored from a carry archive".into(),
        Mode::Update => "this boot restored this machine after updating from a newer image".into(),
    });
    let base = if mode == Mode::Update {
        format!("{base} (log: /bia-update/update.log)")
    } else {
        base
    };
    let mut notice = boot_notice(&base, &failed, &missing_bins);
    if let Some(line) = docker_line.filter(|l| !l.is_empty()) {
        notice.push_str(&line);
    }
    if !lost_links.is_empty() {
        notice.push_str(&format!(
            " Links into /home/bia that did not come back (what they pointed to was not in the archive, or the path is taken): {}.",
            lost_links.join(", ")
        ));
    }
    if !apt_problems.is_empty() {
        notice.push_str(&format!(
            " apt had trouble with repositories, so their packages may not have come back: {}. Fix that source's file or its Signed-By key, then run apt-get update and check that each repository shows up.",
            apt_problems.join("; ")
        ));
    }
    if !not_kept.is_empty() {
        for rel in &not_kept {
            ctx.log(format!(
                "unfold: not kept /{rel} (this system's own version is in place)"
            ));
        }
        notice.push_str(&not_kept_note(&not_kept));
    }
    ctx.log(&notice);
    let _ = std::fs::remove_file("/etc/bia-land-mode");
    // The extracted tree can be large and may sit in /bia-update; remove it while
    // nothing is racing the shutdown.
    drop(stage);
    if mode == Mode::Land {
        // The flown-in archive sits on the disk (/var/tmp), not in RAM.
        let _ = fs::remove_file(src);
        // the flyer's own wait for this landing came along in its fold
        crate::fly::back::forget_on_landing();
    }
    if mode == Mode::Update {
        // The agent is restored: drop the fold and the stash now (a delete after the
        // reboot is spawned races shutdown and left /bia-update behind), and turn
        // pending into done. bia-update removes the rest on the next boot.
        let dir = Path::new(UPDATE_DIR);
        let _ = fs::remove_file(src);
        if let Some(stash) = stash {
            let _ = fs::remove_dir_all(stash);
        }
        let _ = fs::rename(dir.join("pending"), dir.join("done"));
        ctx.log(
            "unfold: update finished; /bia-update (except update.log) is removed on the next boot",
        );
    }
    ctx.log("unfold: rebooting");
    reboot(&notice)?;
    Ok(notice)
}

pub fn fold_root(ctx: &Ctx, root: &Path, dest: &Path) -> Result<u64, String> {
    ctx.log(format!("fold: agent on {}", root.display()));
    Ok(fold_shared(ctx, root, dest, false, false, None, false)?.gzip_len)
}

struct Packed {
    path: PathBuf,
    gzip_len: u64,
    unpacked: u64,
}

fn fold_shared(
    ctx: &Ctx,
    base: &Path,
    dest: &Path,
    force: bool,
    stamp: bool,
    tool: Option<&str>,
    daily: bool,
) -> Result<Packed, String> {
    require_root("fold")?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let home = base.join("home/bia");
    let dest_dir = dest.parent().unwrap_or_else(|| Path::new("/"));
    // Not every night: it can rebuild a package for each one apt has no source for (minutes and
    // hundreds of MB in files/debs), and packages live outside the home the archive protects.
    if home.is_dir() && !daily {
        // Only the live system can ask apt which installed versions a repository has;
        // for another root (rescue folds the disk from the flash) keep what is there.
        let live = base == Path::new("/");
        let mut manual = manual_at(base);
        let mut from_repo = std::collections::HashMap::new();
        if live {
            attach_origins(&mut manual);
            let names: Vec<String> = crate::debs::list(&base.join(crate::debs::STORE_REL))
                .into_iter()
                .map(|d| d.name)
                .collect();
            if !names.is_empty() {
                if let Ok(out) = Command::new("apt-cache")
                    .arg("policy")
                    .args(&names)
                    .output()
                {
                    from_repo = origins_from_policy(&String::from_utf8_lossy(&out.stdout));
                }
            }
        }
        let custom: Vec<(String, String, String)> = manual
            .into_iter()
            .filter(|p| live && p.origin.is_empty())
            .map(|p| (p.name, p.version, p.arch))
            .collect();
        crate::debs::refresh(ctx, base, &custom, &from_repo);
    }
    ctx.log(format!("fold: listing {}", home.display()));
    let mut members = Members::default();
    if home.is_dir() {
        members.walk(base, Path::new("home/bia"), Some(dest), &|r| {
            !daily || daily_keeps(r)
        })?;
    }
    ctx.log("fold: listing /etc selections");
    etc_members(base, &mut members)?;
    let custom = custom_members(base, &mut members);
    ctx.log(format!(
        "fold: {} own system files outside the home, {} changed files of the image left out",
        custom.carried.len(),
        custom.left_out.len()
    ));
    for rel in &custom.carried {
        ctx.log(format!("fold:   own /{rel}"));
    }
    for rel in &custom.left_out {
        ctx.log(format!("fold:   left out /{rel}"));
    }
    ctx.log(format!(
        "fold: {} files, {} bytes",
        members.files, members.bytes
    ));
    // Docker lives under /var, which is never carried: its containers, images and volumes
    // go in as an export (crate::docker). Only the live system has a Docker to ask.
    let live = base == Path::new("/");
    // The daily archive leaves it out: containers would pause every night.
    let docker = live && !daily;
    let docker_need = if docker { crate::docker::estimate() } else { 0 };
    if docker_need > 0 {
        ctx.log(format!("fold: docker export about {docker_need} bytes"));
    }
    if !force && members.bytes + docker_need > 0 {
        // the Docker export is written out first, then compressed into the archive
        space_short(
            "fold",
            &dir_ready(dest_dir)?,
            members.bytes + 2 * docker_need,
            1,
            tool,
            "",
        )?;
    }
    // Only the manifest is written outside the archive; everything else streams from `base`.
    let meta = Scratch(scratch_dir(dest_dir, &home, "meta"));
    let _ = fs::remove_dir_all(&meta.0);
    fs::create_dir_all(&meta.0).map_err(|e| e.to_string())?;
    ctx.log("fold: recording packages and MCP binaries");
    let manifest_len = write_manifest(&meta.0.join("manifest.json"), base, &custom)?;
    let mut docker_bytes = 0;
    if docker {
        let dir = meta.0.join(crate::docker::DIR);
        match crate::docker::export(ctx, &dir) {
            Ok(Some(e)) => {
                docker_bytes = e.bytes;
                ctx.log(format!(
                    "fold: docker: {} containers, {} images, {} volumes, {} bytes",
                    e.containers, e.images, e.volumes, e.bytes
                ));
            }
            Ok(None) => {}
            Err(e) if force => {
                let _ = fs::remove_dir_all(&dir);
                ctx.log(format!("fold: docker left out ({e}); force was given"));
            }
            Err(e) => {
                return Err(format!(
                    "fold: Docker could not be exported ({e}), and without it the containers would be lost. Fix Docker, or ask the owner and fold with force=true to go without it."
                ))
            }
        }
    }
    let list = meta.0.join("members");
    members.write_list(&list)?;
    let unpacked = members.bytes + manifest_len + docker_bytes;
    ctx.log(format!(
        "fold: compressing {unpacked} bytes with {} into {}",
        gzip_program(),
        dest.display()
    ));
    tar_create(&meta.0, base, &list, dest)?;
    let path = if stamp {
        let named = named_with_unfolded(dest, unpacked);
        if named != dest {
            let _ = fs::remove_file(&named);
            fs::rename(dest, &named).map_err(|e| format!("{}: {e}", named.display()))?;
        }
        named
    } else {
        dest.to_path_buf()
    };
    let gzip_len = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    ctx.log(format!(
        "fold: done — {gzip_len} bytes gzip, {unpacked} bytes when unfolded → {}",
        path.display()
    ));
    Ok(Packed {
        path,
        gzip_len,
        unpacked,
    })
}

/// Archive members as paths relative to the folded root (`home/bia/…`, `etc/…`).
/// Directories are listed too, so tar runs with --no-recursion and empty folders survive.
#[derive(Default)]
struct Members {
    list: Vec<PathBuf>,
    files: u64,
    bytes: u64,
}

impl Members {
    /// Add `rel` (a directory under `base`) and everything below it. `keep` sees the
    /// root-relative path of each regular file; `exclude` (the archive itself) is skipped.
    fn walk(
        &mut self,
        base: &Path,
        rel: &Path,
        exclude: Option<&Path>,
        keep: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        self.list.push(rel.to_path_buf());
        let mut stack = vec![rel.to_path_buf()];
        while let Some(cur) = stack.pop() {
            let dir = base.join(&cur);
            let rd = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            for ent in rd {
                let ent = ent.map_err(|e| e.to_string())?;
                let name = ent.file_name();
                if !rel_ok(Path::new(&name)) {
                    continue;
                }
                let from = ent.path();
                if exclude.is_some_and(|p| same_file(&from, p)) {
                    continue;
                }
                let r = cur.join(&name);
                let meta = fs::symlink_metadata(&from).map_err(|e| e.to_string())?;
                if meta.is_dir() {
                    self.list.push(r.clone());
                    stack.push(r);
                } else if meta.file_type().is_symlink() {
                    self.list.push(r);
                } else if meta.is_file() && keep(&r.to_string_lossy()) {
                    self.files += 1;
                    self.bytes += meta.len();
                    self.list.push(r);
                }
            }
        }
        Ok(())
    }

    fn file(&mut self, base: &Path, rel: &str) {
        if let Ok(m) = fs::metadata(base.join(rel)) {
            self.files += 1;
            self.bytes += m.len();
            self.list.push(PathBuf::from(rel));
        }
    }

    fn write_list(&self, path: &Path) -> Result<(), String> {
        use std::os::unix::ffi::OsStrExt;
        let mut buf = Vec::new();
        for p in &self.list {
            buf.extend_from_slice(p.as_os_str().as_bytes());
            buf.push(0);
        }
        fs::write(path, buf).map_err(|e| format!("{}: {e}", path.display()))
    }
}

fn write_manifest(path: &Path, base: &Path, custom: &Custom) -> Result<u64, String> {
    let mcps = base.join("home/bia/MCPs");
    let manifest = json!({
        "format": "bia-carry",
        "version": 1,
        "source_arch": arch_at(base),
        "debian": debian_codename_at(base),
        "packages": package_records_at(base),
        "links": links_at(base).iter().map(|(p, t)| json!({"path": p, "target": t})).collect::<Vec<_>>(),
        "accounts": accounts_at(base),
        "custom": custom.carried,
        "left_out": custom.left_out,
        "mcp_bins": mcp_bins_at(&mcps),
    });
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(bytes.len() as u64)
}
/// Where a symlink into the home is looked for at a fold, and how many levels down.
/// Nothing outside /home/bia (and the /etc selections) survives an update, a restore or a
/// move, so what must survive is kept in the home and linked from its system path; these
/// links are recorded in the manifest and made again at unfold.
const LINK_ROOTS: &[(&str, usize)] = &[
    ("etc", 6),
    ("usr/local", 6),
    ("var/lib", 2),
    ("var/www", 3),
    ("opt", 3),
    ("srv", 3),
    ("root", 2),
];

/// `/home/bia/…` with nothing but plain names below it.
fn home_target(target: &Path) -> bool {
    target.strip_prefix(HOME).is_ok_and(|rest| rel_ok(rest))
}

fn link_path_ok(rel: &Path) -> bool {
    rel_ok(rel)
        && LINK_ROOTS
            .iter()
            .any(|(root, _)| rel.starts_with(root) && rel != Path::new(root))
}

/// Symlinks under `LINK_ROOTS` that point into /home/bia: (path relative to the root, target).
fn links_at(base: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (root, depth) in LINK_ROOTS {
        let mut stack = vec![(PathBuf::from(root), 0usize)];
        while let Some((cur, level)) = stack.pop() {
            let Ok(rd) = fs::read_dir(base.join(&cur)) else {
                continue;
            };
            for ent in rd.flatten() {
                let Ok(ft) = ent.file_type() else { continue };
                let rel = cur.join(ent.file_name());
                if ft.is_symlink() {
                    let Ok(target) = fs::read_link(ent.path()) else {
                        continue;
                    };
                    if home_target(&target) && link_path_ok(&rel) {
                        out.push((
                            rel.to_string_lossy().into_owned(),
                            target.to_string_lossy().into_owned(),
                        ));
                    }
                } else if ft.is_dir() && level + 1 < *depth {
                    stack.push((rel, level + 1));
                }
            }
        }
    }
    out.sort();
    out
}

fn manifest_links(manifest: &Value) -> Vec<(PathBuf, PathBuf)> {
    let Some(items) = manifest.get("links").and_then(|v| v.as_array()) else {
        return vec![];
    };
    items
        .iter()
        .filter_map(|item| {
            let path = PathBuf::from(item.get("path")?.as_str()?);
            let target = PathBuf::from(item.get("target")?.as_str()?);
            (link_path_ok(&path) && home_target(&target)).then_some((path, target))
        })
        .collect()
}

/// Make the folded machine's links into the home again under `root`, each with what it
/// points to (taken from the extracted archive in `stage` when the home is not restored
/// yet). A folder the image has at the link's place gives its files to the target first
/// (the target's own win). One link that fails is logged; the unfold goes on.
fn restore_links(
    ctx: &Ctx,
    links: &[(PathBuf, PathBuf)],
    stage: &Path,
    root: &Path,
) -> Vec<String> {
    let mut failed = Vec::new();
    for (rel, target) in links {
        match restore_link(ctx, rel, target, stage, root) {
            Ok(()) => ctx.log(format!(
                "unfold: link /{} -> {}",
                rel.display(),
                target.display()
            )),
            Err(e) => {
                ctx.log(format!(
                    "unfold: link /{} -> {} not restored: {e}",
                    rel.display(),
                    target.display()
                ));
                failed.push(format!("/{}", rel.display()));
            }
        }
    }
    failed
}

fn restore_link(
    ctx: &Ctx,
    rel: &Path,
    target: &Path,
    stage: &Path,
    root: &Path,
) -> Result<(), String> {
    let inside = target.strip_prefix("/").map_err(|e| e.to_string())?;
    let live = root.join(inside);
    if fs::symlink_metadata(&live).is_err() {
        let staged = stage.join(inside);
        let meta = fs::symlink_metadata(&staged)
            .map_err(|_| "what it points to is not in the archive".to_string())?;
        if let Some(parent) = live.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        // The kept .debs are read from the extracted archive right after this: never move them out.
        let holds_debs = stage.join(crate::debs::STORE_REL).starts_with(&staged);
        if holds_debs || fs::rename(&staged, &live).is_err() {
            if meta.is_dir() {
                copy_any(ctx, "unfold", &staged, &live, None, 0)?;
            } else if meta.is_file() {
                copy_file(Some(ctx), &staged, &live)?;
            } else {
                return Err("what it points to is neither a file nor a folder".into());
            }
        }
    }
    let at = root.join(rel);
    if let Some(parent) = at.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    if let Ok(meta) = fs::symlink_metadata(&at) {
        if meta.is_dir() {
            if !live.is_dir() {
                return Err("a folder is there and the link points to a file".into());
            }
            copy_tree_skip_existing(Some(ctx), &at, &live)?;
            fs::remove_dir_all(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        } else {
            fs::remove_file(&at).map_err(|e| format!("{}: {e}", at.display()))?;
        }
    }
    std::os::unix::fs::symlink(target, &at).map_err(|e| format!("{}: {e}", at.display()))
}

/// Give the home to bia, except what system paths link to (`keep`, absolute).
fn chown_home(home: &Path, keep: &[PathBuf]) {
    let keep: Vec<&PathBuf> = keep
        .iter()
        .filter(|t| t.starts_with(home) && t.as_path() != home && fs::symlink_metadata(t).is_ok())
        .collect();
    if keep.is_empty() {
        let _ = Command::new("chown")
            .args(["-R", "bia:bia"])
            .arg(home)
            .status();
        return;
    }
    let mut cmd = Command::new("find");
    cmd.arg(home).arg("(");
    for (i, t) in keep.iter().enumerate() {
        if i > 0 {
            cmd.arg("-o");
        }
        cmd.arg("-path").arg(t);
    }
    cmd.args([
        ")", "-prune", "-o", "-exec", "chown", "-h", "bia:bia", "{}", "+",
    ]);
    let _ = cmd.status();
}

/// bia's (uid, gid) on this system, when the folded machine had the same.
fn same_bia(manifest: &Value, root: &Path) -> Option<(u32, u32)> {
    let ids = |passwd: &str| -> Option<(u32, u32)> {
        let line = passwd.lines().find(|l| l.starts_with("bia:"))?;
        let mut it = line.split(':').skip(2);
        Some((it.next()?.parse().ok()?, it.next()?.parse().ok()?))
    };
    let old = ids(manifest.get("accounts")?.get("passwd")?.as_str()?)?;
    let now = ids(&fs::read_to_string(root.join("etc/passwd")).ok()?)?;
    (old == now).then_some(now)
}

/// Owners and modes under `home` as the extracted archive (`staged`) has them; a path the
/// archive lacks becomes bia's. `skip` (absolute, under `home`) is left untouched.
fn settle_owners(staged: &Path, home: &Path, bia: (u32, u32), skip: &[PathBuf]) {
    use std::os::unix::fs::{lchown, MetadataExt, PermissionsExt};
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let live = home.join(&rel);
        if skip.iter().any(|s| s == &live) {
            continue;
        }
        let Ok(now) = fs::symlink_metadata(&live) else {
            continue;
        };
        match fs::symlink_metadata(staged.join(&rel)) {
            Ok(old) => {
                let _ = lchown(&live, Some(old.uid()), Some(old.gid()));
                let same_kind = (old.is_dir() && now.is_dir()) || (old.is_file() && now.is_file());
                if same_kind {
                    let _ =
                        fs::set_permissions(&live, fs::Permissions::from_mode(old.mode() & 0o7777));
                }
            }
            Err(_) => {
                let _ = lchown(&live, Some(bia.0), Some(bia.1));
            }
        }
        if now.is_dir() {
            if let Ok(rd) = fs::read_dir(&live) {
                for ent in rd.flatten() {
                    stack.push(rel.join(ent.file_name()));
                }
            }
        }
    }
}

/// Owners and modes of `target` (`/home/bia/…`) and everything below, as the archive has them.
fn restore_owners(stage: &Path, target: &Path, root: &Path) {
    use std::os::unix::fs::{lchown, MetadataExt, PermissionsExt};
    let Ok(inside) = target.strip_prefix("/") else {
        return;
    };
    let mut stack = vec![PathBuf::from(inside)];
    while let Some(rel) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(stage.join(&rel)) else {
            continue;
        };
        let live = root.join(&rel);
        if fs::symlink_metadata(&live).is_err() {
            continue;
        }
        let _ = lchown(&live, Some(meta.uid()), Some(meta.gid()));
        if meta.file_type().is_symlink() {
            continue;
        }
        let _ = fs::set_permissions(&live, fs::Permissions::from_mode(meta.mode() & 0o7777));
        if meta.is_dir() {
            if let Ok(rd) = fs::read_dir(stage.join(&rel)) {
                for ent in rd.flatten() {
                    stack.push(rel.join(ent.file_name()));
                }
            }
        }
    }
}

/// The folded machine's users and groups (`passwd`, `group`, `shadow` as text). The files
/// themselves are never copied: a newer image may bring accounts of its own.
fn accounts_at(base: &Path) -> Value {
    let read = |name: &str| fs::read_to_string(base.join("etc").join(name)).unwrap_or_default();
    json!({"passwd": read("passwd"), "group": read("group"), "shadow": read("shadow")})
}

fn account_name_ok(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 32
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.-$".contains(c))
}

fn field_ok(v: &str) -> bool {
    !v.starts_with('-') && !v.chars().any(|c| c.is_control() || c == ':')
}

/// The commands that bring the old machine's accounts to this one: groups and users this
/// system lacks (same ids while they are free), the old memberships, and the passwords of
/// root and of people (uid 1000 and up) where one was set.
fn accounts_plan(old: (&str, &str, &str), new: (&str, &str, &str)) -> Vec<Vec<String>> {
    use std::collections::{HashMap, HashSet};
    let rows = |text: &str| -> Vec<Vec<String>> {
        text.lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .map(|l| l.split(':').map(str::to_string).collect())
            .collect()
    };
    let hashes = |text: &str| -> HashMap<String, String> {
        rows(text)
            .into_iter()
            .filter(|r| r.len() >= 2)
            .map(|r| (r[0].clone(), r[1].clone()))
            .collect()
    };
    let (old_users, old_groups, old_hash) = (rows(old.0), rows(old.1), hashes(old.2));
    let (new_users, new_groups, new_hash) = (rows(new.0), rows(new.1), hashes(new.2));
    let mut users: HashSet<String> = new_users.iter().map(|r| r[0].clone()).collect();
    let mut uids: HashSet<String> = new_users
        .iter()
        .filter(|r| r.len() >= 3)
        .map(|r| r[2].clone())
        .collect();
    let mut groups: HashSet<String> = new_groups.iter().map(|r| r[0].clone()).collect();
    let mut gids: HashSet<String> = new_groups
        .iter()
        .filter(|r| r.len() >= 3)
        .map(|r| r[2].clone())
        .collect();
    let system = |id: &str| id.parse::<u32>().is_ok_and(|n| n < 1000);
    let real = |h: Option<&String>| h.filter(|h| h.starts_with('$') && field_ok(h)).cloned();
    let s = |v: &str| v.to_string();
    let mut plan = Vec::new();
    for g in old_groups.iter().filter(|g| g.len() >= 3) {
        let (name, gid) = (&g[0], &g[2]);
        if groups.contains(name) || !account_name_ok(name) || gid.parse::<u32>().is_err() {
            continue;
        }
        let mut cmd = vec![s("groupadd")];
        if system(gid) {
            cmd.push(s("-r"));
        }
        if !gids.contains(gid) {
            cmd.extend([s("-g"), gid.clone()]);
            gids.insert(gid.clone());
        }
        cmd.push(name.clone());
        groups.insert(name.clone());
        plan.push(cmd);
    }
    for u in old_users.iter().filter(|u| u.len() >= 7) {
        let (name, uid, gid, gecos, home, shell) = (&u[0], &u[2], &u[3], &u[4], &u[5], &u[6]);
        if users.contains(name) || !account_name_ok(name) || uid.parse::<u32>().is_err() {
            continue;
        }
        if !home.starts_with('/') || !field_ok(home) || !shell.starts_with('/') || !field_ok(shell)
        {
            continue;
        }
        let mut cmd = vec![s("useradd"), s("-M")];
        if system(uid) {
            cmd.push(s("-r"));
        }
        if !uids.contains(uid) {
            cmd.extend([s("-u"), uid.clone()]);
            uids.insert(uid.clone());
        }
        // its group by the old name (made above when it was missing)
        if let Some(g) = old_groups
            .iter()
            .find(|g| g.len() >= 3 && &g[2] == gid && groups.contains(&g[0]))
        {
            cmd.extend([s("-g"), g[0].clone()]);
        }
        cmd.extend([s("-d"), home.clone(), s("-s"), shell.clone()]);
        if !gecos.is_empty() && field_ok(gecos) {
            cmd.extend([s("-c"), gecos.clone()]);
        }
        cmd.push(name.clone());
        plan.push(cmd);
        users.insert(name.clone());
        if let Some(h) = real(old_hash.get(name)) {
            plan.push(vec![s("usermod"), s("-p"), h, name.clone()]);
        }
    }
    for g in old_groups
        .iter()
        .filter(|g| g.len() >= 4 && groups.contains(&g[0]))
    {
        let now: Vec<&str> = new_groups
            .iter()
            .find(|n| n[0] == g[0])
            .and_then(|n| n.get(3))
            .map(|m| m.split(',').collect())
            .unwrap_or_default();
        for member in g[3].split(',').filter(|m| !m.is_empty()) {
            if users.contains(member)
                && !now.contains(&member)
                && account_name_ok(member)
                && account_name_ok(&g[0])
            {
                plan.push(vec![s("gpasswd"), s("-a"), s(member), g[0].clone()]);
            }
        }
    }
    for u in new_users.iter().filter(|u| u.len() >= 3) {
        let person = u[2] == "0"
            || u[2]
                .parse::<u32>()
                .is_ok_and(|n| (1000..65000).contains(&n));
        if let (true, Some(h)) = (person && account_name_ok(&u[0]), real(old_hash.get(&u[0]))) {
            if new_hash.get(&u[0]) != Some(&h) {
                plan.push(vec![s("usermod"), s("-p"), h, u[0].clone()]);
            }
        }
    }
    plan
}

fn restore_accounts(ctx: &Ctx, manifest: &Value) {
    let Some(acc) = manifest.get("accounts") else {
        return;
    };
    let old = |k: &str| {
        acc.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let new = accounts_at(Path::new("/"));
    let now = |k: &str| {
        new.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };
    let plan = accounts_plan(
        (&old("passwd"), &old("group"), &old("shadow")),
        (&now("passwd"), &now("group"), &now("shadow")),
    );
    for cmd in plan {
        // never a password hash in the log
        let shown = if cmd[0] == "usermod" {
            format!("usermod -p … {}", cmd[cmd.len() - 1])
        } else {
            cmd.join(" ")
        };
        let ok = Command::new(&cmd[0])
            .args(&cmd[1..])
            .status()
            .is_ok_and(|s| s.success());
        ctx.log(format!(
            "unfold: accounts: {shown}{}",
            if ok { "" } else { " (failed)" }
        ));
    }
}

/// The owner's own files outside the home: under these roots, everything that neither the
/// image has (`/etc/bia-image-files`, written when the image is built) nor a package owns,
/// plus a package's config file the owner changed, when the image does not have it.
/// usr/share/keyrings: a third-party repository's signing key (Google Chrome, Docker…) lives
/// there while its sources file is in /etc; carrying one without the other makes the whole
/// `apt-get update` fail, and with it the reinstall of every package after an update.
const CUSTOM_ROOTS: &[&str] = &["etc", "usr/local", "usr/share/keyrings", "opt", "srv"];
const CUSTOM_FILE_MAX: u64 = 256 << 20;
const CUSTOM_TOTAL_MAX: u64 = 2 << 30;
/// Without the image's list (an image older than 2.2.7) only these are told apart safely.
const CUSTOM_APT: &[&str] = &[
    "etc/apt/sources.list.d/",
    "etc/apt/keyrings/",
    "etc/apt/trusted.gpg.d/",
    "etc/apt/preferences.d/",
    "etc/apt/auth.conf.d/",
    "usr/share/keyrings/",
];

#[derive(Default)]
struct Custom {
    carried: Vec<String>,
    /// Files of the image the owner changed, and own files too large to carry.
    left_out: Vec<String>,
}

/// Made by the system or a package for this machine, or carried by its own rule: never
/// one of the owner's files.
fn custom_denied(rel: &str) -> bool {
    const EXACT: &[&str] = &[
        "etc/passwd",
        "etc/passwd-",
        "etc/group",
        "etc/group-",
        "etc/shadow",
        "etc/shadow-",
        "etc/gshadow",
        "etc/gshadow-",
        "etc/subuid",
        "etc/subuid-",
        "etc/subgid",
        "etc/subgid-",
        "etc/fstab",
        "etc/mtab",
        "etc/resolv.conf",
        "etc/adjtime",
        "etc/ld.so.cache",
        "etc/.pwd.lock",
        "etc/.updated",
        "etc/hostname",
        "etc/hosts",
        "etc/machine-id",
        "etc/timezone",
        "etc/localtime",
        "etc/ca-certificates.conf",
        "etc/udev/hwdb.bin",
        "etc/docker/key.json",
        "etc/wpa_supplicant.conf",
    ];
    const UNDER: &[&str] = &[
        "etc/bia",
        "etc/alternatives/",
        "etc/ssl/certs/",
        "etc/systemd/system/",
        "etc/network/",
        "etc/wpa_supplicant/",
        "etc/opt/chrome/",
        "etc/opt/google/chrome/",
        "etc/chromium/",
        "etc/ssh/ssh_host_",
        "etc/apparmor.d/cache",
        "etc/lvm/",
        "etc/cups/",
        "etc/.java/",
        "usr/local/lib/bia/",
        "usr/local/share/bia/",
    ];
    const ENDS: &[&str] = &[
        ".dpkg-old",
        ".dpkg-dist",
        ".dpkg-new",
        ".dpkg-tmp",
        ".ucf-old",
        ".ucf-dist",
        "~",
    ];
    let rc = rel
        .strip_prefix("etc/rc")
        .is_some_and(|r| r.len() > 3 && &r[1..4] == ".d/");
    rc || EXACT.contains(&rel)
        || UNDER.iter().any(|p| rel.starts_with(p))
        || ENDS.iter().any(|e| rel.ends_with(e))
}

/// Own system files that go back before `apt-get update`: third-party sources and the keys
/// they are signed with, so their packages can be installed again.
fn custom_before_apt(rel: &str) -> bool {
    rel.starts_with("etc/apt/") || rel.starts_with("usr/share/keyrings/")
}

fn custom_path_ok(rel: &str) -> bool {
    rel_ok(Path::new(rel))
        && CUSTOM_ROOTS
            .iter()
            .any(|r| rel.starts_with(&format!("{r}/")))
        && !custom_denied(rel)
}

/// `/etc/bia-image-files`: path -> sha256 (empty when the list has none for it).
fn image_files_at(base: &Path) -> Option<std::collections::HashMap<String, String>> {
    let text = fs::read_to_string(base.join("etc/bia-image-files")).ok()?;
    Some(
        text.lines()
            .filter_map(|l| l.split_once("  "))
            .map(|(sum, path)| {
                (
                    path.to_string(),
                    if sum == "-" {
                        String::new()
                    } else {
                        sum.to_string()
                    },
                )
            })
            .collect(),
    )
}

/// Paths under `CUSTOM_ROOTS` that installed packages own (root-relative).
fn package_files_at(base: &Path) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let Ok(rd) = fs::read_dir(base.join("var/lib/dpkg/info")) else {
        return out;
    };
    for ent in rd.flatten() {
        if ent.path().extension().is_none_or(|x| x != "list") {
            continue;
        }
        let Ok(text) = fs::read_to_string(ent.path()) else {
            continue;
        };
        for line in text.lines() {
            let rel = line.trim_start_matches('/');
            if CUSTOM_ROOTS
                .iter()
                .any(|r| rel.starts_with(&format!("{r}/")))
            {
                out.insert(rel.to_string());
            }
        }
    }
    out
}

/// dpkg's record of each config file as its package installed it: path -> md5.
fn conffile_sums(status: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let mut inside = false;
    for line in status.lines() {
        if line.starts_with("Conffiles:") {
            inside = true;
        } else if inside && line.starts_with(' ') {
            let mut it = line.split_whitespace();
            if let (Some(path), Some(sum)) = (it.next(), it.next()) {
                out.insert(path.trim_start_matches('/').to_string(), sum.to_string());
            }
        } else {
            inside = false;
        }
    }
    out
}

fn md5_of(path: &Path) -> Option<String> {
    let out = Command::new("md5sum").arg(path).output().ok()?;
    out.status.success().then(|| {
        String::from_utf8_lossy(&out.stdout)
            .split_whitespace()
            .next()
            .unwrap_or("")
            .to_string()
    })
}

fn sha256_of(path: &Path) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut f = File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Add the owner's own system files to the archive members.
fn custom_members(base: &Path, m: &mut Members) -> Custom {
    use std::os::unix::fs::MetadataExt;
    let mut out = Custom::default();
    let image = image_files_at(base);
    let owned = package_files_at(base);
    let conf =
        conffile_sums(&fs::read_to_string(base.join("var/lib/dpkg/status")).unwrap_or_default());
    let have: std::collections::HashSet<PathBuf> = m.list.iter().cloned().collect();
    let mut total = 0u64;
    for root in CUSTOM_ROOTS {
        let Ok(top) = fs::symlink_metadata(base.join(root)) else {
            continue;
        };
        if !top.is_dir() {
            continue;
        }
        let mut stack = vec![PathBuf::from(root)];
        while let Some(cur) = stack.pop() {
            let Ok(rd) = fs::read_dir(base.join(&cur)) else {
                continue;
            };
            let mut kids: Vec<_> = rd.flatten().collect();
            kids.sort_by_key(|e| e.file_name());
            for ent in kids {
                let rel_p = cur.join(ent.file_name());
                let rel = rel_p.to_string_lossy().into_owned();
                let Ok(meta) = fs::symlink_metadata(ent.path()) else {
                    continue;
                };
                if meta.is_dir() {
                    // another disk mounted there is not this system's
                    if meta.dev() == top.dev() && !custom_denied(&format!("{rel}/")) {
                        stack.push(rel_p);
                    }
                    continue;
                }
                let link = meta.file_type().is_symlink();
                if !(link || meta.is_file()) || !custom_path_ok(&rel) || have.contains(&rel_p) {
                    continue;
                }
                if link && fs::read_link(ent.path()).is_ok_and(|t| home_target(&t)) {
                    continue; // manifest `links`
                }
                match &image {
                    None => {
                        if !CUSTOM_APT.iter().any(|p| rel.starts_with(p)) || owned.contains(&rel) {
                            continue;
                        }
                    }
                    Some(image) => {
                        if let Some(sum) = image.get(&rel) {
                            if !link
                                && !sum.is_empty()
                                && sha256_of(&ent.path()).is_some_and(|now| &now != sum)
                            {
                                out.left_out.push(rel);
                            }
                            continue;
                        }
                        if owned.contains(&rel) {
                            // a package's file: only its config, and only when the owner changed it
                            let changed = !link
                                && conf.get(&rel).is_some_and(|sum| {
                                    md5_of(&ent.path()).is_some_and(|now| &now != sum)
                                });
                            if !changed {
                                continue;
                            }
                        }
                    }
                }
                if !link {
                    if meta.len() > CUSTOM_FILE_MAX || total + meta.len() > CUSTOM_TOTAL_MAX {
                        out.left_out.push(rel);
                        continue;
                    }
                    total += meta.len();
                    m.files += 1;
                    m.bytes += meta.len();
                }
                m.list.push(rel_p);
                out.carried.push(rel);
            }
        }
    }
    out.carried.sort();
    out.left_out.sort();
    out
}

fn manifest_custom(manifest: &Value) -> Vec<String> {
    manifest
        .get("custom")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .filter(|r| custom_path_ok(r))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn manifest_left_out(manifest: &Value) -> Vec<String> {
    manifest
        .get("left_out")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .filter(|r| rel_ok(Path::new(r)))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Put the folded machine's own system files (those `pick` chooses) under `root`. A path
/// this system's image has itself keeps the image's file and is returned as not kept.
fn apply_custom(
    ctx: &Ctx,
    stage: &Path,
    root: &Path,
    custom: &[String],
    image: &std::collections::HashMap<String, String>,
    mode: Mode,
    pick: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    use std::os::unix::fs::MetadataExt;
    let mut not_kept = Vec::new();
    let mut done = 0u32;
    for rel in custom.iter().filter(|r| pick(r)) {
        if mode == Mode::Land && rel.strip_prefix("etc/").is_some_and(land_skips_etc) {
            continue;
        }
        let from = stage.join(rel);
        let Ok(meta) = fs::symlink_metadata(&from) else {
            continue;
        };
        if image.contains_key(rel) {
            not_kept.push(rel.clone());
            continue;
        }
        let to = root.join(rel);
        let put = || -> Result<(), String> {
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            if meta.file_type().is_symlink() {
                if fs::symlink_metadata(&to).is_err() {
                    let target = fs::read_link(&from).map_err(|e| e.to_string())?;
                    std::os::unix::fs::symlink(&target, &to)
                        .map_err(|e| format!("{}: {e}", to.display()))?;
                }
            } else if meta.is_file() {
                if fs::symlink_metadata(&to).is_ok_and(|m| m.is_dir()) {
                    return Err(format!("{}: a folder is there", to.display()));
                }
                copy_file(Some(ctx), &from, &to)?;
                let _ = std::os::unix::fs::chown(&to, Some(meta.uid()), Some(meta.gid()));
            }
            Ok(())
        };
        match put() {
            Ok(()) => done += 1,
            Err(e) => {
                ctx.log(format!("unfold: own system file /{rel} not restored: {e}"));
                not_kept.push(rel.clone());
            }
        }
    }
    if done > 0 {
        ctx.log(format!(
            "unfold: {done} own system files restored outside the home"
        ));
    }
    not_kept
}

fn not_kept_note(not_kept: &[String]) -> String {
    const SHOWN: usize = 15;
    let mut names: Vec<String> = not_kept
        .iter()
        .take(SHOWN)
        .map(|r| format!("/{r}"))
        .collect();
    if not_kept.len() > SHOWN {
        names.push(format!(
            "and {} more (all in the log)",
            not_kept.len() - SHOWN
        ));
    }
    format!(
        " System files that were changed here and not kept (this system's own version is in place): {}. If one is your own change that must stay, put your version in /home/bia/files/system/ and symlink it from that path; otherwise nothing to do.",
        names.join(", ")
    )
}

/// A link under /etc/systemd/system that is the owner's own choice: one of its own units
/// enabled (`…wants/x.timer` -> /etc/systemd/system/x.timer), an alias, a mask. Links to
/// units of packages are left to the packages, which enable them when they install.
fn unit_link_ok(target: &Path) -> bool {
    target == Path::new("/dev/null")
        || rel_ok(target) && target.components().count() == 1
        || ["etc/systemd/system", "usr/local", "home/bia"]
            .iter()
            .any(|p| {
                target
                    .strip_prefix("/")
                    .is_ok_and(|t| t.starts_with(p) && rel_ok(t))
            })
}

fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    matches!((a.canonicalize(), b.canonicalize()), (Ok(x), Ok(y)) if x == y)
}

fn text_file_busy(err: &std::io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(code) if code == libc::ETXTBSY as i32 || code == libc::EBUSY as i32
    ) || {
        let s = err.to_string().to_ascii_lowercase();
        s.contains("text file busy") || s.contains("device or resource busy")
    }
}

/// Copy one file. If the destination is open or a running binary, unlink it first
/// (the process keeps the old inode) and copy again. Skip only if that still fails.
fn copy_file(ctx: Option<&Ctx>, from: &Path, to: &Path) -> Result<(), String> {
    match fs::copy(from, to) {
        Ok(_) => return Ok(()),
        Err(e) if text_file_busy(&e) => {
            log_busy(ctx, &format!("replace busy {} ({e})", to.display()));
        }
        Err(e) => return Err(format!("{}: {e}", to.display())),
    }
    match fs::remove_file(to) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            log_busy(
                ctx,
                &format!("skip busy {} (could not unlink: {e})", to.display()),
            );
            return Ok(());
        }
    }
    match fs::copy(from, to) {
        Ok(_) => {
            log_busy(ctx, &format!("replaced {}", to.display()));
            Ok(())
        }
        Err(e) if text_file_busy(&e) => {
            log_busy(
                ctx,
                &format!("skip busy {} after unlink ({e})", to.display()),
            );
            Ok(())
        }
        Err(e) => Err(format!("{}: {e}", to.display())),
    }
}

fn log_busy(ctx: Option<&Ctx>, msg: &str) {
    if let Some(ctx) = ctx {
        ctx.log(format!("unfold: {msg}"));
    } else {
        eprintln!("unfold: {msg}");
    }
}

/// Copy a tree, keeping symlinks as symlinks. `exclude` is one absolute file to leave out
/// (the archive being written, when it already sits under the home directory).
/// `expect_bytes` is the measured source size for progress (0 skips percent).
fn copy_any(
    ctx: &Ctx,
    label: &str,
    src: &Path,
    dst: &Path,
    exclude: Option<&Path>,
    expect_bytes: u64,
) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf(), true)];
    let mut files = 0u64;
    let mut bytes = 0u64;
    let mut last_report = 0u64;
    while let Some((cur, dest, top)) = stack.pop() {
        if top && cur != src {
            if let Ok(rel) = cur.strip_prefix(src) {
                ctx.log(format!("{label}:   {}", rel.display()));
            }
        }
        let rd = fs::read_dir(&cur).map_err(|e| format!("{}: {e}", cur.display()))?;
        let mut kids: Vec<_> = rd.collect();
        // Process later entries first so pop() walks left-to-right for top-level names.
        kids.reverse();
        for ent in kids {
            let ent = ent.map_err(|e| e.to_string())?;
            let name = ent.file_name();
            let name_s = name.to_string_lossy();
            if !rel_ok(Path::new(&*name_s)) {
                continue;
            }
            let from = ent.path();
            if exclude.is_some_and(|p| same_file(&from, p)) {
                ctx.log(format!("{label}:   skip {}", from.display()));
                continue;
            }
            let to = dest.join(&name);
            let meta = fs::symlink_metadata(&from).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() {
                let target = fs::read_link(&from).map_err(|e| e.to_string())?;
                let _ = fs::remove_file(&to);
                std::os::unix::fs::symlink(&target, &to)
                    .map_err(|e| format!("{}: {e}", to.display()))?;
                continue;
            }
            if meta.is_dir() {
                fs::create_dir_all(&to).map_err(|e| e.to_string())?;
                stack.push((from, to, cur == src));
            } else if meta.is_file() {
                if let Some(parent) = to.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let n = meta.len();
                if n >= 32 * 1024 * 1024 {
                    if let Ok(rel) = from.strip_prefix(src) {
                        ctx.log(format!("{label}:   copy {} ({n} bytes)", rel.display()));
                    } else {
                        ctx.log(format!("{label}:   copy {} ({n} bytes)", from.display()));
                    }
                }
                copy_file(Some(ctx), &from, &to)?;
                files = files.saturating_add(1);
                bytes = bytes.saturating_add(n);
                if bytes.saturating_sub(last_report) >= 32 * 1024 * 1024 {
                    last_report = bytes;
                    if expect_bytes > 0 {
                        let pct = ((bytes.min(expect_bytes) * 100) / expect_bytes) as u32;
                        ctx.progress(
                            pct,
                            format!("{label}: {files} files, {bytes} / {expect_bytes} bytes"),
                        );
                    } else {
                        ctx.log(format!("{label}: {files} files, {bytes} bytes"));
                    }
                }
            }
        }
    }
    if expect_bytes > 0 {
        ctx.progress(100, format!("{label}: {files} files, {bytes} bytes packed"));
    } else {
        ctx.log(format!("{label}: {files} files, {bytes} bytes"));
    }
    Ok(())
}

/// The shipped MCP folders already on this machine (the image's): unfold/update restore
/// `/home/bia` from an archive over them, then put every file the image ships back, so a
/// backup cannot replace newer programs or data (a speech catalog, a README) with its
/// older copies. Files only the backup has stay.
fn keep_image_mcps() -> Result<Scratch, String> {
    keep_image_mcps_from(&PathBuf::from(format!("{HOME}/MCPs")))
}

fn keep_image_mcps_from(mcps: &Path) -> Result<Scratch, String> {
    // on disk, not /tmp (RAM): node runtimes and libntgcalls are hundreds of MB
    let tmp = if cfg!(test) {
        std::env::temp_dir()
    } else {
        PathBuf::from("/var/tmp")
    };
    let dir = tmp.join(format!(".bia-mcp-keep-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    if let Ok(rd) = fs::read_dir(mcps) {
        for ent in rd.flatten() {
            let name = ent.file_name();
            if !ent.path().is_dir() || !rel_ok(Path::new(&name)) {
                continue;
            }
            copy_tree(None, &ent.path(), &dir.join(&name), &|_| false)?;
        }
    }
    Ok(Scratch(dir))
}

fn put_back_image_mcps(ctx: &Ctx, stash: &Path) -> Result<(), String> {
    put_back_image_mcps_into(ctx, stash, &PathBuf::from(format!("{HOME}/MCPs")))
}

fn put_back_image_mcps_into(ctx: &Ctx, stash: &Path, dest_root: &Path) -> Result<(), String> {
    let Ok(rd) = fs::read_dir(stash) else {
        return Ok(());
    };
    for ent in rd.flatten() {
        if !ent.path().is_dir() {
            continue;
        }
        let dst = dest_root.join(ent.file_name());
        // binaries as a whole: none of an older release's may stay
        let bin = ent.path().join("bin");
        if bin.is_dir() {
            let _ = fs::remove_dir_all(dst.join("bin"));
        }
        copy_tree(Some(ctx), &ent.path(), &dst, &|_| false)?;
    }
    Ok(())
}
/// This machine's choices under /etc: network, identity, Chrome policy, local units and
/// SSH host keys. Files the image itself ships (`/etc/bia-shipped`) are left out.
fn etc_members(base: &Path, m: &mut Members) -> Result<(), String> {
    let shipped = shipped_set_at(base);
    // the timezone is the owner's choice even though the image ships one (UTC): always carry it
    let always = ["etc/timezone", "etc/localtime"];
    let specs = [
        "timezone",
        "localtime",
        "hostname",
        "machine-id",
        "network/interfaces",
        "network/interfaces.d",
        "wpa_supplicant.conf",
        "wpa_supplicant",
        "opt/chrome",
        "opt/google/chrome",
        "systemd/system",
    ];
    for rel in specs {
        let rel = format!("etc/{rel}");
        let src = base.join(&rel);
        if src.is_dir() {
            let prune = rel == "etc/systemd/system";
            m.walk(base, Path::new(&rel), None, &|r| {
                !(prune && shipped.contains(r))
            })?;
        } else if src.exists() && (always.contains(&rel.as_str()) || !shipped.contains(&rel)) {
            m.file(base, &rel);
        }
    }
    if let Ok(rd) = fs::read_dir(base.join("etc/ssh")) {
        for ent in rd.flatten() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name.starts_with("ssh_host_") && ent.path().is_file() {
                m.file(base, &format!("etc/ssh/{name}"));
            }
        }
    }
    Ok(())
}
fn apply_tree(
    ctx: &Ctx,
    stage: &Path,
    mode: Mode,
    custom: &std::collections::HashSet<String>,
) -> Result<(), String> {
    // Keep the image's MCP files: the archive's may be from another release,
    // and Update has already put the image's in place.
    let keep = keep_image_mcps()?;
    let packed = stage.join("home/bia");
    if packed.is_dir() {
        ctx.log(format!("unfold: restoring {}", HOME));
        copy_any(ctx, "unfold", &packed, Path::new(HOME), None, 0)?;
    } else {
        let toml = stage.join("bia.toml");
        if toml.is_file() {
            copy_file(Some(ctx), &toml, Path::new(&format!("{HOME}/bia.toml")))?;
        }
        let state = stage.join("files/state");
        if state.is_dir() {
            copy_tree(Some(ctx), &state, &files_root().join("state"), &|n| {
                STATE_SKIP.contains(&n)
            })?;
        }
        let mcps = stage.join("mcps");
        if mcps.is_dir() {
            let skip_json = mode == Mode::Update;
            copy_tree(
                Some(ctx),
                &mcps,
                &PathBuf::from(format!("{HOME}/MCPs")),
                &|n| n == "bin" || n == "native-host" || (skip_json && n == "mcp.json"),
            )?;
            if !skip_json {
                // a land keeps the archive's mcp.json (its MCP settings)
                for ent in fs::read_dir(&keep.0).into_iter().flatten().flatten() {
                    let _ = fs::remove_file(ent.path().join("mcp.json"));
                }
            }
        }
        let chrome = stage.join("chrome-profile");
        if chrome.is_dir() {
            let dst = PathBuf::from(format!("{HOME}/.config/bia-chrome"));
            // Older archives used the default profile path; migrate on next chrome start either way.
            let legacy = PathBuf::from(format!("{HOME}/.config/google-chrome"));
            if !dst.exists() && legacy.is_dir() {
                let _ = fs::rename(&legacy, &dst);
            }
            fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
            copy_tree(Some(ctx), &chrome, &dst, &|n| CHROME_SKIP.contains(&n))?;
        }
    }
    put_back_image_mcps(ctx, &keep.0)?;
    let etc = stage.join("etc");
    if etc.is_dir() {
        apply_etc(&etc, mode, custom)?;
    }
    Ok(())
}

/// `custom` (root-relative, `etc/…`) is left to `apply_custom`.
fn apply_etc(
    src: &Path,
    mode: Mode,
    custom: &std::collections::HashSet<String>,
) -> Result<(), String> {
    apply_etc_into(src, Path::new("/etc"), mode, custom)
}

fn apply_etc_into(
    src: &Path,
    dest: &Path,
    mode: Mode,
    custom: &std::collections::HashSet<String>,
) -> Result<(), String> {
    let mut stack = vec![src.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let rd = match fs::read_dir(&cur) {
            Ok(rd) => rd,
            Err(e) => return Err(e.to_string()),
        };
        for ent in rd {
            let ent = ent.map_err(|e| e.to_string())?;
            let path = ent.path();
            let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
            let rel = path.strip_prefix(src).unwrap_or(&path);
            if !rel_ok(rel) {
                continue;
            }
            let rel_s = rel.to_string_lossy();
            if mode == Mode::Land && land_skips_etc(&rel_s) {
                continue;
            }
            if custom.contains(&format!("etc/{rel_s}")) {
                continue;
            }
            let dst = dest.join(rel);
            if meta.file_type().is_symlink() {
                // a unit the owner enabled or masked; what the image links itself stays
                if rel.starts_with("systemd/system") && fs::symlink_metadata(&dst).is_err() {
                    if let Ok(target) = fs::read_link(&path) {
                        if unit_link_ok(&target) {
                            if let Some(parent) = dst.parent() {
                                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                            }
                            std::os::unix::fs::symlink(&target, &dst)
                                .map_err(|e| format!("{}: {e}", dst.display()))?;
                        }
                    }
                }
                continue;
            }
            if meta.is_dir() {
                fs::create_dir_all(&dst).map_err(|e| e.to_string())?;
                stack.push(path);
            } else if meta.is_file() {
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                copy_file(None, &path, &dst)?;
            }
        }
    }
    Ok(())
}

fn land_skips_etc(rel: &str) -> bool {
    rel == "hostname"
        || rel == "machine-id"
        || rel.starts_with("network/")
        || rel.starts_with("wpa_supplicant")
        || rel.starts_with("ssh/")
}

fn restore_stashed_mcps(ctx: &Ctx, stash: &Path) -> Result<(), String> {
    restore_stashed_mcps_into(ctx, stash, &PathBuf::from(format!("{HOME}/MCPs")))
}

/// Put local MCPs (not shipped by the new image) back from the `cp -a` stash.
/// Symlinks are kept: a Python .venv is bin/python -> /usr/bin/python3 and lib64 -> lib.
fn restore_stashed_mcps_into(ctx: &Ctx, stash: &Path, dest_root: &Path) -> Result<(), String> {
    if !stash.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dest_root).map_err(|e| e.to_string())?;
    for ent in fs::read_dir(stash).map_err(|e| e.to_string())? {
        let ent = ent.map_err(|e| e.to_string())?;
        let from = ent.path();
        if !from.is_dir() {
            continue;
        }
        let name = ent.file_name();
        let name_s = name.to_string_lossy();
        if !rel_ok(Path::new(&*name_s)) {
            continue;
        }
        let dst = dest_root.join(&name);
        ctx.log(format!("unfold: restoring local MCP {name_s}"));
        let _ = fs::remove_dir_all(&dst);
        copy_any(ctx, "unfold", &from, &dst, None, 0)?;
    }
    Ok(())
}

fn boot_notice(base: &str, failed: &[String], missing_bins: &[String]) -> String {
    let mut notice = base.to_string();
    if !failed.is_empty() {
        notice.push_str(". packages that did not install: ");
        notice.push_str(&failed.join("; "));
        notice.push_str(". Search the internet for each of these and download the .deb for that version and architecture");
    }
    if !missing_bins.is_empty() {
        notice.push_str(". binaries that were not copied: ");
        notice.push_str(&missing_bins.join(", "));
    }
    if !failed.is_empty() || !missing_bins.is_empty() {
        notice.push_str(". Repair these yourself now, then tell the user what you fixed and what still fails. Ask the user first only before a destructive step (removing or overwriting existing files, packages or binaries, up- or downgrading installed packages, disk or partition changes, reboot or poweroff).");
    }
    notice
}

/// Copy `bin/aarch64` and `bin/x86_64` from each MCP. A missing architecture is skipped.
/// Files that already exist on the destination are left alone (do not replace system bins).
/// A copy that fails is returned as a note; other MCPs are still copied.
fn copy_arch_bins(src_root: &Path, dst_root: &Path) -> Vec<String> {
    let mut missed = Vec::new();
    let Ok(rd) = fs::read_dir(src_root) else {
        return missed;
    };
    for ent in rd.flatten() {
        if !ent.path().is_dir() {
            continue;
        }
        let name = ent.file_name();
        let name_s = name.to_string_lossy();
        if !rel_ok(Path::new(&*name_s)) {
            continue;
        }
        for arch in MCP_ARCHS {
            let from = ent.path().join("bin").join(arch);
            if !from.is_dir() {
                continue;
            }
            let to = dst_root.join(&name).join("bin").join(arch);
            if let Err(e) = copy_tree_skip_existing(None, &from, &to) {
                missed.push(format!("{name_s} bin/{arch}: {e}"));
                continue;
            }
            mark_exec(&to);
        }
    }
    missed
}

/// Like `copy_tree`, but never overwrites a file that already exists at the destination.
fn copy_tree_skip_existing(ctx: Option<&Ctx>, src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    let rd = fs::read_dir(src).map_err(|e| e.to_string())?;
    for ent in rd {
        let ent = ent.map_err(|e| e.to_string())?;
        let from = ent.path();
        let name = ent.file_name();
        let name_s = name.to_string_lossy();
        if !rel_ok(Path::new(&*name_s)) {
            continue;
        }
        let to = dst.join(&name);
        let meta = fs::symlink_metadata(&from).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copy_tree_skip_existing(ctx, &from, &to)?;
        } else if meta.is_file() {
            if to.is_file() {
                continue;
            }
            copy_file(ctx, &from, &to)?;
        }
    }
    Ok(())
}

fn mark_exec(dir: &Path) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let path = ent.path();
        if path.is_dir() {
            mark_exec(&path);
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o755));
        }
    }
}

/// `mcp.json` command paths for aarch64 and x86_64 that are not files on disk.
fn missing_mcp_bins(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(root) else {
        return out;
    };
    for ent in rd.flatten() {
        if !ent.path().is_dir() {
            continue;
        }
        let name = ent.file_name();
        let name_s = name.to_string_lossy();
        if !rel_ok(Path::new(&*name_s)) {
            continue;
        }
        let Ok(bytes) = fs::read(ent.path().join("mcp.json")) else {
            continue;
        };
        let Ok(v) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        let Some(cmd) = v.get("command").and_then(|c| c.as_object()) else {
            continue;
        };
        for arch in MCP_ARCHS {
            let Some(rel) = cmd.get(*arch).and_then(|x| x.as_str()) else {
                continue;
            };
            let rel_path = Path::new(rel);
            if !rel_ok(rel_path) {
                continue;
            }
            if !ent.path().join(rel_path).is_file() {
                out.push(format!("{name_s} {rel}"));
            }
        }
    }
    out.sort();
    out
}

fn rewrite_native_host() -> String {
    let arch = std::env::consts::ARCH;
    let bin = format!("{HOME}/MCPs/chrome/bin/{arch}/bia-mcp-chrome");
    let dir = PathBuf::from(format!("{HOME}/MCPs/chrome"));
    if !dir.is_dir() {
        return "chrome: no MCP folder".into();
    }
    if !Path::new(&bin).is_file() {
        return format!("chrome native-host left as it is: no {bin}");
    }
    let wrapper = dir.join("native-host");
    let script = format!("#!/bin/sh\nexec '{bin}' --native-host\n");
    if let Err(e) = fs::write(&wrapper, script) {
        return format!("native-host: {e}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755));
    }
    "chrome native-host rewritten for this architecture".into()
}

fn reboot(notice: &str) -> Result<(), String> {
    let dir = files_root().join("state");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let notice_path = dir.join("boot_notice");
    fs::write(&notice_path, notice).map_err(|e| format!("boot notice: {e}"))?;
    let _ = fs::write(dir.join("last_exit"), "reboot");
    let _ = Command::new("sync").status();
    // bia on a phone (a Debian chroot on Android, no systemd)
    if on_android() {
        // the launcher runs the update's unfold before bia starts: nothing to restart
        if std::env::var("BIA_BEFORE_SESSION").as_deref() == Ok("1") {
            return Ok(());
        }
        // the phone itself restarts, through the bia app (Android shuts down cleanly)
        return phone_reboot().map_err(|e| {
            let _ = fs::remove_file(&notice_path);
            format!("reboot: {e}")
        });
    }
    match Command::new("systemctl").arg("reboot").spawn() {
        Ok(_) => Ok(()),
        Err(e) => {
            let _ = fs::remove_file(&notice_path);
            Err(format!("reboot: {e}"))
        }
    }
}

/// bia-chroot.sh, the launcher of bia on a phone, writes /run/bia-host.
pub fn on_android() -> bool {
    fs::read_to_string("/run/bia-host").is_ok_and(|s| s.trim() == "android")
}

/// Restart the phone through the bia app on it (files/phone/link.json, POST /power).
fn phone_reboot() -> Result<(), String> {
    use std::io::{Read, Write};
    let link = fs::read_to_string(files_root().join("phone/link.json")).map_err(|_| {
        "the bia app on this phone is not linked (files/phone/link.json)".to_string()
    })?;
    let v: serde_json::Value =
        serde_json::from_str(&link).map_err(|e| format!("link.json: {e}"))?;
    let host = v["url"]
        .as_str()
        .unwrap_or("")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();
    let token = v["token"].as_str().unwrap_or("");
    let body = r#"{"action":"reboot"}"#;
    let mut c = std::net::TcpStream::connect(&host)
        .map_err(|e| format!("the bia app does not answer: {e}"))?;
    c.set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .ok();
    write!(c, "POST /power HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
        .map_err(|e| e.to_string())?;
    let mut out = String::new();
    let _ = c.read_to_string(&mut out);
    if out.starts_with("HTTP/1.1 200") {
        Ok(())
    } else {
        Err(format!(
            "the bia app refused: {}",
            out.lines().next().unwrap_or("")
        ))
    }
}

/// Reinstall the folded machine's manual packages. A kept .deb (see `debs`) is used for
/// each package that is not installed yet, plus kept dependencies that are missing, so
/// exact versions come back even without a network; the rest install by name.
/// Returns the names that did not install.
fn apt_install(
    ctx: &Ctx,
    pkgs: &[ManualPkg],
    debs_dir: &Path,
    apt_problems: &mut Vec<String>,
) -> Vec<String> {
    if pkgs.is_empty() {
        return vec![];
    }
    let arch = Command::new("dpkg")
        .arg("--print-architecture")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let live = crate::debs::installed_at(Path::new("/"));
    let is_installed = |n: &str| live.iter().any(|(name, _, _)| name == n);
    let usable: Vec<crate::debs::Deb> = crate::debs::list(debs_dir)
        .into_iter()
        .filter(|d| d.arch == "all" || d.arch == arch)
        .collect();
    // (package name, apt-get argument)
    let mut items: Vec<(String, String)> = Vec::new();
    // a package no repository provides (empty origin, in a manifest that records origins)
    // and whose .deb was not kept cannot come from apt: reported, never passed to it (one
    // unknown name fails apt-get's whole batch)
    let origins_known = pkgs.iter().any(|p| !p.origin.is_empty());
    let mut no_deb: Vec<String> = Vec::new();
    for p in pkgs {
        // Same image on both sides is the usual case: nothing to fetch.
        if is_installed(&p.name) {
            continue;
        }
        let deb = usable
            .iter()
            .find(|d| d.name == p.name && (p.version.is_empty() || d.version == p.version));
        if deb.is_none() && origins_known && p.origin.is_empty() {
            ctx.log(format!("unfold: {} is not in any repository and its .deb was not kept: install it again from where it came from", pkg_label(p)));
            no_deb.push(p.name.clone());
            continue;
        }
        let arg = deb
            .map(|d| d.path.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.name.clone());
        items.push((p.name.clone(), arg));
    }
    let mut deps: Vec<&crate::debs::Deb> = Vec::new();
    for d in &usable {
        if !is_installed(&d.name)
            && !pkgs.iter().any(|p| p.name == d.name)
            && !deps.iter().any(|x| x.name == d.name)
        {
            deps.push(d);
        }
    }
    let dep_args: Vec<String> = deps
        .iter()
        .map(|d| d.path.to_string_lossy().into_owned())
        .collect();
    if items.is_empty() && dep_args.is_empty() {
        if no_deb.is_empty() {
            ctx.log(format!(
                "unfold: all {} manual packages are already installed",
                pkgs.len()
            ));
        }
        return no_deb;
    }
    let local = items.iter().filter(|(n, a)| a != n).count();
    ctx.log(format!(
        "unfold: {} manual packages to install ({local} from kept .debs, {} kept dependencies)",
        items.len(),
        dep_args.len()
    ));
    ctx.log("unfold: apt-get update");
    let (update, problems) = apt_update(ctx);
    apt_problems.extend(problems);
    if !update {
        if local == 0 {
            ctx.log("unfold: apt-get update failed; package names were not installed");
            return no_deb
                .into_iter()
                .chain(items.into_iter().map(|(n, _)| n))
                .collect();
        }
        ctx.log("unfold: apt-get update failed; installing from kept .debs, names may fail");
    }
    let mark_deps_auto = || {
        if !deps.is_empty() {
            let names: Vec<&str> = deps.iter().map(|d| d.name.as_str()).collect();
            let _ = Command::new("apt-mark").arg("auto").args(&names).output();
        }
    };
    let mut all: Vec<String> = items.iter().map(|(_, a)| a.clone()).collect();
    all.extend(dep_args.iter().cloned());
    if apt_get_install(ctx, &all, "unfold: apt") {
        mark_deps_auto();
        return no_deb;
    }
    let mut failed = clear_broken(ctx);
    failed.extend(no_deb.iter().cloned());
    let n = items.len();
    for (i, (name, arg)) in items.iter().enumerate() {
        if failed.contains(name) {
            continue;
        }
        // the batch already installed most of them
        if crate::debs::installed_at(Path::new("/"))
            .iter()
            .any(|(p, _, _)| p == name)
        {
            continue;
        }
        ctx.log(format!("unfold: apt-get install {name} ({}/{n})", i + 1));
        let mut one = vec![arg.clone()];
        one.extend(dep_args.iter().cloned());
        if !apt_get_install(ctx, &one, &format!("unfold: apt {name}")) {
            for b in clear_broken(ctx) {
                if !failed.contains(&b) {
                    failed.push(b);
                }
            }
            let ok = crate::debs::installed_at(Path::new("/"))
                .iter()
                .any(|(p, _, _)| p == name);
            if !ok && !failed.contains(name) {
                failed.push(name.clone());
                ctx.log(format!("unfold: {name} did not install"));
            }
        }
    }
    mark_deps_auto();
    failed
}

/// Run to completion, or kill it after `limit`. True when it exited 0.
/// `apt-get update`, bounded: offline (no route, no DNS) must fail, not hang the unfold;
/// a slow link still gets time. Also returns what went wrong with repositories: apt exits 0
/// when a repository's key expired or does not match, or its fetch failed (it keeps the old
/// lists and prints a W: line), so the exit code alone hides a third-party repository that
/// can no longer reinstall its packages.
fn apt_update(ctx: &Ctx) -> (bool, Vec<String>) {
    let log = std::env::temp_dir().join(format!("bia-apt-update-{}.log", std::process::id()));
    let mut cmd = Command::new("apt-get");
    cmd.args([
        "update",
        "-q",
        "-o",
        "Acquire::Retries=1",
        "-o",
        "Acquire::http::Timeout=20",
        "-o",
        "Acquire::https::Timeout=20",
    ])
    .env("DEBIAN_FRONTEND", "noninteractive")
    .stdin(std::process::Stdio::null());
    match File::create(&log).and_then(|f| Ok((f.try_clone()?, f))) {
        Ok((out, err)) => {
            cmd.stdout(out).stderr(err);
        }
        Err(_) => {
            cmd.stdout(std::process::Stdio::null());
        }
    }
    let ok = run_bounded(&mut cmd, Duration::from_secs(900));
    let text = fs::read_to_string(&log).unwrap_or_default();
    let _ = fs::remove_file(&log);
    let problems = apt_problems(
        &text,
        &enabled_sources(Path::new("/etc/apt/sources.list.d")),
    );
    for p in &problems {
        ctx.log(format!("unfold: apt: {p}"));
    }
    (ok, problems)
}

/// apt-get update's W:, E: and Err: lines, plus each enabled source it never named at all
/// (its file was not read, or apt skipped it): at most 10, each cut to 300 characters.
fn apt_problems(output: &str, uris: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in output.lines() {
        let t = line.trim();
        if t.starts_with("W:") || t.starts_with("E:") || t.starts_with("Err:") {
            let t: String = t.chars().take(300).collect();
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    for uri in uris {
        let u = uri.trim_end_matches('/');
        if !u.is_empty() && !output.contains(u) {
            out.push(format!("{uri}: apt did not fetch it at all (check its file in /etc/apt/sources.list.d and its Signed-By key)"));
        }
    }
    out.truncate(10);
    out
}

/// The repository URIs of the enabled sources under `dir` (`*.list` deb lines and
/// `*.sources` stanzas without `Enabled: no`), in file order, each once.
fn enabled_sources(dir: &Path) -> Vec<String> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    files.sort();
    let mut out: Vec<String> = Vec::new();
    let mut add = |u: &str| {
        if (u.starts_with("http://") || u.starts_with("https://")) && !out.iter().any(|x| x == u) {
            out.push(u.to_string());
        }
    };
    for f in files {
        let Ok(text) = fs::read_to_string(&f) else {
            continue;
        };
        match f.extension().and_then(|x| x.to_str()) {
            Some("list") => {
                for line in text.lines() {
                    let mut it = line.split_whitespace();
                    if it.next() != Some("deb") {
                        continue;
                    }
                    let mut tok = it.next().unwrap_or("");
                    if tok.starts_with('[') {
                        // options: [arch=amd64 signed-by=…]
                        while !tok.ends_with(']') {
                            match it.next() {
                                Some(t) => tok = t,
                                None => break,
                            }
                        }
                        tok = it.next().unwrap_or("");
                    }
                    add(tok);
                }
            }
            Some("sources") => {
                for stanza in text.split("\n\n") {
                    let field = |name: &str| {
                        stanza.lines().find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.trim()
                                .eq_ignore_ascii_case(name)
                                .then(|| v.trim().to_string())
                        })
                    };
                    if field("Enabled").is_some_and(|v| v.eq_ignore_ascii_case("no")) {
                        continue;
                    }
                    if !field("Types").is_some_and(|t| t.split_whitespace().any(|x| x == "deb")) {
                        continue;
                    }
                    for u in field("URIs").unwrap_or_default().split_whitespace() {
                        add(u);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn run_bounded(cmd: &mut Command, limit: Duration) -> bool {
    let Ok(mut child) = cmd.spawn() else {
        return false;
    };
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return st.success(),
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(500)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// `apt-get install` with live progress from APT::Status-Fd (download ~30%, dpkg ~70%).
/// The status goes to its own pipe on fd 3: with Status-Fd=1 apt hides stdout from
/// dpkg, so maintainer scripts that print (google-chrome-stable's postinst runs sed)
/// failed with "couldn't close stdout: Bad file descriptor".
fn apt_get_install(ctx: &Ctx, args: &[String], label: &str) -> bool {
    use std::io::BufRead;
    use std::os::fd::FromRawFd;
    use std::os::unix::process::CommandExt;
    let mut fds = [0 as libc::c_int; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return false;
    }
    let (rd, wr) = (fds[0], fds[1]);
    let mut cmd = Command::new("apt-get");
    cmd.args([
        "-q",
        "-y",
        "--no-install-recommends",
        "-o",
        "APT::Status-Fd=3",
        "-o",
        "Dpkg::Use-Pty=0",
    ])
    .arg("install")
    .args(args)
    .env("DEBIAN_FRONTEND", "noninteractive")
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::piped());
    unsafe {
        // dup2 clears close-on-exec on fd 3 only; the original pipe ends stay closed.
        cmd.pre_exec(move || {
            if libc::dup2(wr, 3) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = cmd.spawn();
    unsafe { libc::close(wr) };
    let status = unsafe { std::fs::File::from_raw_fd(rd) };
    let Ok(mut child) = child else {
        return false;
    };
    // apt's normal output (and maintainer scripts'): errors and warnings to the log.
    let out_reader = child.stdout.take().map(|out| {
        let ctx = ctx.clone();
        let label = label.to_string();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                let t = line.trim();
                if t.starts_with("E:") || t.starts_with("W:") || t.starts_with("dpkg: error") {
                    ctx.log(format!("{label}: {t}"));
                }
            }
        })
    });
    let mut last: Option<u32> = None;
    for line in std::io::BufReader::new(status)
        .lines()
        .map_while(Result::ok)
    {
        if let Some((pct, msg)) = apt_status(&line) {
            if last.map_or(true, |l| pct > l) {
                last = Some(pct);
                ctx.progress(pct, format!("{label}: {msg}"));
            }
        } else if line.starts_with("pmerror:") {
            ctx.log(format!("{label}: {}", line.trim()));
        }
    }
    if let Some(t) = out_reader {
        let _ = t.join();
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

/// Packages dpkg left half-installed or half-configured (their scripts failed).
fn broken_packages() -> Vec<String> {
    let out = Command::new("dpkg-query")
        .args(["-W", "-f", "${Package}\t${db:Status-Abbrev}\n"])
        .output();
    let Ok(out) = out else { return vec![] };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| {
            let (name, st) = l.split_once('\t')?;
            let st = st.trim();
            // want=install but not fully installed (U unpacked, F half-configured,
            // H half-installed, W/t triggers awaited/pending are fine)
            let bad = st.starts_with('i') && matches!(st.chars().nth(1), Some('U' | 'F' | 'H'));
            bad.then(|| name.to_string())
        })
        .collect()
}

/// A package whose maintainer script fails blocks every later apt-get (apt tries to
/// configure it each time). Retry once; if it still fails, remove it so the rest can
/// install, and return it to be reported as not installed.
fn clear_broken(ctx: &Ctx) -> Vec<String> {
    if broken_packages().is_empty() {
        return vec![];
    }
    let _ = Command::new("dpkg")
        .args(["--configure", "-a"])
        .env("DEBIAN_FRONTEND", "noninteractive")
        .stdin(std::process::Stdio::null())
        .output();
    let still = broken_packages();
    for p in &still {
        ctx.log(format!(
            "unfold: {p}: its install script fails; removing it so the other packages can install"
        ));
        let _ = Command::new("dpkg")
            .args(["--remove", "--force-remove-reinstreq", "--force-depends", p])
            .stdin(std::process::Stdio::null())
            .output();
    }
    still
}

/// Overall percent and message from an APT::Status-Fd line.
/// The id field may contain a colon (`libc6:arm64`), so the percent is the first numeric field after it.
fn apt_status(line: &str) -> Option<(u32, String)> {
    let parts: Vec<&str> = line.split(':').collect();
    let kind = *parts.first()?;
    let k = (2..parts.len()).find(|&i| parts[i].trim().parse::<f64>().is_ok())?;
    let pct: f64 = parts[k].trim().parse().ok()?;
    let msg = parts[k + 1..].join(":").trim().to_string();
    let pct = pct.clamp(0.0, 100.0);
    let overall = match kind {
        "dlstatus" => pct * 0.3,
        "pmstatus" => 30.0 + pct * 0.7,
        _ => return None,
    };
    Some((overall as u32, msg))
}

#[derive(Clone)]
struct ManualPkg {
    name: String,
    version: String,
    arch: String,
    origin: String,
}

fn pkg_label(p: &ManualPkg) -> String {
    let mut s = p.name.clone();
    if !p.version.is_empty() {
        s.push(' ');
        s.push_str(&p.version);
    }
    if !p.arch.is_empty() {
        s.push(' ');
        s.push_str(&p.arch);
    }
    if !p.origin.is_empty() {
        s.push_str(" from ");
        s.push_str(&p.origin);
    }
    s
}

fn manual_at(base: &Path) -> Vec<ManualPkg> {
    if base == Path::new("/") {
        live_manual_packages()
    } else {
        let status = fs::read_to_string(base.join("var/lib/dpkg/status")).unwrap_or_default();
        let extended =
            fs::read_to_string(base.join("var/lib/apt/extended_states")).unwrap_or_default();
        manual_packages(&status, &extended)
    }
}

fn package_records_at(base: &Path) -> Value {
    let pkgs = if base == Path::new("/") {
        let mut pkgs = live_manual_packages();
        attach_origins(&mut pkgs);
        pkgs
    } else {
        let status = fs::read_to_string(base.join("var/lib/dpkg/status")).unwrap_or_default();
        let extended =
            fs::read_to_string(base.join("var/lib/apt/extended_states")).unwrap_or_default();
        manual_packages(&status, &extended)
    };
    Value::Array(
        pkgs.into_iter()
            .map(|p| {
                json!({
                    "name": p.name,
                    "version": p.version,
                    "arch": p.arch,
                    "origin": p.origin,
                })
            })
            .collect(),
    )
}

fn manifest_packages(manifest: &Value) -> Vec<ManualPkg> {
    let Some(items) = manifest.get("packages").and_then(|v| v.as_array()) else {
        return vec![];
    };
    items
        .iter()
        .filter_map(|item| {
            if let Some(name) = item.as_str() {
                if pkg_ok(name) && !skip_pkg(name) {
                    return Some(ManualPkg {
                        name: name.to_string(),
                        version: String::new(),
                        arch: String::new(),
                        origin: String::new(),
                    });
                }
                return None;
            }
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if !pkg_ok(name) || skip_pkg(name) {
                return None;
            }
            Some(ManualPkg {
                name: name.to_string(),
                version: item
                    .get("version")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                arch: item
                    .get("arch")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                origin: item
                    .get("origin")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            })
        })
        .collect()
}

fn live_manual_packages() -> Vec<ManualPkg> {
    let installed = dpkg_query_records();
    let manual = apt_manual();
    let src: Vec<ManualPkg> = if manual.is_empty() {
        installed
    } else {
        installed
            .into_iter()
            .filter(|p| manual.iter().any(|n| n == &p.name))
            .collect()
    };
    src.into_iter()
        .filter(|p| pkg_ok(&p.name) && !skip_pkg(&p.name))
        .collect()
}

fn dpkg_query_records() -> Vec<ManualPkg> {
    let out = Command::new("dpkg-query")
        .args([
            "-W",
            "-f",
            "${Package}\t${Version}\t${Architecture}\t${db:Status-Status}\n",
        ])
        .output();
    let Ok(out) = out else {
        return vec![];
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut f = line.split('\t');
            let name = f.next()?.trim();
            let version = f.next().unwrap_or("").trim();
            let arch = f.next().unwrap_or("").trim();
            let status = f.next().unwrap_or("").trim();
            if status != "installed" || name.is_empty() {
                return None;
            }
            Some(ManualPkg {
                name: name.to_string(),
                version: version.to_string(),
                arch: arch.to_string(),
                origin: String::new(),
            })
        })
        .collect()
}

fn attach_origins(pkgs: &mut [ManualPkg]) {
    if pkgs.is_empty() {
        return;
    }
    let mut cmd = Command::new("apt-cache");
    cmd.arg("policy");
    for p in pkgs.iter() {
        cmd.arg(&p.name);
    }
    let Ok(out) = cmd.output() else {
        return;
    };
    let found = origins_from_policy(&String::from_utf8_lossy(&out.stdout));
    for p in pkgs.iter_mut() {
        if let Some(origin) = found.get(&p.name) {
            p.origin = origin.clone();
        }
    }
}

fn arch_at(base: &Path) -> String {
    if base == Path::new("/") {
        return std::env::consts::ARCH.to_string();
    }
    dpkg_arch(&fs::read_to_string(base.join("var/lib/dpkg/status")).unwrap_or_default())
}

fn manual_packages(status: &str, extended: &str) -> Vec<ManualPkg> {
    let mut installed = Vec::new();
    let mut name = String::new();
    let mut version = String::new();
    let mut arch = String::new();
    let mut ok = false;
    for line in status.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if ok && !name.is_empty() {
                installed.push(ManualPkg {
                    name: std::mem::take(&mut name),
                    version: std::mem::take(&mut version),
                    arch: std::mem::take(&mut arch),
                    origin: String::new(),
                });
            } else {
                name.clear();
                version.clear();
                arch.clear();
            }
            ok = false;
            continue;
        }
        if let Some(v) = line.strip_prefix("Package: ") {
            name = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("Version: ") {
            version = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("Architecture: ") {
            arch = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("Status: ") {
            ok = v.trim() == "install ok installed";
        }
    }
    let mut auto = std::collections::HashSet::new();
    let mut pkg = String::new();
    let mut is_auto = false;
    for line in extended.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if is_auto && !pkg.is_empty() {
                auto.insert(std::mem::take(&mut pkg));
            } else {
                pkg.clear();
            }
            is_auto = false;
            continue;
        }
        if let Some(v) = line.strip_prefix("Package: ") {
            pkg = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("Auto-Installed: ") {
            is_auto = v.trim() == "1";
        }
    }
    installed
        .into_iter()
        .filter(|p| !auto.contains(&p.name) && pkg_ok(&p.name) && !skip_pkg(&p.name))
        .collect()
}

/// Apt origin of the installed version. `apt-cache policy` marks that version with `***`.
fn origins_from_policy(text: &str) -> std::collections::HashMap<String, String> {
    let mut map = std::collections::HashMap::new();
    let mut current = String::new();
    let mut want_url = false;
    for line in text.lines() {
        if !line.starts_with(' ')
            && !line.starts_with('\t')
            && line.ends_with(':')
            && !line.contains(' ')
        {
            current = line.trim_end_matches(':').to_string();
            want_url = false;
            continue;
        }
        if current.is_empty() {
            continue;
        }
        let t = line.trim();
        if t.starts_with("***") {
            want_url = true;
            continue;
        }
        if !want_url {
            continue;
        }
        let mut parts = t.split_whitespace();
        let pri = parts.next().unwrap_or("");
        if !pri.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let url = parts.next().unwrap_or("");
        if !(url.starts_with("http://")
            || url.starts_with("https://")
            || url.starts_with("mirror+")
            || url.starts_with("file:"))
        {
            continue;
        }
        let suite = parts.next().unwrap_or("");
        let origin = if suite.is_empty() {
            url.to_string()
        } else {
            format!("{url} {suite}")
        };
        map.entry(current.clone()).or_insert(origin);
        want_url = false;
    }
    map
}

fn dpkg_arch(status: &str) -> String {
    let mut name = String::new();
    let mut arch = String::new();
    for line in status.lines().chain(std::iter::once("")) {
        if line.is_empty() {
            if name == "dpkg" && !arch.is_empty() {
                return arch;
            }
            name.clear();
            arch.clear();
            continue;
        }
        if let Some(v) = line.strip_prefix("Package: ") {
            name = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("Architecture: ") {
            arch = v.trim().to_string();
        }
    }
    String::new()
}

fn apt_manual() -> Vec<String> {
    let out = Command::new("apt-mark").arg("showmanual").output();
    let Ok(out) = out else { return vec![] };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn skip_pkg(name: &str) -> bool {
    name.starts_with("linux-image-")
        || name.starts_with("linux-headers-")
        || name.starts_with("linux-kbuild-")
        || name == "linux-libc-dev"
        || name.ends_with("-arm64")
        || name.ends_with("-amd64")
        || name.ends_with("-armhf")
}

fn pkg_ok(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit() => {}
        _ => return false,
    }
    name.len() < 80
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
}

fn mcp_bins_at(root: &Path) -> Value {
    let mut map = serde_json::Map::new();
    let Ok(rd) = fs::read_dir(&root) else {
        return Value::Object(map);
    };
    for ent in rd.flatten() {
        let bin = ent.path().join("bin");
        if !bin.is_dir() {
            continue;
        }
        let mut arches = Vec::new();
        if let Ok(sub) = fs::read_dir(&bin) {
            for s in sub.flatten() {
                if s.path().is_dir() {
                    arches.push(Value::String(s.file_name().to_string_lossy().into_owned()));
                }
            }
        }
        if !arches.is_empty() {
            map.insert(
                ent.file_name().to_string_lossy().into_owned(),
                Value::Array(arches),
            );
        }
    }
    Value::Object(map)
}

fn debian_codename_at(base: &Path) -> String {
    let text = fs::read_to_string(base.join("etc/os-release")).unwrap_or_default();
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("VERSION_CODENAME=") {
            return v.trim_matches('"').to_string();
        }
    }
    String::new()
}

fn shipped_set_at(base: &Path) -> std::collections::HashSet<String> {
    fs::read_to_string(base.join("etc/bia-shipped"))
        .unwrap_or_default()
        .lines()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn copy_tree(
    ctx: Option<&Ctx>,
    src: &Path,
    dst: &Path,
    skip: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((cur, dest)) = stack.pop() {
        let rd = fs::read_dir(&cur).map_err(|e| format!("{}: {e}", cur.display()))?;
        for ent in rd {
            let ent = ent.map_err(|e| e.to_string())?;
            let name = ent.file_name();
            let name_s = name.to_string_lossy();
            if skip(&name_s) || !rel_ok(Path::new(&*name_s)) {
                continue;
            }
            let from = ent.path();
            let meta = fs::symlink_metadata(&from).map_err(|e| e.to_string())?;
            if meta.file_type().is_symlink() {
                continue;
            }
            let to = dest.join(&name);
            if meta.is_dir() {
                fs::create_dir_all(&to).map_err(|e| e.to_string())?;
                stack.push((from, to));
            } else if meta.is_file() {
                copy_file(ctx, &from, &to)?;
            }
        }
    }
    Ok(())
}

fn named_with_unfolded(path: &Path, bytes: u64) -> PathBuf {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("fold.tar.gz");
    let stem = name.strip_suffix(".tar.gz").unwrap_or(name);
    let stem = match stem.rfind(".unfold-") {
        Some(i)
            if !stem[i + ".unfold-".len()..].is_empty()
                && stem[i + ".unfold-".len()..]
                    .bytes()
                    .all(|b| b.is_ascii_digit()) =>
        {
            &stem[..i]
        }
        _ => stem,
    };
    path.with_file_name(format!("{stem}.unfold-{bytes}.tar.gz"))
}

/// Unpacked size stored in `name.unfold-<bytes>.tar.gz`. Anything else is not a sized archive.
fn unfolded_size(path: &Path) -> Option<u64> {
    let name = path.file_name()?.to_str()?;
    let stem = name.strip_suffix(".tar.gz")?;
    let i = stem.rfind(".unfold-")?;
    let digits = &stem[i + ".unfold-".len()..];
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// Refuse when the disks that will hold a full copy do not have `need` bytes free.
/// The temporary tree and the destination are both full copies, so one disk that holds both needs twice `need`.
fn guard_space(
    action: &str,
    need: u64,
    temp: &Path,
    dest: &Path,
    force: bool,
    tool: Option<&str>,
) -> Result<(), String> {
    if force || need == 0 {
        return Ok(());
    }
    let temp = dir_ready(temp)?;
    let dest = dir_ready(dest)?;
    let same = device_id(&temp)? == device_id(&dest)?;
    if same {
        let share = if action == "unfold" {
            "unpacking and restoring share this disk"
        } else {
            "the temporary copy and the archive share this disk"
        };
        space_short(action, &dest, need, 2, tool, share)
    } else {
        space_short(action, &dest, need, 1, tool, "")?;
        space_short(action, &temp, need, 1, tool, "")
    }
}

fn dir_ready(path: &Path) -> Result<PathBuf, String> {
    if path.is_dir() {
        return Ok(path.to_path_buf());
    }
    if let Some(parent) = path.parent() {
        if parent.is_dir() {
            return Ok(parent.to_path_buf());
        }
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        return Ok(parent.to_path_buf());
    }
    Err(format!("{} is not a directory", path.display()))
}

fn space_short(
    action: &str,
    dir: &Path,
    need: u64,
    copies: u64,
    tool: Option<&str>,
    share: &str,
) -> Result<(), String> {
    let free = free_bytes(dir)?;
    let req = need.saturating_mul(copies);
    if free >= req {
        return Ok(());
    }
    let subject = if action == "unfold" {
        format!("the archive needs {need} bytes when unpacked")
    } else {
        format!("the folder is {need} bytes")
    };
    let mut msg = format!(
        "not enough free space to {action}. {subject} and {} has {free} bytes free.",
        dir.display()
    );
    if copies > 1 {
        msg.push_str(&format!(" {share}, so it needs {req} bytes."));
    }
    if let Some(tool) = tool {
        msg.push_str(&format!(
            " Ask the user, then call {tool} again with force=true only after they confirm."
        ));
    }
    Err(msg)
}

fn device_id(path: &Path) -> Result<u64, String> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path)
        .map(|m| m.dev())
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn free_bytes(path: &Path) -> Result<u64, String> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes())
        .map_err(|_| format!("{} has a nul byte", path.display()))?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(c.as_ptr(), &mut st) };
    if rc != 0 {
        return Err(format!(
            "{}: {}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    let fr = if st.f_frsize == 0 {
        st.f_bsize
    } else {
        st.f_frsize
    };
    Ok((st.f_bavail as u64).saturating_mul(fr as u64))
}

fn under_files(path: &Path) -> Result<PathBuf, String> {
    let root = files_root();
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let root = root.canonicalize().unwrap_or(root);
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    if abs.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("path must stay under /home/bia/files".into());
    }
    let parent = abs.parent().unwrap_or(&root);
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let parent = parent.canonicalize().map_err(|e| e.to_string())?;
    if parent != root && !parent.starts_with(&root) {
        return Err("path must stay under /home/bia/files".into());
    }
    Ok(abs)
}
/// pigz when the system has it (gzip on every core: a 7 GB fold drops from minutes to
/// about one), else plain gzip. The archive is gzip either way.
fn gzip_program() -> &'static str {
    let found = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join("pigz").is_file()))
        .unwrap_or(false);
    if found {
        "pigz"
    } else {
        "gzip"
    }
}

/// gzip tar of `meta/manifest.json` plus the NUL-separated `list` of paths under `base`.
fn tar_create(meta: &Path, base: &Path, list: &Path, dest: &Path) -> Result<(), String> {
    let st = Command::new("tar")
        .arg(format!("--use-compress-program={}", gzip_program()))
        .arg("-cf")
        .arg(dest)
        .args([
            "--no-recursion",
            "--null",
            "--ignore-failed-read",
            "--warning=no-file-changed",
        ])
        .arg("-C")
        .arg(meta)
        .arg("manifest.json")
        // the Docker export (crate::docker), whole: --recursion is positional in GNU tar
        .args(if meta.join(crate::docker::DIR).is_dir() {
            vec!["--recursion", crate::docker::DIR, "--no-recursion"]
        } else {
            vec![]
        })
        .arg("-C")
        .arg(base)
        .arg("-T")
        .arg(list)
        .status()
        .map_err(|e| format!("tar: {e}"))?;
    // 1 = a live file changed while it was read (logs, browser state); the archive is complete.
    match st.code() {
        Some(0) | Some(1) => Ok(()),
        _ => Err(format!("tar create exited {st}")),
    }
}

fn tar_extract(archive: &Path, dest: &Path) -> Result<(), String> {
    require_gzip(archive)?;
    let st = Command::new("tar")
        .arg("-C")
        .arg(dest)
        .arg(format!("--use-compress-program={}", gzip_program()))
        .arg("-xf")
        .arg(archive)
        .status()
        .map_err(|e| format!("tar: {e}"))?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("tar extract exited {st}"))
    }
}

fn require_gzip(archive: &Path) -> Result<(), String> {
    let mut f = File::open(archive).map_err(|e| format!("{}: {e}", archive.display()))?;
    let mut magic = [0u8; 2];
    let n = f.read(&mut magic).map_err(|e| e.to_string())?;
    if n == 2 && magic == [0x1f, 0x8b] {
        Ok(())
    } else {
        Err("archive is not gzip".into())
    }
}

#[cfg(test)]
mod tests {
    use super::{apt_install, broken_packages, dpkg_arch, manual_packages, ManualPkg};
    use bia_mcp::Ctx;
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    #[test]
    fn manual_skips_auto_and_kernels() {
        let status = "\
Package: curl
Status: install ok installed
Version: 8.14.1-2
Architecture: arm64

Package: linux-image-lts
Status: install ok installed
Version: 6.12
Architecture: arm64

Package: libfoo
Status: install ok installed
Version: 1
Architecture: arm64

Package: half
Status: install ok unpacked
Version: 1
Architecture: arm64
";
        let extended = "\
Package: libfoo
Auto-Installed: 1

Package: curl
Auto-Installed: 0
";
        let got = manual_packages(status, extended);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "curl");
        assert_eq!(got[0].version, "8.14.1-2");
        assert_eq!(got[0].arch, "arm64");
    }

    #[test]
    fn dpkg_package_arch() {
        let status = "\
Package: bash
Architecture: all

Package: dpkg
Architecture: arm64
";
        assert_eq!(dpkg_arch(status), "arm64");
    }

    #[test]
    fn policy_origin_is_the_installed_version() {
        let text = "\
curl:
  Installed: 8.14.1-2
  Candidate: 9.0
  Version table:
     9.0 500
        500 http://example.test/debian sid/main arm64 Packages
 *** 8.14.1-2 500
        500 http://deb.debian.org/debian trixie/main arm64 Packages
";
        let got = super::origins_from_policy(text);
        assert_eq!(
            got.get("curl").map(String::as_str),
            Some("http://deb.debian.org/debian trixie/main")
        );
    }

    #[test]
    fn fold_archive_is_gzip() {
        let dir = std::env::temp_dir().join(format!("bia-carry-gz-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let base = dir.join("root");
        fs::create_dir_all(base.join("home/bia/files")).unwrap();
        fs::write(base.join("home/bia/files/hello.txt"), b"hello").unwrap();
        let meta = dir.join("meta");
        fs::create_dir_all(&meta).unwrap();
        fs::write(meta.join("manifest.json"), b"{}").unwrap();
        let mut m = super::Members::default();
        m.walk(&base, Path::new("home/bia"), None, &|_| true)
            .unwrap();
        m.write_list(&meta.join("members")).unwrap();
        let dest = dir.join("fold.tar.gz");
        super::tar_create(&meta, &base, &meta.join("members"), &dest).unwrap();
        let bytes = fs::read(&dest).unwrap();
        assert_eq!(&bytes[..2], &[0x1f, 0x8b]);
        let out = dir.join("out");
        fs::create_dir_all(&out).unwrap();
        super::tar_extract(&dest, &out).unwrap();
        assert_eq!(
            fs::read(out.join("home/bia/files/hello.txt")).unwrap(),
            b"hello"
        );
        assert_eq!(fs::read(out.join("manifest.json")).unwrap(), b"{}");
        let plain = dir.join("plain.tar");
        let st = std::process::Command::new("tar")
            .arg("-C")
            .arg(&base)
            .arg("-cf")
            .arg(&plain)
            .arg(".")
            .status()
            .unwrap();
        assert!(st.success());
        assert_eq!(
            super::tar_extract(&plain, &out).unwrap_err(),
            "archive is not gzip"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fold_packs_both_mcp_architectures() {
        let dir = std::env::temp_dir().join(format!("bia-carry-bins-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let src = dir.join("src/carry");
        for arch in ["aarch64", "x86_64"] {
            let bin = src.join("bin").join(arch);
            fs::create_dir_all(&bin).unwrap();
            fs::write(bin.join("bia-mcp-carry"), arch.as_bytes()).unwrap();
        }
        fs::write(
            src.join("mcp.json"),
            r#"{"command":{"aarch64":"bin/aarch64/bia-mcp-carry","x86_64":"bin/x86_64/bia-mcp-carry"}}"#,
        )
        .unwrap();
        let dst = dir.join("dst");
        let missed = super::copy_arch_bins(&dir.join("src"), &dst);
        assert!(missed.is_empty(), "{missed:?}");
        fs::copy(src.join("mcp.json"), dst.join("carry/mcp.json")).unwrap();
        assert_eq!(
            fs::read(dst.join("carry/bin/aarch64/bia-mcp-carry")).unwrap(),
            b"aarch64"
        );
        assert_eq!(
            fs::read(dst.join("carry/bin/x86_64/bia-mcp-carry")).unwrap(),
            b"x86_64"
        );
        assert!(super::missing_mcp_bins(&dst).is_empty());
        // Existing destination binaries must not be replaced by archive copies.
        fs::write(dst.join("carry/bin/aarch64/bia-mcp-carry"), b"system").unwrap();
        let missed = super::copy_arch_bins(&dir.join("src"), &dst);
        assert!(missed.is_empty(), "{missed:?}");
        assert_eq!(
            fs::read(dst.join("carry/bin/aarch64/bia-mcp-carry")).unwrap(),
            b"system"
        );
        assert_eq!(
            fs::read(dst.join("carry/bin/x86_64/bia-mcp-carry")).unwrap(),
            b"x86_64"
        );
        let _ = fs::remove_file(dst.join("carry/bin/x86_64/bia-mcp-carry"));
        assert_eq!(
            super::missing_mcp_bins(&dst),
            vec!["carry bin/x86_64/bia-mcp-carry".to_string()]
        );
        let missed = super::copy_arch_bins(&dir.join("src"), &dst);
        assert!(missed.is_empty(), "{missed:?}");
        assert_eq!(
            fs::read(dst.join("carry/bin/x86_64/bia-mcp-carry")).unwrap(),
            b"x86_64"
        );
        assert_eq!(
            fs::read(dst.join("carry/bin/aarch64/bia-mcp-carry")).unwrap(),
            b"system"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn notice_asks_for_repair_only_when_something_failed() {
        let clean = super::boot_notice("this boot restored from a carry archive", &[], &[]);
        assert_eq!(clean, "this boot restored from a carry archive");
        assert!(!clean.contains("Repair these yourself"));
        let dirty = super::boot_notice(
            "this boot restored from a carry archive",
            &["curl".into()],
            &["carry bin/x86_64/bia-mcp-carry".into()],
        );
        assert!(dirty.contains("packages that did not install: curl"));
        assert!(dirty.contains("Search the internet for each of these and download the .deb"));
        assert!(dirty.contains("binaries that were not copied: carry bin/x86_64/bia-mcp-carry"));
        assert!(dirty.contains("Repair these yourself now"));
        assert!(dirty.contains("Ask the user first only before a destructive step"));
    }

    /// Real dpkg/apt (run as root in a throwaway container):
    /// cargo test -p bia-mcp-carry -- --ignored apt_install_survives
    #[test]
    #[ignore = "installs packages; container only"]
    fn apt_install_survives_failing_and_chatty_scripts() {
        let dir = std::env::temp_dir().join(format!("bia-apt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let debs = dir.join("debs");
        std::fs::create_dir_all(&debs).unwrap();
        let build = |name: &str, postinst: &str| {
            let root = dir.join(name);
            std::fs::create_dir_all(root.join("DEBIAN")).unwrap();
            std::fs::write(
                root.join("DEBIAN/control"),
                format!("Package: {name}\nVersion: 1\nArchitecture: all\nMaintainer: t <t@t>\nDescription: t\n"),
            )
            .unwrap();
            let pi = root.join("DEBIAN/postinst");
            std::fs::write(&pi, format!("#!/bin/sh\nset -e\n{postinst}\n")).unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&pi, std::fs::Permissions::from_mode(0o755)).unwrap();
            let out = debs.join(format!("{name}_1_all.deb"));
            assert!(Command::new("dpkg-deb")
                .args(["--build", "--root-owner-group"])
                .arg(&root)
                .arg(&out)
                .status()
                .unwrap()
                .success());
        };
        build("biachatty", "echo hello | sed s/h/H/");
        build("biabroken", "echo broken >&2; exit 1");
        build("biagood", "true");
        let pkg = |n: &str| ManualPkg {
            name: n.into(),
            version: "1".into(),
            arch: "all".into(),
            origin: String::new(),
        };
        let failed = apt_install(
            &Ctx::console(),
            &[pkg("biabroken"), pkg("biachatty"), pkg("biagood")],
            &debs,
            &mut Vec::new(),
        );
        let inst = crate::debs::installed_at(Path::new("/"));
        let has = |n: &str| inst.iter().any(|(p, _, _)| p == n);
        assert_eq!(failed, ["biabroken"]);
        assert!(has("biachatty"), "a postinst that prints must not fail");
        assert!(has("biagood"));
        assert!(broken_packages().is_empty(), "nothing left half-configured");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apt_update_problems_and_silent_sources() {
        let dir = std::env::temp_dir().join(format!("bia-carry-sources-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("google-chrome.sources"), "### THIS FILE IS AUTOMATICALLY CONFIGURED ###\nX-Repolib-Name: Google Chrome\nTypes: deb\nURIs: https://dl.google.com/linux/chrome-stable/deb/\nSuites: stable\nComponents: main\nSigned-By: /usr/share/keyrings/google-chrome.gpg\n\nTypes: deb\nURIs: https://off.example/\nSuites: x\nEnabled: no\n").unwrap();
        fs::write(dir.join("docker.list"), "# docker\ndeb [arch=amd64 signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/debian trixie stable\ndeb-src https://src.example/ x main\n").unwrap();
        fs::write(
            dir.join("notes.txt"),
            "deb https://ignored.example/ x main\n",
        )
        .unwrap();
        let uris = super::enabled_sources(&dir);
        assert_eq!(
            uris,
            [
                "https://download.docker.com/linux/debian",
                "https://dl.google.com/linux/chrome-stable/deb/"
            ]
        );
        // all fetched, nothing wrong
        let fine = "Hit:1 http://deb.debian.org/debian trixie InRelease\nHit:2 https://download.docker.com/linux/debian trixie InRelease\nHit:3 https://dl.google.com/linux/chrome-stable/deb stable InRelease\nReading package lists...\n";
        assert!(super::apt_problems(fine, &uris).is_empty());
        // a key that does not verify: apt exits 0 with W: lines; chrome never named at all
        let bad = "Hit:1 http://deb.debian.org/debian trixie InRelease\nErr:2 https://download.docker.com/linux/debian trixie InRelease\n  The following signatures were invalid: EXPKEYSIG 7EA0A9C3F273FCD8\nW: An error occurred during the signature verification. The repository is not updated and the previous index files will be used.\nW: An error occurred during the signature verification. The repository is not updated and the previous index files will be used.\n";
        let p = super::apt_problems(bad, &uris);
        assert_eq!(p.len(), 3, "{p:?}");
        assert!(p[0].starts_with("Err:2 https://download.docker.com"));
        assert!(p[1].starts_with("W: An error occurred"));
        assert!(p[2].starts_with(
            "https://dl.google.com/linux/chrome-stable/deb/: apt did not fetch it at all"
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apt_status_lines() {
        assert_eq!(
            super::apt_status("dlstatus:1:50.0:Retrieving file 1 of 2"),
            Some((15, "Retrieving file 1 of 2".into()))
        );
        assert_eq!(
            super::apt_status("pmstatus:jq:100:Installed jq"),
            Some((100, "Installed jq".into()))
        );
        assert_eq!(
            super::apt_status("pmstatus:libc6:arm64:50:Unpacking libc6:arm64"),
            Some((65, "Unpacking libc6:arm64".into()))
        );
        assert_eq!(super::apt_status("pmerror:x.deb:20:failed"), None);
        assert_eq!(super::apt_status("Setting up jq (1.6) ..."), None);
    }

    #[test]
    fn unfold_keeps_every_image_mcp_file() {
        let dir = std::env::temp_dir().join(format!("bia-carry-image-mcps-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let live = dir.join("MCPs");
        // the image's lang MCP: a new catalog and binary
        fs::create_dir_all(live.join("lang/bin/x86_64")).unwrap();
        fs::write(live.join("lang/bin/x86_64/bia-mcp-lang"), b"new-bin").unwrap();
        fs::write(live.join("lang/catalog.json"), b"new-catalog").unwrap();
        fs::write(live.join("lang/mcp.json"), b"new-json").unwrap();
        let keep = super::keep_image_mcps_from(&live).unwrap();
        // the backup restored over it: older files, a stale binary, a file of its own
        fs::write(live.join("lang/catalog.json"), b"old-catalog").unwrap();
        fs::write(live.join("lang/mcp.json"), b"old-json").unwrap();
        fs::create_dir_all(live.join("lang/bin/aarch64")).unwrap();
        fs::write(live.join("lang/bin/aarch64/bia-mcp-lang"), b"old-bin").unwrap();
        fs::write(live.join("lang/notes.txt"), b"mine").unwrap();
        let ctx = bia_mcp::Ctx::console();
        super::put_back_image_mcps_into(&ctx, &keep.0, &live).unwrap();
        assert_eq!(
            fs::read(live.join("lang/catalog.json")).unwrap(),
            b"new-catalog"
        );
        assert_eq!(fs::read(live.join("lang/mcp.json")).unwrap(), b"new-json");
        assert_eq!(
            fs::read(live.join("lang/bin/x86_64/bia-mcp-lang")).unwrap(),
            b"new-bin"
        );
        assert!(!live.join("lang/bin/aarch64").exists());
        assert_eq!(fs::read(live.join("lang/notes.txt")).unwrap(), b"mine");
        drop(keep);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stashed_mcp_keeps_venv_symlinks() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("bia-carry-stash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let venv = dir.join("stash/google-workspace/.venv");
        fs::create_dir_all(venv.join("bin")).unwrap();
        fs::create_dir_all(venv.join("lib/python3.11/site-packages")).unwrap();
        fs::write(venv.join("lib/python3.11/site-packages/x.py"), b"x").unwrap();
        fs::write(venv.join("pyvenv.cfg"), b"home = /usr/bin").unwrap();
        symlink("/usr/bin/python3", venv.join("bin/python3")).unwrap();
        symlink("python3", venv.join("bin/python")).unwrap();
        symlink("lib", venv.join("lib64")).unwrap();
        // the fold already restored a copy; the stash replaces it
        let live = dir.join("MCPs");
        fs::create_dir_all(live.join("google-workspace/.venv")).unwrap();
        let ctx = bia_mcp::Ctx::console();
        super::restore_stashed_mcps_into(&ctx, &dir.join("stash"), &live).unwrap();
        let out = live.join("google-workspace/.venv");
        assert_eq!(
            fs::read_link(out.join("bin/python3")).unwrap(),
            Path::new("/usr/bin/python3")
        );
        assert_eq!(
            fs::read_link(out.join("bin/python")).unwrap(),
            Path::new("python3")
        );
        assert_eq!(fs::read_link(out.join("lib64")).unwrap(), Path::new("lib"));
        assert_eq!(
            fs::read(out.join("lib/python3.11/site-packages/x.py")).unwrap(),
            b"x"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fold_packs_the_whole_home() {
        let dir = std::env::temp_dir().join(format!("bia-carry-home-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let home = dir.join("home/bia");
        fs::create_dir_all(home.join("files/telegram")).unwrap();
        fs::write(home.join("files/telegram/ferogram.session"), b"session").unwrap();
        fs::create_dir_all(home.join("files/whatsapp")).unwrap();
        fs::write(home.join("files/whatsapp/whatsapp.db"), b"wa-session").unwrap();
        fs::create_dir_all(home.join("model")).unwrap();
        fs::write(home.join("model/weights.gguf"), b"model").unwrap();
        fs::create_dir_all(home.join("files/carry")).unwrap();
        let archive = home.join("files/carry/fold.tar.gz");
        fs::write(&archive, b"old-archive").unwrap();
        let mut m = super::Members::default();
        m.walk(&dir, Path::new("home/bia"), Some(&archive), &|_| true)
            .unwrap();
        let has = |p: &str| m.list.iter().any(|x| x == Path::new(p));
        assert!(has("home/bia/files/telegram/ferogram.session"));
        assert!(has("home/bia/files/whatsapp/whatsapp.db"));
        assert!(has("home/bia/model/weights.gguf"));
        assert!(has("home/bia/files/carry"));
        assert!(!has("home/bia/files/carry/fold.tar.gz"));
        assert_eq!(m.files, 3);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn links_into_the_home_come_back() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("bia-carry-links-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        // the folded machine
        let old = dir.join("old");
        let sys = old.join("home/bia/files/system");
        fs::create_dir_all(sys.join("apt/sources.list.d")).unwrap();
        fs::write(sys.join("apt/sources.list.d/docker.list"), b"deb docker").unwrap();
        fs::create_dir_all(sys.join("nginx")).unwrap();
        fs::write(sys.join("nginx/site.conf"), b"server {}").unwrap();
        fs::create_dir_all(old.join("home/bia/files/debs")).unwrap();
        fs::create_dir_all(old.join("etc/apt")).unwrap();
        fs::create_dir_all(old.join("etc/nginx/sites-enabled")).unwrap();
        fs::create_dir_all(old.join("usr/local/sbin")).unwrap();
        fs::create_dir_all(old.join("var/lib/a/b/c")).unwrap();
        symlink(
            "/home/bia/files/system/apt/sources.list.d",
            old.join("etc/apt/sources.list.d"),
        )
        .unwrap();
        symlink(
            "/home/bia/files/system/nginx/site.conf",
            old.join("etc/nginx/sites-enabled/site.conf"),
        )
        .unwrap();
        symlink("/home/bia/files/gone", old.join("usr/local/sbin/gone")).unwrap();
        symlink("/home/bia/files/debs", old.join("srv")).unwrap(); // a root itself: left alone
        symlink("/home/bia/files/../../etc/shadow", old.join("etc/escape")).unwrap();
        symlink("/usr/bin/python3", old.join("etc/python")).unwrap();
        symlink("/home/bia/files/system", old.join("var/lib/a/b/c/deep")).unwrap(); // below the depth
        let found = super::links_at(&old);
        assert_eq!(
            found,
            vec![
                (
                    "etc/apt/sources.list.d".to_string(),
                    "/home/bia/files/system/apt/sources.list.d".to_string()
                ),
                (
                    "etc/nginx/sites-enabled/site.conf".to_string(),
                    "/home/bia/files/system/nginx/site.conf".to_string()
                ),
                (
                    "usr/local/sbin/gone".to_string(),
                    "/home/bia/files/gone".to_string()
                ),
            ]
        );
        let manifest = serde_json::json!({"links": [
            {"path": "etc/apt/sources.list.d", "target": "/home/bia/files/system/apt/sources.list.d"},
            {"path": "etc/nginx/sites-enabled/site.conf", "target": "/home/bia/files/system/nginx/site.conf"},
            {"path": "usr/local/sbin/gone", "target": "/home/bia/files/gone"},
            {"path": "etc/../boot/x", "target": "/home/bia/files/system"},
            {"path": "boot/x", "target": "/home/bia/files/system"},
            {"path": "etc/x", "target": "/etc/shadow"},
        ]});
        let links = super::manifest_links(&manifest);
        assert_eq!(links.len(), 3);
        // the new image, home not restored yet; the extracted archive is the old tree
        let new = dir.join("new");
        fs::create_dir_all(new.join("etc/apt/sources.list.d")).unwrap();
        fs::write(new.join("etc/apt/sources.list.d/image.list"), b"deb image").unwrap();
        fs::write(new.join("etc/apt/sources.list.d/docker.list"), b"deb stale").unwrap();
        let ctx = bia_mcp::Ctx::console();
        let failed = super::restore_links(&ctx, &links, &old, &new);
        assert_eq!(failed, vec!["/usr/local/sbin/gone".to_string()]);
        let apt = new.join("etc/apt/sources.list.d");
        assert_eq!(
            fs::read_link(&apt).unwrap(),
            Path::new("/home/bia/files/system/apt/sources.list.d")
        );
        let live = new.join("home/bia/files/system/apt/sources.list.d");
        assert_eq!(fs::read(live.join("docker.list")).unwrap(), b"deb docker");
        assert_eq!(fs::read(live.join("image.list")).unwrap(), b"deb image");
        assert_eq!(
            fs::read(new.join("home/bia/files/system/nginx/site.conf")).unwrap(),
            b"server {}"
        );
        assert!(
            fs::symlink_metadata(new.join("etc/nginx/sites-enabled/site.conf"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(fs::symlink_metadata(new.join("usr/local/sbin/gone")).is_err());
        // again, with the home in place: nothing changes
        assert_eq!(
            super::restore_links(&ctx, &links[..2], &old, &new),
            Vec::<String>::new()
        );
        assert_eq!(fs::read(live.join("docker.list")).unwrap(), b"deb docker");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn own_system_files_are_carried() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("bia-carry-custom-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let old = dir.join("old");
        let put = |rel: &str, body: &str| {
            let p = old.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, body).unwrap();
        };
        put("etc/apt/sources.list", "deb debian changed");
        put("etc/apt/sources.list.d/docker.list", "deb docker");
        put("etc/apt/keyrings/docker.asc", "key");
        put(
            "etc/apt/sources.list.d/google-chrome.sources",
            "Signed-By: /usr/share/keyrings/google-chrome.gpg",
        );
        put("usr/share/keyrings/google-chrome.gpg", "chrome key");
        put(
            "usr/share/keyrings/debian-archive-keyring.gpg",
            "debian's own",
        );
        put("etc/nginx/nginx.conf", "stock");
        put("etc/nginx/fastcgi.conf", "edited");
        put("etc/nginx/sites-available/market", "server {}");
        put("etc/nginx/ssl/privkey.pem", "secret");
        put("etc/passwd", "root");
        put("etc/.updated", "systemd's own marker");
        put("etc/hostname", "box");
        put("etc/systemd/system/own.service", "[Unit]");
        put("etc/motd", "image motd");
        put("usr/local/sbin/biamarket-backup", "#!/bin/sh");
        put("usr/local/sbin/bia-agent", "image binary");
        put("usr/local/lib/bia/new-helper", "x");
        put("opt/tool/run", "tool");
        put("opt/google/chrome/chrome", "pkg");
        put("srv/www/index.html", "hi");
        put("home/bia/files/system/site", "s");
        symlink("../sites-available/market", {
            fs::create_dir_all(old.join("etc/nginx/sites-enabled")).unwrap();
            old.join("etc/nginx/sites-enabled/market")
        })
        .unwrap();
        symlink(
            "/home/bia/files/system/site",
            old.join("etc/nginx/sites-enabled/linked"),
        )
        .unwrap();
        let sha = |rel: &str| super::sha256_of(&old.join(rel)).unwrap();
        // the image had: sources.list (other text), motd (same), bia-agent
        fs::write(
            old.join("etc/bia-image-files"),
            format!("{}  etc/apt/sources.list\n{}  etc/motd\n-  usr/local/sbin/bia-agent\n-  etc/bia-image-files\n", "0".repeat(64), sha("etc/motd")),
        )
        .unwrap();
        fs::create_dir_all(old.join("var/lib/dpkg/info")).unwrap();
        fs::write(
            old.join("var/lib/dpkg/info/nginx.list"),
            "/etc/nginx\n/etc/nginx/nginx.conf\n/etc/nginx/fastcgi.conf\n",
        )
        .unwrap();
        fs::write(
            old.join("var/lib/dpkg/info/chrome.list"),
            "/opt/google/chrome/chrome\n",
        )
        .unwrap();
        fs::write(
            old.join("var/lib/dpkg/info/debian-archive-keyring.list"),
            "/usr/share/keyrings/debian-archive-keyring.gpg\n",
        )
        .unwrap();
        let md5 = |rel: &str| super::md5_of(&old.join(rel)).unwrap();
        fs::write(
            old.join("var/lib/dpkg/status"),
            format!("Package: nginx\nStatus: install ok installed\nConffiles:\n /etc/nginx/nginx.conf {}\n /etc/nginx/fastcgi.conf 00000000000000000000000000000000\nDescription: x\n", md5("etc/nginx/nginx.conf")),
        )
        .unwrap();
        let mut m = super::Members::default();
        m.file(&old, "etc/hostname");
        let c = super::custom_members(&old, &mut m);
        assert_eq!(
            c.carried,
            vec![
                "etc/apt/keyrings/docker.asc",
                "etc/apt/sources.list.d/docker.list",
                "etc/apt/sources.list.d/google-chrome.sources",
                "etc/nginx/fastcgi.conf",
                "etc/nginx/sites-available/market",
                "etc/nginx/sites-enabled/market",
                "etc/nginx/ssl/privkey.pem",
                "opt/tool/run",
                "srv/www/index.html",
                "usr/local/sbin/biamarket-backup",
                "usr/share/keyrings/google-chrome.gpg",
            ]
        );
        assert_eq!(c.left_out, vec!["etc/apt/sources.list"]);
        assert!(m.list.iter().any(|p| p == Path::new("opt/tool/run")));
        // an image without the list: only the apt sources and keys
        fs::remove_file(old.join("etc/bia-image-files")).unwrap();
        let c2 = super::custom_members(&old, &mut super::Members::default());
        assert_eq!(
            c2.carried,
            vec![
                "etc/apt/keyrings/docker.asc",
                "etc/apt/sources.list.d/docker.list",
                "etc/apt/sources.list.d/google-chrome.sources",
                "usr/share/keyrings/google-chrome.gpg",
            ]
        );
        assert!(c2.left_out.is_empty());

        // unfold on a new system that ships opt/tool/run itself
        let manifest = serde_json::json!({"custom": c.carried, "left_out": c.left_out});
        let mut custom = super::manifest_custom(&manifest);
        assert_eq!(custom.len(), 11);
        assert!(super::manifest_custom(&serde_json::json!({"custom": ["etc/passwd", "boot/x", "etc/../x", "/etc/x", "etc/systemd/system/a.service"]})).is_empty());
        custom.push("etc/never-folded".into());
        let new = dir.join("new");
        fs::create_dir_all(new.join("etc/nginx")).unwrap();
        fs::write(new.join("etc/nginx/fastcgi.conf"), "fresh from the package").unwrap();
        let image: std::collections::HashMap<String, String> =
            [("opt/tool/run".to_string(), String::new())].into();
        let ctx = bia_mcp::Ctx::console();
        let first = super::apply_custom(
            &ctx,
            &old,
            &new,
            &custom,
            &image,
            super::Mode::Update,
            &|r| super::custom_before_apt(r),
        );
        assert!(first.is_empty());
        assert_eq!(
            fs::read(new.join("etc/apt/sources.list.d/docker.list")).unwrap(),
            b"deb docker"
        );
        // the key of a source goes back with it, before apt
        assert_eq!(
            fs::read(new.join("usr/share/keyrings/google-chrome.gpg")).unwrap(),
            b"chrome key"
        );
        assert!(!new.join("usr/local/sbin/biamarket-backup").exists());
        let rest = super::apply_custom(
            &ctx,
            &old,
            &new,
            &custom,
            &image,
            super::Mode::Update,
            &|r| !super::custom_before_apt(r),
        );
        assert_eq!(rest, vec!["opt/tool/run".to_string()]);
        assert_eq!(
            fs::read(new.join("etc/nginx/fastcgi.conf")).unwrap(),
            b"edited"
        );
        assert_eq!(
            fs::read(new.join("usr/local/sbin/biamarket-backup")).unwrap(),
            b"#!/bin/sh"
        );
        assert_eq!(
            fs::read_link(new.join("etc/nginx/sites-enabled/market")).unwrap(),
            Path::new("../sites-available/market")
        );
        assert!(!new.join("opt/tool/run").exists());
        let note = super::not_kept_note(&rest);
        assert!(note.contains("/opt/tool/run") && note.contains("files/system"));
        // apply_etc leaves the custom ones alone
        let etc = dir.join("etc2");
        let set: std::collections::HashSet<String> = custom.iter().cloned().collect();
        super::apply_etc_into(&old.join("etc"), &etc, super::Mode::Update, &set).unwrap();
        assert!(etc.join("hostname").exists());
        assert!(!etc.join("nginx/fastcgi.conf").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn accounts_are_merged_not_copied() {
        let old_passwd = "root:x:0:0:root:/root:/bin/bash\nbia:x:1000:1000::/home/bia:/bin/bash\npostgres:x:105:110:PostgreSQL:/var/lib/postgresql:/bin/bash\nanna:x:1001:1001:Anna:/home/anna:/bin/bash\nevil:x:1002:1002::/home/evil:-rf\n-bad:x:1003:1003::/home/b:/bin/sh\n";
        let old_group = "root:x:0:\nbia:x:1000:\ndocker:x:990:bia,ghost\npostgres:x:110:\nanna:x:1001:\nsudo:x:27:bia,anna\n";
        let old_shadow = "root:$y$rootpw:19000:0:99999:7:::\nbia:!:19000::::::\nanna:$y$annapw:19000::::::\npostgres:!:19000::::::\n";
        let new_passwd = "root:x:0:0:root:/root:/bin/bash\nbia:x:1000:1000::/home/bia:/bin/bash\nnewsvc:x:105:105::/nonexistent:/usr/sbin/nologin\n";
        let new_group = "root:x:0:\nbia:x:1000:\nsudo:x:27:bia\nnewsvc:x:105:\n";
        let new_shadow = "root:*:19000::::::\nbia:!:19000::::::\n";
        let plan = super::accounts_plan(
            (old_passwd, old_group, old_shadow),
            (new_passwd, new_group, new_shadow),
        );
        let lines: Vec<String> = plan.iter().map(|c| c.join(" ")).collect();
        assert_eq!(
            lines,
            vec![
                "groupadd -r -g 990 docker",
                "groupadd -r -g 110 postgres",
                "groupadd -g 1001 anna",
                // uid 105 is taken by the new image's own account: another id, same name
                "useradd -M -r -g postgres -d /var/lib/postgresql -s /bin/bash -c PostgreSQL postgres",
                "useradd -M -u 1001 -g anna -d /home/anna -s /bin/bash -c Anna anna",
                "usermod -p $y$annapw anna",
                "gpasswd -a bia docker",
                "gpasswd -a anna sudo",
                "usermod -p $y$rootpw root",
            ]
        );
        // nothing to do on the same system
        assert!(super::accounts_plan(
            (new_passwd, new_group, new_shadow),
            (new_passwd, new_group, new_shadow)
        )
        .is_empty());
    }

    #[test]
    fn linked_data_keeps_its_owner() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let dir = std::env::temp_dir().join(format!("bia-carry-owner-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for side in ["stage", "live"] {
            let d = dir.join(side).join("home/bia/files/system/db");
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("data"), b"x").unwrap();
        }
        let staged = dir.join("stage/home/bia/files/system/db");
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(staged.join("data"), fs::Permissions::from_mode(0o600)).unwrap();
        let root_user = unsafe { libc::geteuid() } == 0;
        if root_user {
            std::os::unix::fs::chown(&staged, Some(70), Some(70)).unwrap();
            std::os::unix::fs::chown(staged.join("data"), Some(70), Some(70)).unwrap();
        }
        super::restore_owners(
            &dir.join("stage"),
            Path::new("/home/bia/files/system/db"),
            &dir.join("live"),
        );
        let live = dir.join("live/home/bia/files/system/db");
        assert_eq!(fs::metadata(&live).unwrap().mode() & 0o777, 0o700);
        assert_eq!(
            fs::metadata(live.join("data")).unwrap().mode() & 0o777,
            0o600
        );
        if root_user {
            assert_eq!(fs::metadata(live.join("data")).unwrap().uid(), 70);
            // the rest of the home goes to its owner, the linked data does not
            fs::write(dir.join("live/home/bia/files/other"), b"y").unwrap();
            std::os::unix::fs::chown(dir.join("live/home/bia/files/other"), Some(71), Some(71))
                .unwrap();
            let home = dir.join("live/home/bia");
            let mut cmd = Command::new("find");
            cmd.arg(&home).arg("(").arg("-path").arg(&live).args([
                ")", "-prune", "-o", "-exec", "chown", "-h", "72:72", "{}", "+",
            ]);
            assert!(cmd.status().unwrap().success());
            assert_eq!(
                fs::metadata(dir.join("live/home/bia/files/other"))
                    .unwrap()
                    .uid(),
                72
            );
            assert_eq!(fs::metadata(live.join("data")).unwrap().uid(), 70);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_home_keeps_its_owners() {
        use std::os::unix::fs::{chown, MetadataExt, PermissionsExt};
        let dir = std::env::temp_dir().join(format!("bia-carry-owners-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (staged, home) = (dir.join("stage/home/bia"), dir.join("root/home/bia"));
        for base in [&staged, &home] {
            fs::create_dir_all(base.join("files/pg")).unwrap();
            fs::create_dir_all(base.join("files/state")).unwrap();
            fs::write(base.join("files/pg/base"), b"db").unwrap();
            fs::write(base.join("files/state/ca.key"), b"key").unwrap();
            fs::write(base.join("bia.toml"), b"t").unwrap();
        }
        fs::create_dir_all(home.join("MCPs/web")).unwrap();
        fs::write(home.join("MCPs/web/new-in-image"), b"n").unwrap();
        fs::create_dir_all(home.join("files/moved")).unwrap();
        fs::write(home.join("files/moved/x"), b"m").unwrap();
        fs::set_permissions(staged.join("files/pg"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(
            staged.join("files/state/ca.key"),
            fs::Permissions::from_mode(0o600),
        )
        .unwrap();
        let etc = dir.join("root/etc");
        fs::create_dir_all(&etc).unwrap();
        fs::write(
            etc.join("passwd"),
            "root:x:0:0::/root:/bin/sh\nbia:x:1000:1000::/home/bia:/bin/bash\n",
        )
        .unwrap();
        let same =
            serde_json::json!({"accounts": {"passwd": "bia:x:1000:1000::/home/bia:/bin/bash\n"}});
        let other =
            serde_json::json!({"accounts": {"passwd": "bia:x:1001:1001::/home/bia:/bin/bash\n"}});
        assert_eq!(
            super::same_bia(&same, &dir.join("root")),
            Some((1000, 1000))
        );
        assert_eq!(super::same_bia(&other, &dir.join("root")), None);
        assert_eq!(
            super::same_bia(&serde_json::json!({}), &dir.join("root")),
            None
        );
        let root_user = unsafe { libc::geteuid() } == 0;
        if root_user {
            chown(staged.join("files/pg"), Some(70), Some(70)).unwrap();
            chown(staged.join("files/pg/base"), Some(70), Some(70)).unwrap();
            chown(staged.join("bia.toml"), Some(1000), Some(1000)).unwrap();
            chown(home.join("files/moved/x"), Some(55), Some(55)).unwrap();
        }
        super::settle_owners(&staged, &home, (1000, 1000), &[home.join("files/moved")]);
        let uid = |p: &str| fs::metadata(home.join(p)).unwrap().uid();
        let mode = |p: &str| fs::metadata(home.join(p)).unwrap().mode() & 0o777;
        assert_eq!(mode("files/pg"), 0o700);
        assert_eq!(mode("files/state/ca.key"), 0o600);
        if root_user {
            assert_eq!((uid("files/pg"), uid("files/pg/base")), (70, 70));
            assert_eq!(uid("files/state/ca.key"), 0);
            assert_eq!(uid("bia.toml"), 1000);
            assert_eq!(uid("MCPs/web/new-in-image"), 1000);
            assert_eq!(uid("files/moved/x"), 55);
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enabled_own_units_come_back() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("bia-carry-units-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let src = dir.join("staged-etc");
        let wants = src.join("systemd/system/timers.target.wants");
        fs::create_dir_all(&wants).unwrap();
        fs::write(src.join("systemd/system/backup.timer"), b"[Timer]").unwrap();
        symlink(
            "/etc/systemd/system/backup.timer",
            wants.join("backup.timer"),
        )
        .unwrap();
        symlink(
            "/usr/lib/systemd/system/docker.service",
            wants.join("docker.service"),
        )
        .unwrap();
        symlink("/etc/systemd/system/kept.timer", wants.join("kept.timer")).unwrap();
        symlink("/dev/null", src.join("systemd/system/masked.service")).unwrap();
        symlink("/etc/passwd", src.join("hostname-link")).unwrap();
        let dest = dir.join("etc");
        fs::create_dir_all(dest.join("systemd/system/timers.target.wants")).unwrap();
        symlink(
            "/usr/lib/systemd/system/image.timer",
            dest.join("systemd/system/timers.target.wants/kept.timer"),
        )
        .unwrap();
        super::apply_etc_into(&src, &dest, super::Mode::Update, &Default::default()).unwrap();
        let link = |p: &str| fs::read_link(dest.join(p)).ok();
        assert_eq!(
            fs::read(dest.join("systemd/system/backup.timer")).unwrap(),
            b"[Timer]"
        );
        assert_eq!(
            link("systemd/system/timers.target.wants/backup.timer").unwrap(),
            Path::new("/etc/systemd/system/backup.timer")
        );
        assert_eq!(
            link("systemd/system/masked.service").unwrap(),
            Path::new("/dev/null")
        );
        assert_eq!(
            link("systemd/system/timers.target.wants/kept.timer").unwrap(),
            Path::new("/usr/lib/systemd/system/image.timer")
        );
        assert!(link("systemd/system/timers.target.wants/docker.service").is_none());
        assert!(link("hostname-link").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn earlier_backups_stop_a_fold_until_asked() {
        let dir = std::env::temp_dir().join(format!("bia-carry-old-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let files = dir.join("home/bia/files");
        fs::create_dir_all(files.join("carry")).unwrap();
        fs::create_dir_all(files.join("drive")).unwrap();
        fs::write(files.join("notes.txt"), b"not a backup").unwrap();
        assert!(
            super::refuse_old_backups(&dir, None, "carry_fold").is_ok(),
            "nothing to ask about"
        );
        fs::write(
            files.join("carry/fold-1.unfold-4821.tar.gz"),
            vec![0u8; 3000],
        )
        .unwrap();
        fs::write(files.join("carry/old.tar.gz"), vec![0u8; 1000]).unwrap();
        fs::write(files.join("drive/home.unfold-99.tar.gz"), vec![0u8; 2000]).unwrap();
        fs::write(
            files.join("drive/photos.tar.gz"),
            b"someone's own tar, not a fold",
        )
        .unwrap();
        let old = super::old_backups(&dir, None);
        assert_eq!(old.len(), 3, "{old:?}");
        assert!(
            old[0].0.ends_with("carry/fold-1.unfold-4821.tar.gz"),
            "biggest first"
        );
        let e = super::refuse_old_backups(&dir, None, "carry_fly").unwrap_err();
        assert!(
            e.contains("3 earlier backup(s), 6.0 KB")
                && e.contains("files/carry/old.tar.gz")
                && e.contains(
                    "then call carry_fly again; or call carry_fly with include_backups=true"
                ),
            "{e}"
        );
        // the update started at the console says what root types there
        let e =
            super::refuse_old_backups_as(&dir, None, "type /update again", "type /update backups")
                .unwrap_err();
        assert!(
            e.contains("then type /update again; or type /update backups to pack them in as well"),
            "{e}"
        );
        // the archive being written is not an earlier backup
        let dest = files.join("carry/old.tar.gz");
        assert_eq!(super::old_backups(&dir, Some(&dest)).len(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn busy_errors_are_recognized() {
        let busy = std::io::Error::from_raw_os_error(libc::ETXTBSY as i32);
        assert!(super::text_file_busy(&busy));
        let ebusy = std::io::Error::from_raw_os_error(libc::EBUSY as i32);
        assert!(super::text_file_busy(&ebusy));
        let other = std::io::Error::from_raw_os_error(libc::EPERM as i32);
        assert!(!super::text_file_busy(&other));
    }

    #[test]
    fn archive_name_carries_unfolded_size() {
        let named =
            super::named_with_unfolded(Path::new("/home/bia/files/carry/fold-10.tar.gz"), 4821);
        assert_eq!(named.file_name().unwrap(), "fold-10.unfold-4821.tar.gz");
        assert_eq!(super::unfolded_size(&named), Some(4821));
        let again = super::named_with_unfolded(&named, 9);
        assert_eq!(again.file_name().unwrap(), "fold-10.unfold-9.tar.gz");
        assert_eq!(super::unfolded_size(Path::new("fold-10.tar.gz")), None);
        assert_eq!(
            super::unfolded_size(Path::new("backup.unfold-12.tar")),
            None
        );
        assert_eq!(
            super::unfolded_size(Path::new("x.unfold-12-y.tar.gz")),
            None
        );
    }

    #[test]
    fn fold_space_refuses_without_force() {
        let dir = std::env::temp_dir().join(format!("bia-carry-space-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let err = super::guard_space("fold", u64::MAX, &dir, &dir, false, Some("carry_fold"))
            .unwrap_err();
        assert!(err.contains("not enough free space to fold"), "{err}");
        assert!(err.contains("the folder is"));
        assert!(err.contains("Ask the user"));
        assert!(err.contains("carry_fold"));
        assert!(err.contains("force=true"));
        super::guard_space("fold", u64::MAX, &dir, &dir, true, Some("carry_fold")).unwrap();
        if unsafe { libc::geteuid() } != 0 {
            let err =
                super::fold_into(&bia_mcp::Ctx::console(), &dir.join("x.tar.gz")).unwrap_err();
            assert!(err.contains("must run as root"), "{err}");
            let err = super::unfold_file(
                &bia_mcp::Ctx::console(),
                &dir.join("x.tar.gz"),
                super::Mode::Restore,
            )
            .unwrap_err();
            assert!(err.contains("must run as root"), "{err}");
        }
        let unfold =
            super::guard_space("unfold", u64::MAX, &dir, &dir, false, Some("carry_unfold"))
                .unwrap_err();
        assert!(unfold.contains("when unpacked"), "{unfold}");
        assert!(unfold.contains("carry_unfold"));
        assert!(unfold.contains("force=true"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_daily_archive_survives_an_accident() {
        let t = std::env::temp_dir().join(format!("bia-daily-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let (base, dir) = (t.join("root"), t.join("bia-archive"));
        let home = base.join("home/bia");
        for (f, text) in [
            ("secrets/key", "k"),
            ("MCPs/my-crm/data.db", "480 clients"),
            ("files/notes/rules.md", "r"),
            ("files/tmp/junk", "j"),
            ("files/carry/old.tar.gz", "o"),
            ("model/weights.gguf", "m"),
            ("bia.toml", "t"),
        ] {
            fs::create_dir_all(home.join(f).parent().unwrap()).unwrap();
            fs::write(home.join(f), text).unwrap();
        }
        let ctx = Ctx::console();
        let fold = |reserve, replace| super::fold_daily_at(&ctx, &base, &dir, reserve, replace);
        let names = |a: &Path| {
            let out = Command::new("tar").arg("-tzf").arg(a).output().unwrap();
            assert!(out.status.success());
            String::from_utf8(out.stdout).unwrap()
        };
        fold(0, false).unwrap();
        let first = super::daily_archive(&dir).unwrap();
        let has = names(&first);
        for f in [
            "secrets/key",
            "MCPs/my-crm/data.db",
            "files/notes/rules.md",
            "bia.toml",
        ] {
            assert!(has.contains(&format!("home/bia/{f}\n")), "{f}: {has}");
        }
        for f in ["junk", "old.tar.gz", "weights.gguf"] {
            assert!(!has.contains(f), "{f}: {has}");
        }
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&first).unwrap().permissions().mode() & 0o777,
            0o600
        );

        // the next day: one archive, the new one
        fs::write(home.join("files/notes/more.md"), "more").unwrap();
        fold(0, false).unwrap();
        let second = super::daily_archive(&dir).unwrap();
        assert!(names(&second).contains("more.md"));
        let count = fs::read_dir(&dir).unwrap().count();
        assert_eq!(count, 2, "the archive and its index");

        // the accident, with an empty folder made again
        fs::remove_dir_all(home.join("MCPs")).unwrap();
        fs::remove_dir_all(home.join("secrets")).unwrap();
        fs::create_dir_all(home.join("secrets")).unwrap();
        let e = fold(0, false).unwrap_err();
        assert!(e.contains("MCPs/my-crm") && e.contains("secrets"), "{e}");
        assert!(names(&second).contains("data.db"));
        // a full disk keeps the last one too
        assert!(fold(u64::MAX / 2, true)
            .unwrap_err()
            .contains("The last one stays"));
        assert!(second.exists());
        fold(0, true).unwrap();
        assert!(!names(&super::daily_archive(&dir).unwrap()).contains("data.db"));
        let _ = fs::remove_dir_all(&t);
    }
}
