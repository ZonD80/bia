//! Pages ended for lack of memory (bia-agent --memguard writes each to a file), told to the model.
use serde_json::Value;
use std::fs;
use std::time::{Duration, Instant};

const EVENTS: &str = "/run/bia/memguard.jsonl";

/// Several pages go within a minute: one notice for them, not one each.
const EVERY: Duration = Duration::from_secs(30);

pub struct MemWatch {
    seen: usize,
    told: Option<Instant>,
}

impl MemWatch {
    /// What is in the file already was told by the MCP that ran before.
    pub fn new() -> Self {
        MemWatch { seen: fs::read_to_string(EVENTS).map(|s| s.len()).unwrap_or(0), told: None }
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
        notice(&new[..end])
    }
}

fn notice(lines: &str) -> Option<String> {
    let (mut pages, mut programs) = (0, vec![]);
    for v in lines.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        if v["what"] == "page" {
            pages += v["n"].as_u64().unwrap_or(1);
        } else {
            programs.push(format!("{} ({} MB)", v["name"].as_str().unwrap_or("?"), v["mb"]));
        }
    }
    let mut out = vec![];
    if pages > 0 {
        out.push(format!("{pages} Chrome page process(es) were ended because memory ran out: a tab that shows \"Aw, Snap!\" or does not answer lost its page. chrome_list_pages, close the tabs not required with chrome_close_pages, and reload a lost one only if it is needed."));
    }
    if !programs.is_empty() {
        out.push(format!("Ended because memory ran out: {}. Run it again only with less memory use.", programs.join(", ")));
    }
    (!out.is_empty()).then(|| format!("[memory] {}", out.join(" ")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn says_what_was_ended() {
        let n = super::notice("{\"what\":\"page\",\"n\":2}\n{\"what\":\"page\"}\n").unwrap();
        assert!(n.starts_with("[memory] 3 Chrome page"), "{n}");
        assert!(super::notice("{\"what\":\"program\",\"name\":\"python3\",\"mb\":900}\n").unwrap().contains("python3 (900 MB)"));
        assert!(super::notice("garbage\n").is_none());
    }
}
