//! Pages ended for lack of memory (bia-agent --memguard writes each to a file), told to the model.
use serde_json::Value;
use std::fs;
use std::time::{Duration, Instant};

const EVENTS: &str = "/run/bia/memguard.jsonl";

/// Several pages go within a minute: one notice for them, not one each.
const EVERY: Duration = Duration::from_secs(30);
/// How often a notice also asks the model to tell root the computer needs more memory.
const ASK_ROOT_EVERY: Duration = Duration::from_secs(24 * 3600);

pub struct MemWatch {
    seen: usize,
    told: Option<Instant>,
    asked_root: Option<Instant>,
}

impl MemWatch {
    /// What is in the file already was told by the MCP that ran before.
    pub fn new() -> Self {
        MemWatch {
            seen: fs::read_to_string(EVENTS).map(|s| s.len()).unwrap_or(0),
            told: None,
            asked_root: None,
        }
    }

    pub fn poll(&mut self) -> Option<String> {
        if fs::metadata(EVENTS).ok()?.len() as usize == self.seen {
            return None;
        }
        if self.told.is_some_and(|t| t.elapsed() < EVERY) {
            return None;
        }
        let s = fs::read_to_string(EVENTS).ok()?;
        let new = s.get(self.seen..).unwrap_or(&s);
        let end = new.rfind('\n')? + 1;
        self.seen = s.len() - new.len() + end;
        self.told = Some(Instant::now());
        let ask = self
            .asked_root
            .is_none_or(|t| t.elapsed() >= ASK_ROOT_EVERY);
        let n = notice(&new[..end], ask.then(total_gb))?;
        if ask {
            self.asked_root = Some(Instant::now());
        }
        Some(n)
    }
}

/// This computer's RAM in GB (one decimal), from /proc/meminfo; None when unknown.
fn total_gb() -> Option<f64> {
    let s = fs::read_to_string("/proc/meminfo").ok()?;
    let kb: f64 = s
        .lines()
        .find(|l| l.starts_with("MemTotal:"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some((kb / 1024.0 / 1024.0 * 10.0).round() / 10.0)
}

/// `ask_root`: Some(total RAM, or None when unknown) adds the request to tell root that this
/// computer needs more memory; at most once a day, so the model does not keep repeating it.
fn notice(lines: &str, ask_root: Option<Option<f64>>) -> Option<String> {
    let (mut pages, mut programs) = (0, vec![]);
    for v in lines
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
    {
        if v["what"] == "page" {
            pages += v["n"].as_u64().unwrap_or(1);
        } else {
            programs.push(format!(
                "{} ({} MB)",
                v["name"].as_str().unwrap_or("?"),
                v["mb"]
            ));
        }
    }
    let mut out = vec![];
    if pages > 0 {
        out.push(format!("{pages} Chrome page process(es) were ended because memory ran out: a tab that shows \"Aw, Snap!\" or does not answer lost its page. chrome_list_pages, close the tabs not required with chrome_close_pages, and reload a lost one only if it is needed."));
    }
    if !programs.is_empty() {
        out.push(format!(
            "Ended because memory ran out: {}. Run it again only with less memory use.",
            programs.join(", ")
        ));
    }
    if out.is_empty() {
        return None;
    }
    if let Some(gb) = ask_root {
        let ram = gb
            .map(|g| format!(" (it has {g} GB of RAM)"))
            .unwrap_or_default();
        out.push(format!("This computer does not have enough memory for what bia does on it{ram}. Tell root once, in one short message, that this computer needs more memory (a bigger plan or more RAM) so it stops freezing and losing pages; do not repeat it unless root asks."));
    }
    Some(format!("[memory] {}", out.join(" ")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn says_what_was_ended() {
        let n = super::notice("{\"what\":\"page\",\"n\":2}\n{\"what\":\"page\"}\n", None).unwrap();
        assert!(n.starts_with("[memory] 3 Chrome page"), "{n}");
        assert!(!n.contains("Tell root"), "{n}");
        assert!(super::notice(
            "{\"what\":\"program\",\"name\":\"python3\",\"mb\":900}\n",
            None
        )
        .unwrap()
        .contains("python3 (900 MB)"));
        assert!(super::notice("garbage\n", Some(Some(3.8))).is_none());
        let n = super::notice("{\"what\":\"page\"}\n", Some(Some(3.8))).unwrap();
        assert!(
            n.contains("Tell root once") && n.contains("3.8 GB of RAM"),
            "{n}"
        );
        let n = super::notice("{\"what\":\"page\"}\n", Some(None)).unwrap();
        assert!(
            n.contains("needs more memory") && !n.contains("GB of RAM"),
            "{n}"
        );
    }
}
