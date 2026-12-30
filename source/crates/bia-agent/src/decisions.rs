//! Decisions: what bia cannot settle from what it knows, one record each.
//!
//! Someone names an agreement bia knows nothing of, says they are new in Sales, asks for more
//! than their rules give. The model opens a decision on their message, asks who may know
//! (`say(decision=…)`), writes down what it finds, and closes it when it is sure. The program
//! keeps the record, puts the id under each question, links every answer to the message it came
//! in, and reminds the model while nothing moves. It reads no answer and weighs none: what they
//! mean is the model's to say. A closed decision gives nobody a right, that stays with rules.
//!
//! The record is only here. Others get the messages sent to them, with the id and whether they
//! may pass the question on; at theirs an entry with `from` remembers who asked. An id proves
//! nothing and shows nothing.
//!
//! state/decisions.json.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Channel of the notes and reminders about decisions.
pub const CH_DECISIONS: &str = "decisions";
/// Reminders while nothing moves: seconds since the last move, then every day.
const WAITS: [u64; 6] = [180, 600, 1_800, 7_200, 28_800, 86_400];
const KEEP: usize = 300;
const DAY: u64 = 86_400;
/// How long a closed one is shown with the person it was about.
const SHOWN_DAYS: u64 = 14;
/// How long a question of somebody else's is remembered.
const ASKED_DAYS: u64 = 30;

/// A message somebody wrote, as the program knows it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Said {
    /// contact id
    pub who: String,
    pub identity: String,
    pub channel: String,
    pub id: String,
    pub at: u64,
    #[serde(default)]
    pub text: String,
}

/// Someone who was asked.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Asked {
    pub who: String,
    pub channel: String,
    pub at: u64,
    #[serde(default)]
    pub pass_on: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Note {
    pub at: u64,
    pub text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Decision {
    pub id: String,
    /// "" = bia's own; else the contact who asked bia
    #[serde(default)]
    pub from: String,
    /// whose decision it is, as the question says (it may have been passed on)
    #[serde(default)]
    pub owner: String,
    /// to whom the question may go on: [`ANYONE`], names or groups; empty = nobody
    #[serde(default)]
    pub pass_on: Vec<String>,
    /// the message it is about
    #[serde(default)]
    pub origin: Option<Said>,
    /// contact ids it is about
    #[serde(default)]
    pub about: Vec<String>,
    pub question: String,
    #[serde(default)]
    pub plan: String,
    #[serde(default)]
    pub opinion: String,
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default)]
    pub asked: Vec<Asked>,
    #[serde(default)]
    pub heard: Vec<Said>,
    pub opened: u64,
    /// when something last happened
    pub moved: u64,
    #[serde(default)]
    pub reminded: u32,
    #[serde(default)]
    pub next: u64,
    #[serde(default)]
    pub closed: u64,
    #[serde(default)]
    pub outcome: String,
    #[serde(default)]
    pub why: String,
}

pub const ANYONE: &str = "colleagues";

/// Run by the agent loop, which knows who wrote which message (Repl::decision_call).
pub const FUNCTIONS: &[&str] = &["decision_open", "decision_set", "decision_close", "decisions"];

pub fn is_function(name: &str) -> bool {
    FUNCTIONS.contains(&name)
}

#[derive(Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    decisions: Vec<Decision>,
}

pub struct Decisions {
    path: PathBuf,
    all: Vec<Decision>,
}

fn cut(s: &str, max: usize) -> String {
    let one = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        one
    } else {
        format!("{}…", one.chars().take(max).collect::<String>())
    }
}

fn when(t: u64) -> String {
    crate::clock::rfc3339_unix(t)
}

/// The ids named in a text.
pub fn ids_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for (i, _) in text.match_indices(['D', 'd']) {
        let before = text[..i].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric()) {
            continue;
        }
        let Some(rest) = text[i + 1..].strip_prefix('-') else { continue };
        let hex: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            let id = format!("D-{}", hex.to_lowercase());
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// An id as the model may write it.
pub fn clean(id: &str) -> String {
    ids_in(id).into_iter().next().unwrap_or_else(|| id.trim().to_string())
}

