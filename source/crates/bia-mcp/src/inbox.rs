//! Names for received files: two files never get the same one.

use std::path::{Path, PathBuf};

/// Reserve `dir/name`, or `stem-2.ext`, `stem-3.ext`… when that is taken, by creating it empty,
/// so files that arrive at the same moment cannot overwrite one another. Write or rename over
/// the returned path; remove it when the download fails.
pub fn claim(dir: &Path, name: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let mut n = 1u32;
    loop {
        let p = match n {
            1 => dir.join(name),
            n => dir.join(format!("{stem}-{n}{ext}")),
        };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(_) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 100_000 => n += 1,
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::claim;

    #[test]
    fn files_that_arrive_together_keep_their_own_names() {
        let d = std::env::temp_dir().join(format!("bia-claim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let names: std::collections::HashSet<_> = std::thread::scope(|s| {
            let all: Vec<_> = (0..16).map(|_| s.spawn(|| claim(&d, "a.b.jpg").unwrap())).collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        assert_eq!(names.len(), 16);
        assert!(names.contains(&d.join("a.b.jpg")) && names.contains(&d.join("a.b-16.jpg")));
        assert_eq!(claim(&d, "none").unwrap(), d.join("none"));
        assert_eq!(claim(&d, "none").unwrap(), d.join("none-2"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
