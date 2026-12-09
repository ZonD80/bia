//! Notes for root: a popup in root's web app, shown like a login QR (`GET /v1/qr` lists them)
//! until root closes it with its button, which deletes it. bia cloud posts the password of
//! root's spare key this way (`POST /v1/notes`, root only); the model is told only that a note
//! is waiting, never its text, and the text never enters the chat history.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const MAX_TEXT: usize = 4000;
const MAX_NOTES: usize = 20;

fn dir(files: &Path) -> PathBuf {
    files.join("state/web/notes")
}

fn valid_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn clip(s: &str, n: usize) -> String {
    s.trim().chars().take(n).collect()
}

/// Keep a note (title, text, `secret`: shown large with a Copy button, the closing button's
/// label; the page has defaults for empty ones). Returns its id.
pub fn add(files: &Path, title: &str, text: &str, secret: &str, button: &str) -> Result<String, String> {
    let text = clip(text, MAX_TEXT);
    if text.is_empty() {
        return Err("text required".into());
    }
    let d = dir(files);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    if list(files).len() >= MAX_NOTES {
        return Err(format!("{MAX_NOTES} notes are already waiting for root"));
    }
    let mut b = [0u8; 8];
    getrandom(&mut b)?;
    let id: String = b.iter().map(|x| format!("{x:02x}")).collect();
    let rec = json!({
        "id": id,
        "title": clip(title, 200),
        "text": text,
        "secret": clip(secret, 200),
        "button": clip(button, 200),
        "created": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
    });
    let path = d.join(format!("{id}.json"));
    bia_pki::write_private(&path, rec.to_string().as_bytes()).map_err(|e| format!("{e:#}"))?;
    Ok(id)
}

fn getrandom(b: &mut [u8]) -> Result<(), String> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(b))
        .map_err(|e| format!("random: {e}"))
}

/// The notes waiting, oldest first.
pub fn list(files: &Path) -> Vec<Value> {
    let mut out: Vec<Value> = std::fs::read_dir(dir(files))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| serde_json::from_slice::<Value>(&std::fs::read(e.path()).ok()?).ok())
        .filter(|v| v["id"].as_str().is_some_and(valid_id))
        .collect();
    out.sort_by_key(|v| v["created"].as_u64().unwrap_or(0));
    out
}

/// Root closed note `id`: it is gone. False when there was none.
pub fn done(files: &Path, id: &str) -> bool {
    valid_id(id) && std::fs::remove_file(dir(files).join(format!("{id}.json"))).is_ok()
}

/// `/v1/notes/<id>/done` → id.
pub fn done_route(path: &str) -> Option<&str> {
    let id = path.strip_prefix("/v1/notes/")?.strip_suffix("/done")?;
    valid_id(id).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_waits_until_root_closes_it() {
        let files = std::env::temp_dir().join(format!("bia-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&files);
        assert!(add(&files, "t", "  ", "", "").is_err());
        let a = add(&files, "Spare key", "Its password:", "abcd-efgh", "I saved it").unwrap();
        let b = add(&files, "", "second", "", "").unwrap();
        let l = list(&files);
        assert_eq!(l.len(), 2);
        assert_eq!(l.iter().filter(|v| v["id"] == a.as_str()).count(), 1);
        assert_eq!(done_route(&format!("/v1/notes/{a}/done")), Some(a.as_str()));
        assert_eq!(done_route("/v1/notes/../done"), None);
        assert!(done(&files, &a) && !done(&files, &a));
        assert!(!done(&files, "../../x"));
        assert_eq!(list(&files)[0]["id"], b.as_str());
        let _ = std::fs::remove_dir_all(&files);
    }
}