/// The line under a question: whose it is and whether it may go on.
pub fn mark(id: &str, owner: &str, pass_on: &[String]) -> String {
    let limit = if pass_on.is_empty() {
        "do not pass it on".to_string()
    } else if pass_on.iter().any(|p| p == ANYONE) {
        "you may pass it on to colleagues".to_string()
    } else {
        format!("you may pass it on to: {}", pass_on.join(", "))
    };
    format!("[{id} of {owner}; {limit}]")
}

/// Whose it is and to whom it may go on, from the line [`mark`] wrote.
pub fn read_mark(text: &str, id: &str) -> Option<(String, Vec<String>)> {
    let line = text.lines().rev().map(str::trim).find(|l| l.starts_with(&format!("[{id} of ")))?;
    let line = line.strip_prefix(&format!("[{id} of "))?.strip_suffix(']')?;
    let (owner, limit) = line.split_once("; ")?;
    let pass_on = match limit {
        "you may pass it on to colleagues" => vec![ANYONE.to_string()],
        l => l
            .strip_prefix("you may pass it on to: ")
            .map(|l| l.split(", ").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
            .unwrap_or_default(),
    };
    Some((cut(owner, 60), pass_on))
}

/// `pass_on` as the model gives it.
pub fn pass_on(v: Option<&serde_json::Value>) -> Vec<String> {
    let list = match v {
        Some(serde_json::Value::Bool(true)) => vec![ANYONE.to_string()],
        _ => crate::profiles::ids(v),
    };
    let mut out: Vec<String> = vec![];
    for p in list.iter().flat_map(|p| p.split(',')) {
        let p = p.trim().replace([';', ']', '\n'], " ");
        match p.to_lowercase().as_str() {
            "" | "no" | "false" | "nobody" | "none" => {}
            "yes" | "true" | "anyone" | "everyone" | "all" | "colleagues" => return vec![ANYONE.into()],
            _ => out.push(p),
        }
    }
    out
}

impl Decision {
    pub fn own(&self) -> bool {
        self.from.is_empty()
    }

    pub fn open(&self) -> bool {
        self.closed == 0
    }

    fn move_on(&mut self, now: u64) {
        self.moved = now;
        self.reminded = 0;
        self.next = now + WAITS[0];
    }

    /// What each one said last, the asked ones without an answer too.
    fn people(&self) -> String {
        let mut s = String::new();
        let mut done: Vec<&str> = vec![];
        for a in &self.asked {
            if done.contains(&a.who.as_str()) {
                continue;
            }
            done.push(&a.who);
            let said: Vec<&Said> = self.heard.iter().filter(|h| h.who == a.who).collect();
            match said.last() {
                Some(h) => s.push_str(&Self::said(h, said.len(), if h.at < a.at { "; asked again since, no answer yet" } else { "" })),
                None => s.push_str(&format!("\n- {} on {}: asked {}, no answer yet", a.who, a.channel, when(a.at))),
            }
        }
        for h in self.heard.iter().rev() {
            if !done.contains(&h.who.as_str()) {
                done.push(&h.who);
                let n = self.heard.iter().filter(|x| x.who == h.who).count();
                s.push_str(&Self::said(h, n, ""));
            }
        }
        s
    }

    fn said(h: &Said, n: usize, more: &str) -> String {
        format!(
            "\n- {} on {} ({}, message {}{}): “{}”{more}",
            h.who,
            h.channel,
            when(h.at),
            h.id,
            if n > 1 { format!(", the last of {n}") } else { String::new() },
            h.text
        )
    }

    /// The whole record.
    pub fn show(&self) -> String {
        let mut s = format!("{}: {}", self.id, self.question);
        if !self.own() {
            s.push_str(&format!("\nnot yours: {} decides, {} asked you {}", self.owner, self.from, when(self.opened)));
        }
        if let Some(o) = &self.origin {
            s.push_str(&format!("\non the message {} of {} on {} ({}): “{}”", o.id, o.identity, o.channel, when(o.at), o.text));
        }
        if !self.about.is_empty() {
            s.push_str(&format!("\nabout: {}", self.about.join(", ")));
        }
        if !self.plan.is_empty() {
            s.push_str(&format!("\nplan: {}", self.plan));
        }
        if !self.opinion.is_empty() {
            s.push_str(&format!("\nyour own opinion: {}", self.opinion));
        }
        let people = self.people();
        if !people.is_empty() {
            s.push_str(&format!("\nothers, as they wrote it:{people}"));
        }
        for n in &self.notes {
            s.push_str(&format!("\nnote {}: {}", when(n.at), n.text));
        }
        if self.closed != 0 {
            s.push_str(&format!("\nclosed {}: {}. Why: {}", when(self.closed), self.outcome, self.why));
        }
        s
    }

    fn brief(&self) -> String {
        let state = if self.closed != 0 {
            format!("closed {}: {}", when(self.closed), self.outcome)
        } else if self.own() {
            "undecided".into()
        } else {
            format!("undecided, {} decides", self.owner)
        };
        format!("{}: {} ({state})", self.id, cut(&self.question, 200))
    }
}

impl Decisions {
    pub fn load(files_dir: &Path) -> Decisions {
        let path = files_dir.join("state").join("decisions.json");
        let f: File = bia_mcp::statefile::read_or_default(&path);
        Decisions { path, all: f.decisions }
    }

    /// Read the file again (memory_cut erased something in it).
    pub fn reload(&mut self) {
        self.all = bia_mcp::statefile::read_or_default::<File>(&self.path).decisions;
    }

    fn save(&mut self) {
        while self.all.len() > KEEP {
            let i = self.all.iter().position(|d| !d.open()).unwrap_or(0);
            self.all.remove(i);
        }
        let _ = bia_mcp::statefile::write_json(&self.path, &File { decisions: self.all.clone() });
    }

    pub fn get(&self, id: &str) -> Option<&Decision> {
        let id = clean(id);
        self.all.iter().find(|d| d.id == id)
    }

    fn find(&mut self, id: &str) -> Result<&mut Decision> {
        let id = clean(id);
        match self.all.iter().position(|d| d.id == id) {
            Some(i) => Ok(&mut self.all[i]),
            None => bail!("no decision {id} here: decisions() lists them"),
        }
    }

    fn mine(&mut self, id: &str) -> Result<&mut Decision> {
        let d = self.find(id)?;
        if !d.own() {
            bail!("{} is {}'s decision: answer with say(decision=\"{}\")", d.id, d.owner, d.id);
        }
        Ok(d)
    }

    /// Open decisions about any of these people.
    pub fn about(&self, who: &[String]) -> Vec<&Decision> {
        self.all.iter().filter(|d| d.open() && d.about.iter().any(|a| who.contains(a))).collect()
    }

    pub fn start(&mut self, question: &str, origin: Option<Said>, about: Vec<String>, plan: &str, opinion: &str, now: u64) -> Result<Decision> {
        if question.trim().is_empty() {
            bail!("question is required: what is to be decided, in one sentence");
        }
        if let Some(d) = origin.as_ref().and_then(|o| {
            self.all.iter().find(|d| d.own() && d.open() && d.origin.as_ref().is_some_and(|x| x.id == o.id && x.channel == o.channel))
        }) {
            bail!("{} is already open on that message: decision_set(id=\"{}\", …) adds to it", d.id, d.id);
        }
        let id = format!("D-{}", &bia_pki::hex_sha256(bia_pki::signin::nonce().as_bytes())[..6]);
        let mut d = Decision {
            id,
            origin,
            about,
            question: cut(question, 1_000),
            plan: cut(plan, 1_500),
            opinion: cut(opinion, 1_000),
            opened: now,
            ..Default::default()
        };
        d.move_on(now);
        self.all.push(d.clone());
        self.save();
        Ok(d)
    }

    /// A closed one opens again, for something new.
    pub fn reopen(&mut self, id: &str, new: &str, now: u64) -> Result<Decision> {
        if new.trim().is_empty() {
            bail!("question is required: what is new since it was closed");
        }
        let d = self.mine(id)?;
        if d.open() {
            bail!("{} is open: decision_set adds to it", d.id);
        }
        d.notes.push(Note { at: now, text: format!("opened again: {} (it had been closed: {})", cut(new, 1_000), d.outcome) });
        d.closed = 0;
        d.outcome.clear();
        d.why.clear();
        d.move_on(now);
        let d = d.clone();
        self.save();
        Ok(d)
    }

    pub fn set(&mut self, id: &str, plan: &str, opinion: &str, note: &str, heard: Vec<Said>, about: Vec<String>, drop: &[String], now: u64) -> Result<Decision> {
        let d = self.mine(id)?;
        if !d.open() {
            bail!("{} is closed: decision_open(id=\"{}\", question=<what is new>) opens it again", d.id, d.id);
        }
        if !plan.is_empty() {
            d.plan = cut(plan, 1_500);
        }
        if !opinion.is_empty() {
            d.opinion = cut(opinion, 1_000);
        }
        if !note.is_empty() {
            d.notes.push(Note { at: now, text: cut(note, 1_000) });
            let n = d.notes.len();
            if n > 40 {
                d.notes.drain(..n - 40);
            }
        }
        if !about.is_empty() {
            d.about = about;
        }
        d.asked.retain(|a| !drop.contains(&a.who));
        for h in heard {
            Self::add(d, h);
        }
        d.move_on(now);
        let d = d.clone();
        self.save();
        Ok(d)
    }

    fn add(d: &mut Decision, mut h: Said) {
        h.text = cut(&h.text, 600);
        if d.heard.iter().any(|x| x.id == h.id && x.channel == h.channel) {
            return;
        }
        d.heard.push(h);
        d.heard.sort_by_key(|h| h.at);
        let n = d.heard.len();
        if n > 60 {
            d.heard.drain(..n - 60);
        }
    }

    pub fn close(&mut self, id: &str, outcome: &str, why: &str, now: u64) -> Result<Decision> {
        if outcome.trim().is_empty() || why.trim().is_empty() {
            bail!("decision and why are required: what you decided, and what it rests on (who confirmed it, which rule)");
        }
        let d = self.mine(id)?;
        if !d.open() {
            bail!("{} is closed already: {}", d.id, d.outcome);
        }
        d.closed = now;
        d.moved = now;
        d.outcome = cut(outcome, 1_000);
        d.why = cut(why, 1_000);
        let d = d.clone();
        self.save();
        Ok(d)
    }

    /// A question went out under this id.
    pub fn asked(&mut self, id: &str, a: Asked, now: u64) {
        if let Ok(d) = self.find(id) {
            d.asked.retain(|x| x.who != a.who);
            d.asked.push(a);
            d.move_on(now);
            self.save();
        }
    }

    /// Somebody else's question, by the id under it.
    pub fn received(&mut self, id: &str, owner: &str, pass_on: Vec<String>, m: Said, now: u64) {
        if self.get(id).is_some() {
            return;
        }
        self.all.push(Decision {
            id: clean(id),
            from: m.who.clone(),
            owner: owner.into(),
            pass_on,
            question: cut(&m.text, 1_000),
            opened: now,
            moved: now,
            ..Default::default()
        });
        self.save();
    }

    /// Someone wrote with this id on them; the answers of others count by who wrote them.
    pub fn heard(&mut self, id: &str, m: Said, now: u64) {
        if let Ok(d) = self.find(id) {
            Self::add(d, m);
            if d.open() {
                d.move_on(now);
            }
            self.save();
        }
    }

    /// The messages (channel, id) that wait for an open decision: their chats need no other
    /// reminder once they heard that it takes a while.
    pub fn waiting(&self) -> Vec<(String, String)> {
        self.all
            .iter()
            .filter(|d| d.own() && d.open())
            .filter_map(|d| d.origin.as_ref().map(|o| (o.channel.clone(), o.id.clone())))
            .collect()
    }

    pub fn secs_until_due(&self, now: u64) -> Option<u64> {
        self.all.iter().filter(|d| d.own() && d.open()).map(|d| d.next.saturating_sub(now)).min()
    }

    /// Those nothing moved in for a while; each waits longer the next time.
    pub fn due(&mut self, now: u64) -> Vec<Decision> {
        let mut out = vec![];
        for d in self.all.iter_mut().filter(|d| d.open()) {
            if !d.own() {
                // a question of somebody else's is not remembered forever
                if now > d.opened + ASKED_DAYS * DAY {
                    d.closed = now;
                }
                continue;
            }
            if d.next > now {
                continue;
            }
            d.reminded += 1;
            d.next = now + WAITS[(d.reminded as usize).min(WAITS.len() - 1)];
            out.push(d.clone());
        }
        if !out.is_empty() {
            self.save();
        }
        out
    }

    /// For the profiles: what is undecided about each contact, or was decided lately.
    pub fn lines(&self, now: u64) -> Vec<(String, String)> {
        let mut out = vec![];
        for d in self.all.iter().rev() {
            if !d.open() && (!d.own() || now > d.closed + SHOWN_DAYS * DAY) {
                continue;
            }
            for a in &d.about {
                if out.iter().filter(|(x, _)| x == a).count() < 5 {
                    out.push((a.clone(), format!("- {}", d.brief())));
                }
            }
        }
        out
    }

    pub fn list(&self, about: &[String], all: bool) -> String {
        let v: Vec<String> = self
            .all
            .iter()
            .rev()
            .filter(|d| all || d.open())
            .filter(|d| about.is_empty() || d.about.iter().any(|a| about.contains(a)))
            .take(50)
            .map(|d| d.brief())
            .collect();
        if v.is_empty() {
            if all { "none".into() } else { "none open (all=true shows closed ones too)".into() }
        } else {
            v.join("\n")
        }
    }
}

/// The reminder. `told` says when bia last wrote to a channel (None = not since it started).
pub fn notice(due: &[Decision], told: &dyn Fn(&str) -> Option<u64>, now: u64) -> String {
    let mut s = String::from("undecided:");
    for d in due {
        s.push_str(&format!("\n{}\nopen for {}", d.show(), crate::unanswered::ago(now.saturating_sub(d.opened))));
        if let Some(o) = &d.origin {
            s.push_str(&match told(&o.channel) {
                Some(t) if t >= o.at => format!("; {} last heard from you {} ago", o.identity, crate::unanswered::ago(now.saturating_sub(t))),
                _ => format!("; {} may not know yet that you are checking: tell them, if you did not", o.identity),
            });
        }
    }
    s.push_str("\nTake the next step in each now: ask whoever may know and was not asked, say(decision=<id>, …); nobody knows: root, or whoever sets rules for them. Only waiting for an answer, nothing to do: end your turn, you are reminded again. Sure now: decision_close(id, decision, why), then tell whoever asked. That nobody knows of something is no answer: do not tell them it is not so.");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_798_000_000;

    fn new(name: &str) -> Decisions {
        let dir = std::env::temp_dir().join(format!("bia-dec-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("state")).unwrap();
        Decisions::load(&dir)
    }

    fn said(who: &str, channel: &str, id: &str, text: &str, at: u64) -> Said {
        Said { who: who.into(), identity: who.into(), channel: channel.into(), id: id.into(), at, text: text.into() }
    }

    #[test]
    fn ids_and_marks() {
        assert_eq!(ids_in("see D-4f2a9c, d-4F2A9C and [D-000000 of Lena; x]; AD-123456 D-12 D-1234567 D-zzzzzz"), ["D-4f2a9c", "D-000000"]);
        assert_eq!(clean(" D-4F2A9C "), "D-4f2a9c");
        for p in [vec![], vec![ANYONE.to_string()], vec!["sales".to_string(), "Ines".into()]] {
            let t = format!("Did you?\n\n{}", mark("D-4f2a9c", "Lena", &p));
            assert_eq!(read_mark(&t, "D-4f2a9c"), Some(("Lena".into(), p)));
        }
        assert_eq!(read_mark("D-4f2a9c", "D-4f2a9c"), None);
        assert_eq!(pass_on(Some(&serde_json::json!("sales, Ines"))), ["sales", "Ines"]);
        assert_eq!(pass_on(Some(&serde_json::json!(true))), [ANYONE]);
        assert!(pass_on(Some(&serde_json::json!("no"))).is_empty() && pass_on(None).is_empty());
    }

    #[test]
    fn from_question_to_decision() {
        let mut d = new("life");
        let o = said("c8", "telegram:8", "k1", "as agreed with your colleagues", T);
        let x = d.start("Did we agree terms with Leo?", Some(o.clone()), vec!["c8".into()], "Ines, then Robin", "", T).unwrap();
        assert!(d.start("again", Some(o), vec![], "", "", T).unwrap_err().to_string().contains(&x.id));
        assert_eq!(d.waiting(), [("telegram:8".to_string(), "k1".to_string())]);
        d.asked(&x.id, Asked { who: "ines".into(), channel: "web".into(), at: T + 5, pass_on: vec![] }, T + 5);
        assert!(d.get(&x.id).unwrap().show().contains("no answer yet"));
        // reminders grow longer until something moves
        assert!(d.due(T + 100).is_empty());
        assert_eq!(d.due(T + 5 + WAITS[0]).len(), 1);
        assert!(d.due(T + 10 + WAITS[0]).is_empty());
        let t = T + 5 + WAITS[0] + WAITS[1];
        let n = notice(&d.due(t), &|_| Some(T + 6), t);
        assert!(n.contains("Ines, then Robin") && n.contains("last heard from you") && n.contains("no answer yet"), "{n}");
        d.heard(&x.id, said("ines", "web", "b1", "I do not know, ask Theo", t), t);
        assert_eq!(d.secs_until_due(t), Some(WAITS[0]));
        d.heard(&x.id, said("ines", "web", "b2", "Theo does", t + 1), t + 1);
        let s = d.get(&x.id).unwrap().show();
        assert!(s.contains("Theo does") && s.contains("the last of 2") && !s.contains("no answer yet"), "{s}");
        assert!(d.close(&x.id, "yes", "", t).is_err());
        d.close(&x.id, "Agreed: 910 a day", "Theo confirmed it", t).unwrap();
        assert!(d.waiting().is_empty() && d.due(t + 90 * DAY).is_empty());
        assert!(d.lines(t).iter().any(|(w, l)| w == "c8" && l.contains("Agreed: 910")));
        assert!(d.lines(t + 15 * DAY).is_empty());
        assert!(d.set(&x.id, "", "", "x", vec![], vec![], &[], t).is_err());
        assert!(d.reopen(&x.id, "Theo took it back", t + 9).unwrap().open());
        // and it survives a restart
        let dir = d.path.parent().unwrap().parent().unwrap().to_path_buf();
        assert!(Decisions::load(&dir).get(&x.id).unwrap().show().contains("Theo took it back"));
    }

    #[test]
    fn a_question_of_somebody_else() {
        let mut d = new("asked");
        d.received("D-4f2a9c", "Lena", vec!["sales".into()], said("ines", "web", "b7", "Did Leo?", T), T);
        assert!(!d.get("d-4f2a9c").unwrap().own());
        assert!(d.close("D-4f2a9c", "x", "y", T).unwrap_err().to_string().contains("Lena's decision"));
        assert!(d.secs_until_due(T).is_none() && d.waiting().is_empty());
        d.due(T + 31 * DAY);
        assert!(!d.get("D-4f2a9c").unwrap().open());
    }
}
