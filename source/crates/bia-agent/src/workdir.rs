//! Where shell commands start: an empty folder of their own, outside /home/bia.
//!
//! The shell expands a loose `*` in the folder it starts in. With /home/bia as that folder,
//! `rm -rf /home/bia/files/tmp/sc *` (a stray space, as root) deleted a bia's MCPs, secrets,
//! notes and memory. In an empty folder it matches nothing. Each command gets a new one: a
//! shared folder would fill up and give `*` something to match again.

use std::os::unix::fs::{chown, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// On disk (a clone or a download may land here), not in RAM; the second is for a disk that
/// is full or read-only: commands must still run to repair it.
const BASES: [&str; 2] = ["/var/tmp/bia-cwd", "/run/bia-cwd"];

/// Files a command left behind stay this long.
const KEEP: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);

/// A new empty folder for the command `id`, owned by `owner` (uid, gid; None: root's).
pub fn make(id: &str, owner: Option<(u32, u32)>) -> Result<PathBuf, String> {
    make_in(&BASES.map(PathBuf::from), id, owner)
}

fn make_in(bases: &[PathBuf], id: &str, owner: Option<(u32, u32)>) -> Result<PathBuf, String> {
    let mut why = String::new();
    for base in bases {
        match new_in(base, id, owner) {
            Ok(d) => return Ok(d),
            Err(e) => why = format!("{}: {e}", base.display()),
        }
    }
    Err(format!(
        "no empty folder to start in ({why}); pass cwd=<folder> to run it"
    ))
}

fn new_in(base: &Path, id: &str, owner: Option<(u32, u32)>) -> std::io::Result<PathBuf> {
    let _ = std::fs::create_dir(base);
    // /var/tmp is everyone's: a link or a folder someone else put there is not ours to use
    let m = std::fs::symlink_metadata(base)?;
    if !m.is_dir() || m.uid() != unsafe { libc::geteuid() } {
        return Err(std::io::Error::other("not a folder of ours"));
    }
    std::fs::set_permissions(base, std::fs::Permissions::from_mode(0o755))?;
    sweep(base);
    let id: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    for n in 1..10_000 {
        let dir = base.join(if n == 1 {
            id.clone()
        } else {
            format!("{id}-{n}")
        });
        match std::fs::create_dir(&dir) {
            Ok(()) => {
                std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755))?;
                if let Some((uid, gid)) = owner {
                    chown(&dir, Some(uid), Some(gid))?;
                }
                return Ok(dir);
            }
            // what an earlier command left there stays its own
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("too many folders"))
}

/// The command ended: its folder goes if it is still empty. Files left in it stay
/// for KEEP: the returned note names them.
pub fn done(dir: &Path) -> Option<String> {
    // a program it left running still has it as its folder
    if in_use(dir) || std::fs::remove_dir(dir).is_ok() {
        return None;
    }
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let more = names.len().saturating_sub(8);
    names.truncate(8);
    if names.is_empty() {
        return None;
    }
    Some(format!(
        "[files left in {}: {}{}; deleted after 7 days: move what you need under /home/bia/files]",
        dir.display(),
        names.join(", "),
        if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        }
    ))
}

/// Folders from commands that ended long ago, unless a program still runs in one. (/var/tmp's own
/// cleanup skips them, tmpfiles.d/bia.conf: it would not see such a program.)
fn sweep(base: &Path) {
    for e in std::fs::read_dir(base).into_iter().flatten().flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > KEEP));
        if old && !in_use(&e.path()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

fn in_use(dir: &Path) -> bool {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().as_encoded_bytes()[0].is_ascii_digit())
        .any(|e| std::fs::read_link(e.path().join("cwd")).is_ok_and(|c| c.starts_with(dir)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn base(name: &str) -> PathBuf {
        let b = std::env::temp_dir().join(format!("bia-cwd-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&b);
        b
    }

    #[test]
    fn a_loose_star_matches_nothing() {
        let b = base("star");
        let home = base("star-home");
        std::fs::create_dir_all(home.join("tmp")).unwrap();
        for f in ["tmp/sc1", "secrets", "MCPs"] {
            std::fs::write(home.join(f), "x").unwrap();
        }
        let dir = make_in(&[b.clone()], "j1", None).unwrap();
        // the accident: a space before the star
        let st = Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("rm -rf {}/tmp/sc *", home.display()))
            .current_dir(&dir)
            .status()
            .unwrap();
        assert!(st.success());
        assert!(home.join("secrets").exists() && home.join("MCPs").exists());
        assert_eq!(done(&dir), None);
        assert!(!dir.exists(), "an empty folder goes with its command");
        let _ = std::fs::remove_dir_all(&b);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn left_files_stay_and_are_named_and_the_next_folder_is_new() {
        let b = base("left");
        let dir = make_in(&[b.clone()], "j2", None).unwrap();
        std::fs::write(dir.join("out.csv"), "x").unwrap();
        let note = done(&dir).unwrap();
        assert!(
            note.contains("out.csv") && note.contains(dir.to_str().unwrap()),
            "{note}"
        );
        assert!(dir.join("out.csv").exists());
        let next = make_in(&[b.clone()], "j2", None).unwrap(); // ids start again after a boot
        assert_ne!(next, dir);
        assert_eq!(std::fs::read_dir(&next).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn old_folders_go_and_recent_ones_stay() {
        let b = base("old");
        let (old, new) = (
            make_in(&[b.clone()], "j5", None).unwrap(),
            make_in(&[b.clone()], "j6", None).unwrap(),
        );
        std::fs::write(old.join("a"), "x").unwrap();
        std::fs::write(new.join("b"), "x").unwrap();
        let past = std::time::SystemTime::now() - KEEP - std::time::Duration::from_secs(60);
        std::fs::File::open(&old)
            .unwrap()
            .set_modified(past)
            .unwrap();
        make_in(&[b.clone()], "j7", None).unwrap();
        assert!(!old.exists() && new.join("b").exists());
        let _ = std::fs::remove_dir_all(&b);
    }

    #[test]
    fn a_link_in_its_place_is_not_followed() {
        let (b, other, spare) = (base("link"), base("link-other"), base("link-spare"));
        std::fs::create_dir_all(&other).unwrap();
        std::os::unix::fs::symlink(&other, &b).unwrap();
        let dir = make_in(&[b.clone(), spare.clone()], "j3", None).unwrap();
        assert!(dir.starts_with(&spare));
        assert!(make_in(&[b.clone()], "j3", None).is_err());
        let _ = std::fs::remove_file(&b);
        let _ = std::fs::remove_dir_all(&other);
        let _ = std::fs::remove_dir_all(&spare);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_left_running_keeps_its_folder() {
        let b = base("busy");
        let dir = make_in(&[b.clone()], "j4", None).unwrap();
        let mut child = Command::new("sleep")
            .arg("30")
            .current_dir(&dir)
            .spawn()
            .unwrap();
        assert_eq!(done(&dir), None);
        assert!(dir.exists());
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(done(&dir), None);
        assert!(!dir.exists());
        let _ = std::fs::remove_dir_all(&b);
    }
}
