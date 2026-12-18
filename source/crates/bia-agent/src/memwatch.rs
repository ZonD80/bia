//! Pages and programs ended for lack of memory (bia-agent --memguard writes each to a file), told to
//! the model together with what held the memory, so it does not blame the page that was ended.
//! In the agent, not in mcp/chrome: that one runs only once Chrome is needed, and a bash job can use
//! up the memory without it.
use crate::console::{Console, Inbound};
use serde_json::Value;
use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

const EVENTS: &str = "/run/bia/memguard.jsonl";

/// Several pages go within a minute: one notice for them, not one each.
const EVERY: Duration = Duration::from_secs(30);
/// A program that is neither bia nor Chrome and held this much of the RAM is the cause, and more RAM
/// is not the answer.
const CAUSE_PCT: u64 = 25;
/// How often a notice also asks the model to tell root the computer needs more memory.
const ASK_ROOT_EVERY: Duration = Duration::from_secs(24 * 3600);

pub fn start(con: Arc<Console>) {
    let mut watch = MemWatch::new();
    let _ = std::thread::Builder::new()
        .name("memwatch".into())
        .spawn(move || loop {
            if let Some(text) = watch.poll() {
                con.push_inbound(
                    Inbound {
                        identity: crate::tools::ID_SYSTEM.into(),
                        channel: "memory".into(),
                        issued: crate::clock::now(),
                        id: String::new(),
                        text,
                        sender: String::new(),
                        group: false,
                    }
                    .ensure_id(),
                );
            }
            std::thread::sleep(Duration::from_secs(1));
        });
}

struct MemWatch {
    seen: usize,
    told: Option<Instant>,
    asked_root: Option<Instant>,
}

impl MemWatch {
    /// What is in the file already was told by the MCP that ran before.
    fn new() -> Self {
        MemWatch {
            seen: fs::read_to_string(EVENTS).map(|s| s.len()).unwrap_or(0),
            told: None,
            asked_root: None,
        }
    }

