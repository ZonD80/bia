//! Call transcripts of every bus: both sides are recorded while a call is up. Afterwards
//! `keep` writes them to files/calls and returns the notice that tells bia; nothing is sent to
//! anyone by itself, bia decides.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// Who said a line: the other side (named when the summary is written) or bia.
pub const PEER: &str = "\u{1}peer";

struct Log {
    started: Instant,
    lines: Vec<(String, String)>,
}

fn logs() -> &'static Mutex<HashMap<String, Log>> {
    static L: OnceLock<Mutex<HashMap<String, Log>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A call on `key` (e.g. `telegram:123`) is up.
pub fn start(key: &str) {
    crate::callrec::name(key);
    if let Ok(mut l) = logs().lock() {
        l.entry(key.to_string()).or_insert_with(|| Log {
            started: Instant::now(),
            lines: Vec::new(),
        });
    }
}

/// `who`: a speaker name, `PEER`, or `"bia"`. Ignored when no call is up on `key`.
pub fn add(key: &str, who: &str, text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    if who == "bia" {
        crate::callrec::event(serde_json::json!({"who": "bia", "say": text}));
    }
    if let Ok(mut l) = logs().lock() {
        if let Some(log) = l.get_mut(key) {
            log.lines.push((who.to_string(), text.to_string()));
        }
    }
}

/// The name root gave this bia (`files/state/self.json`), under the rules
/// bia_pki::Pki::chosen_name keeps; "bia" when it has none.
pub fn bia_name() -> String {
    name_in(&crate::paths::files().join("state").join("self.json")).unwrap_or_else(|| "bia".into())
}

fn name_in(path: &std::path::Path) -> Option<String> {
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let n = v["name"].as_str()?.trim().to_string();
    (!n.is_empty() && n.chars().count() <= 40 && !n.chars().any(char::is_control)).then_some(n)
}

/// The call ended: plain-text summary (`📞 Call · 3:12` + lines), `PEER` shown as
/// `peer_name`, bia's own lines under its name. None when no call was recorded on `key`
/// or nothing was said.
pub fn finish(key: &str, peer_name: &str) -> Option<String> {
    finish_as(key, peer_name, &bia_name())
}

fn finish_as(key: &str, peer_name: &str, bia: &str) -> Option<String> {
    let log = logs().lock().ok()?.remove(key)?;
    if log.lines.is_empty() {
        return None;
    }
    let s = log.started.elapsed().as_secs();
    let mut out = format!("📞 Call · {}:{:02}\n", s / 60, s % 60);
    for (who, text) in log.lines {
        let who = match who.as_str() {
            PEER => peer_name,
            "bia" => bia,
            w => w,
        };
        out.push_str(&format!("\n{who}: {text}"));
    }
    Some(out)
}

/// The call on `key` ended: its transcript goes to a file in files/calls. Returns the
/// `[call transcript]` notice for bia, None when nothing was said.
pub fn keep(key: &str, peer_name: &str) -> Option<String> {
    finish(key, peer_name).map(|text| notice(&text, save(key, &text).as_deref()))
}

/// Write a transcript to files/calls/<time>-<bus>-<chat>.txt.
pub fn save(key: &str, text: &str) -> Option<std::path::PathBuf> {
    save_in(&crate::paths::files().join("calls"), key, text)
}

fn save_in(dir: &std::path::Path, key: &str, text: &str) -> Option<std::path::PathBuf> {
    let new = !dir.exists();
    std::fs::create_dir_all(dir).ok()?;
    if new {
        crate::store::own_like_parent(dir);
    }
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // a chat id is not a path
    let who: String = key
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .take(80)
        .collect();
    let p = dir.join(format!("{at}-{who}.txt"));
    std::fs::write(&p, text).ok()?;
    crate::store::own_like_parent(&p);
    Some(p)
}

/// What bia is told about a transcript (`text` as `finish` makes it) kept in `file`; the text
/// itself when it could not be written, or it would be lost.
pub fn notice(text: &str, file: Option<&std::path::Path>) -> String {
    let head = text.lines().next().unwrap_or("").trim_start_matches("📞 ");
    let place = match file {
        Some(f) => format!("everything said, by both sides, is in {}", f.display()),
        None => format!("it could not be saved to a file, so here it is:\n{text}\n"),
    };
    format!("[call transcript] {head}: {place}. Nobody has been sent it. You decide: send it (say with files=[…], or as text) to them or to root when it is useful or they want it, note what matters, or do nothing.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_and_summarises() {
        add("t:1", "bia", "ignored: no call yet");
        start("t:1");
        add("t:1", PEER, "Привет, ты меня слышишь?");
        add("t:1", "bia", "Да, слышу.");
        add("t:1", "bia", "  ");
        let s = finish_as("t:1", "ZonD", "bia").unwrap();
        assert!(s.starts_with("📞 Call · 0:00"));
        assert!(s.contains("\nZonD: Привет, ты меня слышишь?\nbia: Да, слышу."));
        assert!(!s.contains("ignored"));
        assert!(finish("t:1", "ZonD").is_none(), "finished once");
        start("t:2");
        assert!(finish("t:2", "x").is_none(), "nothing said");
        start("t:3");
        add("t:3", PEER, "Hi");
        add("t:3", "bia", "Hello");
        assert!(finish_as("t:3", "ZonD", "Fred")
            .unwrap()
            .ends_with("\nZonD: Hi\nFred: Hello"));
    }

    #[test]
    fn kept_as_a_file_and_told() {
        let d = std::env::temp_dir().join(format!("calllog-keep-{}", std::process::id()));
        let text = "📞 Call · 3:12\n\nAnn: Hi\nFred: Hello";
        let p = save_in(&d.join("calls"), "telegram:../-100 7", text).unwrap();
        assert_eq!(p.parent().unwrap(), d.join("calls"), "a chat id is not a path");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), text);
        let n = notice(text, Some(&p));
        assert!(n.starts_with("[call transcript] Call · 3:12: "), "{n}");
        assert!(n.contains(&p.display().to_string()) && !n.contains("Ann: Hi"), "{n}");
        assert!(notice(text, None).contains("Ann: Hi"), "not lost without a file");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn name_from_self_json() {
        let d = std::env::temp_dir().join(format!("calllog-name-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("self.json");
        std::fs::write(&p, r#"{"name":" Фред ","gender":"male"}"#).unwrap();
        assert_eq!(name_in(&p).as_deref(), Some("Фред"));
        std::fs::write(&p, r#"{"name":""}"#).unwrap();
        assert!(name_in(&p).is_none());
        assert!(name_in(&d.join("missing.json")).is_none());
        std::fs::remove_dir_all(&d).ok();
    }
}