    fn poll(&mut self) -> Option<String> {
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
        let (text, asked) = notice(&new[..end], ask.then(total_gb))?;
        if asked {
            self.asked_root = Some(Instant::now());
        }
        Some(text)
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
/// computer needs more memory; at most once a day, so the model does not keep repeating it. Left
/// out when one program was the cause. Returns the text and whether it asks that.
fn notice(lines: &str, ask_root: Option<Option<f64>>) -> Option<(String, bool)> {
    let (mut pages, mut programs) = (0, vec![]);
    let mut limit = false;
    let mut low = None;
    // of several kills within the notice, the moment when one program held most
    let mut top: Vec<Value> = vec![];
    for v in lines
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
    {
        limit |= v["why"] == "limit";
        if let Some(t) = v["top"].as_array() {
            let most = |t: &[Value]| t.first().and_then(|p| p["mb"].as_u64()).unwrap_or(0);
            if most(t) > most(&top) {
                top = t.clone();
            }
        }
        if v["what"] == "low" {
            low = Some((v["left_mb"].clone(), v["total_mb"].clone()));
        } else if v["what"] == "page" {
            pages += v["n"].as_u64().unwrap_or(1);
        } else {
            programs.push(format!("{} ({} MB{})", name(&v), v["mb"], job(&v)));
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
    // a warning is out of date once something was ended
    let warning = low.filter(|_| out.is_empty());
    if let Some((left, total)) = &warning {
        out.push(format!("Memory is running low: {left} MB of {total} MB left. Nothing was ended yet; if it goes on, Chrome pages and then the largest program are ended."));
    }
    if out.is_empty() {
        return None;
    }
    if limit {
        out.push("Chrome reached its own memory limit: its open pages were the cause.".into());
    }
    if !top.is_empty() {
        let list: Vec<_> = top
            .iter()
            .map(|p| {
                let n = p["n"].as_u64().unwrap_or(1);
                let of = if n > 1 {
                    format!("{n} processes, largest pid {}", p["pid"])
                } else {
                    format!("pid {}", p["pid"])
                };
                format!("{} {} MB ({of}{})", name(p), p["mb"], job(p))
            })
            .collect();
        out.push(format!("Most memory at that moment: {}.", list.join(", ")));
    }
    let cause = top
        .iter()
        .find(|p| p["kind"] == "other" && p["pct"].as_u64().unwrap_or(0) >= CAUSE_PCT);
    let held = |p: &Value| {
        format!(
            "{}, which holds {}% of this computer's RAM",
            name(p),
            p["pct"]
        )
    };
    match (cause, warning.is_some()) {
        (Some(p), true) => out.push(format!("The largest is {}. If that is expected, let it work; if not, find out what started it. You are not told again about this process for some hours.", held(p))),
        (None, true) => out.push("This is mostly Chrome. Close only inactive tabs you are done with (chrome_list_pages, chrome_close_pages) and keep the ones in use; if all are in use, do nothing.".into()),
        (Some(p), false) => out.push(format!("The likely cause is {}, not Chrome and not bia. Find out what started it; if it was your own command, do that work in smaller parts.", held(p).replace("holds", "held"))),
        (None, false) => {}
    }
    if cause.is_some_and(|p| p["job"]["running"] == true) {
        out.push("job_logs shows what that job does; job_kill ends it if it is not needed.".into());
    }
    let ask_root = ask_root.filter(|_| cause.is_none() && warning.is_none());
    if let Some(gb) = ask_root {
        let ram = gb
            .map(|g| format!(" (it has {g} GB of RAM)"))
            .unwrap_or_default();
        out.push(format!("This computer does not have enough memory for what bia does on it{ram}. Tell root once, in one short message, that this computer needs more memory (a bigger plan or more RAM) so it stops freezing and losing pages; do not repeat it unless root asks."));
    }
    Some((format!("[memory] {}", out.join(" ")), ask_root.is_some()))
}

/// ", from job:00ab" when a bash job started it.
fn job(v: &Value) -> String {
    match v["job"]["id"].as_str() {
        Some(id) if v["job"]["running"] == true => format!(", from your running job:{id}"),
        Some(id) => format!(", from your job:{id}, which has ended"),
        None => String::new(),
    }
}

/// A program can call itself anything, and this text is a system line.
fn name(v: &Value) -> String {
    let s = v["name"].as_str().unwrap_or("?");
    s.chars().filter(|c| !c.is_control()).take(40).collect()
}

#[cfg(test)]
mod tests {
    use super::notice;

    fn text(lines: &str, ask: Option<Option<f64>>) -> String {
        notice(lines, ask).unwrap().0
    }

    #[test]
    fn says_what_was_ended() {
        let n = text("{\"what\":\"page\",\"n\":2}\n{\"what\":\"page\"}\n", None);
        assert!(n.starts_with("[memory] 3 Chrome page"), "{n}");
        assert!(!n.contains("Tell root"), "{n}");
        assert!(text(
            "{\"what\":\"program\",\"name\":\"python3\",\"mb\":900}\n",
            None
        )
        .contains("python3 (900 MB)"));
        assert!(notice("garbage\n", Some(Some(3.8))).is_none());
        let n = text("{\"what\":\"page\"}\n", Some(Some(3.8)));
        assert!(
            n.contains("Tell root once") && n.contains("3.8 GB of RAM"),
            "{n}"
        );
        let n = text("{\"what\":\"page\"}\n", Some(None));
        assert!(
            n.contains("needs more memory") && !n.contains("GB of RAM"),
            "{n}"
        );
    }

    #[test]
    fn names_the_cause_and_does_not_ask_for_ram_then() {
        let page = r#"{"what":"page","why":"machine","name":"chrome","pid":9,"mb":300,"top":[{"name":"grep","n":1,"mb":6000,"pid":3,"kind":"other","pct":75},{"name":"chrome","n":8,"mb":1200,"pid":2,"kind":"chrome","pct":15}]}"#;
        let (n, asked) = notice(&format!("{page}\n"), Some(Some(7.8))).unwrap();
        assert!(
            n.contains("grep 6000 MB (pid 3), chrome 1200 MB (8 processes, largest pid 2)"),
            "{n}"
        );
        assert!(n.contains("likely cause is grep, which held 75%"), "{n}");
        assert!(!asked && !n.contains("Tell root"), "{n}");
    }

    #[test]
    fn warns_before_anything_is_ended() {
        let low = r#"{"what":"low","left_mb":1400,"total_mb":7900,"top":[{"name":"grep","n":1,"mb":4000,"pid":3,"job":{"id":"00ab","running":true},"kind":"other","pct":50}]}"#;
        let (n, asked) = notice(&format!("{low}\n"), Some(Some(7.8))).unwrap();
        assert!(
            n.starts_with("[memory] Memory is running low: 1400 MB of 7900 MB"),
            "{n}"
        );
        assert!(
            n.contains("grep 4000 MB (pid 3, from your running job:00ab)")
                && n.contains("The largest is grep, which holds 50%")
                && n.contains("job_kill"),
            "{n}"
        );
        assert!(!asked && !n.contains("were ended"), "{n}");
        let n = text(&format!("{low}\n{{\"what\":\"page\"}}\n"), None);
        assert!(
            !n.contains("running low") && n.contains("1 Chrome page"),
            "{n}"
        );
    }

    #[test]
    fn bia_and_chrome_are_not_a_cause() {
        let page = r#"{"what":"page","why":"machine","top":[{"name":"llama-server","n":1,"mb":3000,"pid":3,"kind":"bia","pct":75}]}"#;
        let (n, asked) = notice(&format!("{page}\n"), Some(Some(3.8))).unwrap();
        assert!(
            n.contains("llama-server 3000 MB") && !n.contains("likely cause"),
            "{n}"
        );
        assert!(asked && n.contains("Tell root once"), "{n}");
        let n = text("{\"what\":\"page\",\"why\":\"limit\",\"n\":1}\n", None);
        assert!(n.contains("its own memory limit"), "{n}");
    }
}
