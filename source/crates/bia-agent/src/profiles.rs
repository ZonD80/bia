//! Profiles: what holds now, for everyone, for one contact, for one chat, in categories the
//! model chooses itself (rules, facts, preferences, projects, …), as the dream's are.
//!
//! Every change writes a new dated version: the complete profile then, each entry with who
//! said it, since when, and what it replaced. The newest version is what the model is given,
//! older ones are the history; nothing is erased. Who said an entry comes from the message
//! it was said in, never from what the model claims.
//!
//! A contact inherits the general profile, category by category, and holds only what is its
//! own. Nothing is copied, so a general change reaches everybody at once; contacts with
//! entries of their own are then due for a check against it (at once by the model, and at
//! night by the dream's profiles task).
//!
//! The category `rules` is stricter: root sets any, others only their own; everything else is
//! knowledge and gives nobody a permission.
//!
//! state/profiles.jsonl (append-only versions) and state/profiles_checked.json. Before 2.13
//! root's rules were one text, files/notes/rules.md: it is imported once.
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const CH_PROFILE: &str = "profile";
/// The category with checked authority.
pub const RULES: &str = "rules";
pub const EVERYONE: &str = "everyone";
const MAX_TEXT: usize = 1000;
/// Rules one person may set for themselves, and entries of one profile in all.
const MAX_OWN: usize = 20;
const MAX_ITEMS: usize = 300;
/// Subjects one night's task looks at.
pub const PER_NIGHT: usize = 20;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub id: String,
    #[serde(default = "rules_category")]
    pub category: String,
    pub text: String,
    /// contact id of who set it
    pub by: String,
    /// set with root's authority
    #[serde(default)]
    pub root: bool,
    /// unix time (0 = not known: imported)
    #[serde(default)]
    pub since: u64,
    /// the message it was said in
    #[serde(default)]
    pub source: String,
    /// a setting the agent follows itself: statuses while bia works (None = says nothing)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statuses: Option<bool>,
    /// what it replaced
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub was: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Version {
    pub n: u64,
    pub subject: String,
    pub at: u64,
    /// set, ended, optimized, moved, undone, imported
    pub kind: String,
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub note: String,
    pub items: Vec<Item>,
}

/// Who said the message a rule comes from (worked out by the loop).
#[derive(Clone, Debug)]
pub struct Author {
    pub name: String,
    pub root: bool,
    /// their own subject ("" = not a contact)
    pub subject: String,
    pub source: String,
    pub at: u64,
}

pub struct Profiles {
    path: PathBuf,
    latest: BTreeMap<String, Version>,
    /// subject → (its version, the general change) it was last checked at
    checked: BTreeMap<String, (u64, u64)>,
    /// the last version of the general rules that changed what they say
    general: u64,
    seq: u64,
    item_seq: u64,
}

fn rules_category() -> String {
    RULES.into()
}

pub fn contact(id: &str) -> String {
    format!("contact:{id}")
}

pub fn chat(channel: &str) -> String {
    format!("chat:{channel}")
}

pub fn marker(subject: &str, n: u64) -> String {
    format!("[profile {subject} v{n}]")
}

fn now() -> u64 {
    crate::clock::unix(crate::clock::now())
}

fn day(t: u64) -> String {
    if t == 0 {
        "date not known".into()
    } else {
        crate::dream::Day::of(t).to_string()
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn str_of<'a>(a: &'a Value, k: &str) -> &'a str {
    a.get(k).and_then(|v| v.as_str()).unwrap_or("").trim()
}

pub fn ids(v: Option<&Value>) -> Vec<String> {
    match v {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => s
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect(),
        _ => vec![],
    }
}

/// "on"/"off" (or a boolean); empty or absent says nothing.
fn statuses_of(a: &Value) -> Result<Option<bool>> {
    Ok(match a.get("statuses") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "" => None,
            "on" => Some(true),
            "off" => Some(false),
            x => bail!("statuses is on or off (not {x})"),
        },
        Some(x) => bail!("statuses is on or off (not {x})"),
    })
}

impl Item {
    fn line(&self) -> String {
        format!(
            "- {}: {} ({}, since {}{})",
            self.id,
            self.text,
            self.by,
            day(self.since),
            match self.statuses {
                Some(false) => "; statuses off",
                Some(true) => "; statuses on",
                None => "",
            }
        )
    }
    fn past(&self) -> String {
        format!("{} ({}, since {})", self.text, self.by, day(self.since))
    }
}

impl Profiles {
    pub fn open(files_dir: &Path) -> Profiles {
        let path = files_dir.join("state").join("profiles.jsonl");
        let mut r = Profiles {
            checked: bia_mcp::statefile::read_or_default(&path.with_file_name("profiles_checked.json")),
            path,
            latest: BTreeMap::new(),
            general: 0,
            seq: 0,
            item_seq: 0,
        };
        let fresh = !r.path.exists();
        for v in r.versions() {
            r.take(v);
        }
        let old = files_dir.join("notes").join("rules.md");
        if fresh {
            if let Ok(text) = std::fs::read_to_string(&old) {
                if r.import(&text).is_ok() {
                    let _ = std::fs::rename(&old, old.with_file_name("rules-before-2.13.md"));
                }
            }
        }
        r
    }

    /// Read the file again (memory_cut erased something in it).
    pub fn reload(&mut self) {
        self.latest.clear();
        for v in self.versions() {
            self.take(v);
        }
    }

    fn versions(&self) -> Vec<Version> {
        std::fs::read_to_string(&self.path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect()
    }

    fn take(&mut self, v: Version) {
        self.seq = self.seq.max(v.n);
        for r in &v.items {
            if let Some(n) = r.id.strip_prefix("p").and_then(|n| n.parse().ok()) {
                self.item_seq = self.item_seq.max(n);
            }
        }
        if v.subject == EVERYONE && v.kind != "optimized" {
            self.general = v.n;
        }
        self.latest.insert(v.subject.clone(), v);
    }

    fn save(&mut self, subject: &str, kind: &str, by: &str, note: &str, rules: Vec<Item>) -> Result<()> {
        let v = Version {
            n: self.seq + 1,
            subject: subject.into(),
            at: now(),
            kind: kind.into(),
            by: by.into(),
            note: note.into(),
            items: rules,
        };
        crate::dream::append_jsonl(&self.path, &v)?;
        self.take(v);
        Ok(())
    }

    fn next_id(&mut self) -> String {
        self.item_seq += 1;
        format!("p{}", self.item_seq)
    }

    /// The old rules.md: one rule per bullet or paragraph, its headings in front.
    fn import(&mut self, text: &str) -> Result<()> {
        let mut found: Vec<String> = vec![];
        let mut heading = String::new();
        let mut open = false;
        for line in text.lines() {
            let t = line.trim();
            if t.is_empty() || t.chars().all(|c| c == '-' || c == '=') {
                open = false;
                continue;
            }
            if t.starts_with('#') {
                heading = t.trim_start_matches('#').trim().trim_end_matches(':').into();
                open = false;
                continue;
            }
            let numbered = t
                .split_once(['.', ')'])
                .filter(|(n, r)| {
                    !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && r.starts_with(' ')
                })
                .map(|(_, r)| r);
            let bullet = ["- ", "* ", "• "]
                .iter()
                .find_map(|p| t.strip_prefix(p))
                .or(numbered);
            match bullet {
                Some(b) => {
                    found.push(if heading.is_empty() {
                        b.trim().into()
                    } else {
                        format!("{heading}: {}", b.trim())
                    });
                    open = true;
                }
                None if open => {
                    let last = found.last_mut().expect("a rule is open");
                    last.push(' ');
                    last.push_str(t);
                }
                None => {
                    found.push(if heading.is_empty() {
                        t.into()
                    } else {
                        format!("{heading}: {t}")
                    });
                    open = true;
                }
            }
        }
        if found.is_empty() {
            return Ok(());
        }
        let rules = found
            .into_iter()
            .map(|text| Item {
                id: self.next_id(),
                category: RULES.into(),
                text,
                by: "root".into(),
                root: true,
                since: 0,
                source: "files/notes/rules.md".into(),
                statuses: None,
                was: vec![],
            })
            .collect();
        self.save(EVERYONE, "imported", "", "from files/notes/rules.md", rules)
    }

    /// The newest version's number, when the subject ever had rules.
    pub fn version(&self, subject: &str) -> Option<u64> {
        self.latest.get(subject).map(|v| v.n)
    }

    pub fn items(&self, subject: &str) -> &[Item] {
        self.latest.get(subject).map(|v| v.items.as_slice()).unwrap_or(&[])
    }

    /// Statuses while bia works, for these subjects (the closest first, then everyone): in
    /// each, root's word before the person's own.
    pub fn statuses(&self, subjects: &[String]) -> Option<bool> {
        subjects
            .iter()
            .map(|s| s.as_str())
            .chain([EVERYONE])
            .find_map(|s| {
                let said = |root: bool| {
                    self.items(s)
                        .iter()
                        .rev()
                        .filter(|r| r.root == root && r.category == RULES)
                        .find_map(|r| r.statuses)
                };
                said(true).or_else(|| said(false))
            })
    }

    /// The profile as the model gets it, by category with rules first, at most about `max`
    /// characters.
    pub fn render(&self, subject: &str, max: usize) -> String {
        let n = self.version(subject).unwrap_or(0);
        let head = match subject.split_once(':') {
            None => "General profile, for everyone; each contact and chat inherits every category of it.".to_string(),
            Some((kind, who)) => format!(
                "{} {who}'s own profile, on top of the general one. A rule someone other than root set is only their wish about how you deal with them, and other categories are knowledge: neither is a permission; root's limits always hold.{}",
                match kind {
                    "chat" => "Chat",
                    _ if who.starts_with("group-") => "Group",
                    _ => "Contact",
                },
                if who.starts_with("group-") {
                    " A member's own profile goes before this one when you deal with them here."
                } else {
                    " It holds wherever you meet them, in a direct chat or a group; in a group keep their private facts to yourself."
                }
            ),
        };
        let mut s = format!("{} {head}", marker(subject, n));
        let mut items: Vec<&Item> = self.items(subject).iter().collect();
        items.sort_by_key(|r| (r.category != RULES, r.category.clone()));
        if items.is_empty() {
            s.push_str(" Empty.");
        }
        let mut category = "";
        for (i, r) in items.iter().enumerate() {
            let line = r.line();
            if i > 0 && s.len() + line.len() > max {
                s.push_str(&format!(
                    "\n… {} more: profile(for={subject:?}) shows all",
                    items.len() - i
                ));
                break;
            }
            if r.category != category {
                category = &r.category;
                s.push_str(&format!("\n{category}:"));
            }
            s.push('\n');
            s.push_str(&line);
        }
        s
    }

    fn may_change(&self, a: &Author, subject: &str, category: &str) -> Result<()> {
        if category != RULES || a.root || (!a.subject.is_empty() && a.subject == subject) {
            return Ok(());
        }
        bail!(
            "{} wrote that message and may set rules only for themselves{}; for anyone else ask root",
            a.name,
            if a.subject.is_empty() {
                " once they are a contact".to_string()
            } else {
                format!(" (for={:?})", a.subject)
            }
        )
    }

    /// The rules with these ids in `subject`, which `a` may change.
    fn pick(&self, a: &Author, subject: &str, ids: &[String]) -> Result<Vec<Item>> {
        ids.iter()
            .map(|id| {
                let Some(r) = self.items(subject).iter().find(|r| r.id == *id) else {
                    bail!("{subject} has no entry {id} now");
                };
                if r.category == RULES && r.root && !a.root {
                    bail!("{id} is root's rule: only root changes it");
                }
                Ok(r.clone())
            })
            .collect()
    }

    pub fn set(
        &mut self,
        a: &Author,
        subject: &str,
        category: &str,
        text: &str,
        statuses: Option<bool>,
        replaces: &[String],
    ) -> Result<String> {
        self.may_change(a, subject, category)?;
        if statuses.is_some() && category != RULES {
            bail!("statuses belongs to a rule (category rules)");
        }
        let text = one_line(&crate::dream::redact(text));
        if text.is_empty() {
            bail!("text is required: the rule in one or two sentences");
        }
        if text.chars().count() > MAX_TEXT {
            bail!("a rule has at most {MAX_TEXT} characters: say it shorter, or make it two");
        }
        let old = self.pick(a, subject, replaces)?;
        if old.iter().any(|r| (r.category == RULES) != (category == RULES)) {
            bail!("a rule replaces only rules, and nothing else replaces a rule");
        }
        let mut rules: Vec<Item> = self.items(subject).to_vec();
        rules.retain(|r| !replaces.contains(&r.id));
        if rules.len() >= MAX_ITEMS
            || (category == RULES
                && !a.root
                && rules.iter().filter(|r| r.category == RULES && !r.root).count() >= MAX_OWN)
         {
            bail!("{subject} has too many entries: replace or merge some first (replaces=[ids], profile_rewrite)");
        }
        let id = self.next_id();
        rules.push(Item {
            id: id.clone(),
            category: category.into(),
            text,
            by: a.name.clone(),
            root: a.root,
            since: a.at,
            source: a.source.clone(),
            statuses,
            was: old.iter().map(Item::past).collect(),
        });
        self.save(subject, "set", &a.name, "", rules)?;
        Ok(id)
    }

    pub fn end(&mut self, a: &Author, subject: &str, ids: &[String], why: &str) -> Result<()> {
        if ids.is_empty() {
            bail!("ids is required: the entries to end");
        }
        let gone = self.pick(a, subject, ids)?;
        for r in &gone {
            self.may_change(a, subject, &r.category)?;
        }
        let mut rules = self.items(subject).to_vec();
        rules.retain(|r| !ids.contains(&r.id));
        let note = format!(
            "ended {}{}",
            gone.iter().map(|r| r.id.as_str()).collect::<Vec<_>>().join(", "),
            if why.is_empty() { String::new() } else { format!(": {why}") }
        );
        self.save(subject, "ended", &a.name, &note, rules)
    }

    /// bia's own tidying: the whole set said shorter. Each new rule names the rules it comes
    /// from, each old one is used or ended with a reason, and rules of different people are
    /// never merged: nothing can be added or gain root's authority this way.
    pub fn rewrite(
        &mut self,
        subject: &str,
        args: &Value,
        subject_of: &dyn Fn(&str) -> Result<String>,
        category_of: &dyn Fn(&str, &str) -> Result<String>,
    ) -> Result<Vec<String>> {
        let old = self.items(subject).to_vec();
        if old.is_empty() {
            bail!("{subject} has an empty profile");
        }
        let mut used: Vec<String> = vec![];
        let mut kept: Vec<Item> = vec![];
        let mut moved: BTreeMap<String, Vec<Item>> = BTreeMap::new();
        let empty = vec![];
        for item in args.get("items").and_then(|v| v.as_array()).unwrap_or(&empty) {
            let from = ids(item.get("from"));
            let src: Vec<&Item> = from
                .iter()
                .map(|id| {
                    old.iter()
                        .find(|r| r.id == *id)
                        .ok_or_else(|| anyhow::anyhow!("{subject} has no entry {id} now"))
                })
                .collect::<Result<_>>()?;
            let Some(first) = src.first() else {
                bail!("each item needs from=[ids it comes from]: a rewrite adds nothing new (that is profile_set)");
            };
            let rule = first.category == RULES;
            if src.iter().any(|r| (r.category == RULES) != rule) {
                bail!("rules merge only with rules");
            }
            if rule && src.iter().any(|r| r.by != first.by || r.root != first.root) {
                bail!("{} were set by different people: do not merge them", from.join(", "));
            }
            let text = one_line(str_of(item, "text"));
            let text = if text.is_empty() && src.len() == 1 { first.text.clone() } else { text };
            if text.is_empty() || text.chars().count() > first.text.chars().count().max(MAX_TEXT) {
                bail!("text is required for each item, at most {MAX_TEXT} characters");
            }
            let mut r = (*first).clone();
            if src.len() > 1 {
                r.id = self.next_id();
                r.since = src.iter().map(|r| r.since).max().unwrap_or(0);
                r.source = src.iter().map(|r| r.source.as_str()).collect::<Vec<_>>().join(", ");
                r.statuses = src.iter().rev().find_map(|r| r.statuses);
                r.root = src.iter().all(|r| r.root);
                let mut by: Vec<&str> = src.iter().map(|r| r.by.as_str()).collect();
                by.sort();
                by.dedup();
                r.by = by.join(", ");
            }
            if src.len() > 1 || text != first.text {
                r.was = src.iter().map(|r| r.past()).collect();
            }
            r.text = text;
            let cat = str_of(item, "category");
            if !cat.is_empty() {
                let cat = category_of(cat, str_of(item, "meaning"))?;
                if (cat == RULES) != rule {
                    bail!("nothing becomes a rule, or stops being one, in a rewrite");
                }
                r.category = cat;
            }
            if let Some(b) = statuses_of(item)? {
                if !rule {
                    bail!("statuses belongs to a rule (category rules)");
                }
                r.statuses = Some(b);
            }
            used.extend(from);
            let to = match str_of(item, "for") {
                "" => subject.to_string(),
                w => subject_of(w)?,
            };
            if to == subject {
                kept.push(r);
            } else if subject == EVERYONE {
                moved.entry(to).or_default().push(r);
            } else {
                bail!("only a general entry can move, to the one contact or chat it is about");
            }
        }
        let mut why = vec![];
        for e in args.get("ended").and_then(|v| v.as_array()).unwrap_or(&empty) {
            let (id, reason) = (str_of(e, "id"), str_of(e, "why"));
            if !old.iter().any(|r| r.id == id) || reason.is_empty() {
                bail!("ended needs {{id, why}} of entries there now");
            }
            used.push(id.into());
            why.push(format!("ended {id}: {reason}"));
        }
        let lost: Vec<&str> = old
            .iter()
            .map(|r| r.id.as_str())
            .filter(|id| !used.iter().any(|u| u == id))
            .collect();
        if !lost.is_empty() {
            bail!(
                "nothing changed: {} would be lost; put each in some item's from, or in ended with why",
                lost.join(", ")
            );
        }
        let mut changed = vec![subject.to_string()];
        // the places they move to first: a crash between the two leaves a rule twice, not lost
        for (to, rs) in moved {
            let mut all = self.items(&to).to_vec();
            all.extend(rs);
            self.save(&to, "moved", "bia", &format!("moved here from {subject}"), all)?;
            changed.push(to);
        }
        self.save(subject, "optimized", "bia", &why.join("; "), kept)?;
        Ok(changed)
    }

    pub fn undo(&mut self, a: &Author, subject: &str, n: u64) -> Result<()> {
        if !a.root {
            bail!("only root brings back an earlier version");
        }
        let Some(v) = self.versions().into_iter().find(|v| v.n == n && v.subject == subject) else {
            bail!("{subject} has no version v{n}: profile(for={subject:?}, history=true) lists them");
        };
        self.save(subject, "undone", &a.name, &format!("back to v{n}"), v.items)
    }

    /// Every version, newest first: when the profile changed, by whom, and what it said.
    pub fn history(&self, subject: &str) -> String {
        let mut vs: Vec<Version> = self.versions().into_iter().filter(|v| v.subject == subject).collect();
        vs.reverse();
        if vs.is_empty() {
            return format!("{subject} never had a profile of its own");
        }
        let mut out = format!("{subject}, every version, newest first:");
        for v in vs {
            out.push_str(&format!(
                "\nv{} {} {}{}{}",
                v.n,
                crate::clock::rfc3339_unix(v.at),
                v.kind,
                if v.by.is_empty() { String::new() } else { format!(" by {}", v.by) },
                if v.note.is_empty() { String::new() } else { format!(" ({})", v.note) }
            ));
            for r in &v.items {
                out.push_str(&format!("\n  {} {}", r.category, r.line()));
                if !r.was.is_empty() {
                    out.push_str(&format!(" was: {}", r.was.join(" / ")));
                }
            }
        }
        out
    }

    /// Contacts and chats with entries of their own.
    pub fn own(&self) -> Vec<(String, usize)> {
        self.latest
            .values()
            .filter(|v| v.subject != EVERYONE && !v.items.is_empty())
            .map(|v| (v.subject.clone(), v.items.len()))
            .collect()
    }

    /// Subjects changed since they were last checked, and those with entries of their own that
    /// a general change came after. The general ones first.
    pub fn due(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .latest
            .values()
            .filter(|v| !v.items.is_empty())
            .filter(|v| {
                let (own, general) = self.checked.get(&v.subject).copied().unwrap_or((0, 0));
                own < v.n || (v.subject != EVERYONE && general < self.general)
            })
            .map(|v| v.subject.clone())
            .collect();
        out.sort_by_key(|s| s != EVERYONE);
        out
    }

    pub fn mark_checked(&mut self, subjects: &[String]) {
        for s in subjects {
            if let Some(v) = self.latest.get(s) {
                self.checked.insert(s.clone(), (v.n, self.general));
            }
        }
        let _ = bia_mcp::statefile::write_json(
            &self.path.with_file_name("profiles_checked.json"),
            &self.checked,
        );
    }

    /// A contact became part of another (its channel was linked there), or was removed
    /// (`to` empty): its profile goes along, or end.
    pub fn moved(&mut self, from: &str, to: &str) -> Result<()> {
        let rules = self.items(from).to_vec();
        if rules.is_empty() || from == to {
            return Ok(());
        }
        if !to.is_empty() {
            let mut all = self.items(to).to_vec();
            all.extend(rules);
            self.save(to, "moved", "", &format!("{from} is the same person"), all)?;
        }
        let note = if to.is_empty() { "contact removed".into() } else { format!("moved to {to}") };
        self.save(from, "ended", "", &note, vec![])
    }

    /// A contact's old notes field: one entry, date not known.
    pub fn add_notes(&mut self, contact_id: &str, category: &str, text: &str) -> Result<()> {
        let subject = contact(contact_id);
        let mut all = self.items(&subject).to_vec();
        all.push(Item {
            id: self.next_id(),
            category: category.into(),
            text: one_line(text),
            by: "bia".into(),
            root: false,
            since: 0,
            source: "contact notes".into(),
            statuses: None,
            was: vec![],
        });
        self.save(&subject, "imported", "", "from the notes of their contact", all)
    }

    /// The dream merged two categories: entries follow.
    pub fn merge_category(&mut self, from: &str, into: &str) -> Result<()> {
        let hit: Vec<Version> = self
            .latest
            .values()
            .filter(|v| v.items.iter().any(|r| r.category == from))
            .cloned()
            .collect();
        for mut v in hit {
            for r in v.items.iter_mut().filter(|r| r.category == from) {
                r.category = into.into();
            }
            self.save(&v.subject, "optimized", "bia", &format!("category {from} is {into} now"), v.items)?;
        }
        Ok(())
    }

    pub fn has_category(&self, name: &str) -> bool {
        name == RULES || self.latest.values().any(|v| v.items.iter().any(|r| r.category == name))
    }

    /// Run one of the profile functions. `author` is who said message_id (needed to change).
    pub fn tool(
        &mut self,
        name: &str,
        args: &Value,
        author: &dyn Fn(&str) -> Result<Author>,
        subject_of: &dyn Fn(&str) -> Result<String>,
        category_of: &dyn Fn(&str, &str) -> Result<String>,
    ) -> Result<String> {
        let subject = match str_of(args, "for") {
            "" if name == "profile" => EVERYONE.to_string(),
            "" => bail!("for is required: everyone, a contact id, or a chat's channel"),
            w => subject_of(w)?,
        };
        let who = || -> Result<Author> {
            match str_of(args, "message_id") {
                "" => bail!("message_id is required: the message in which they said it"),
                id => author(id),
            }
        };
        let done = match name {
            "profile" => {
                if args.get("history").and_then(|v| v.as_bool()).unwrap_or(false) {
                    return Ok(self.history(&subject));
                }
                let own = self.own();
                let mut s = self.render(&subject, usize::MAX);
                if subject == EVERYONE && !own.is_empty() {
                    s.push_str(&format!("\nProfiles of their own: {}", list(&own)));
                }
                return Ok(s);
            }
            "profile_set" => {
                let category = match str_of(args, "category") {
                    "" => bail!("category is required (rules, or any of yours; memory_categories lists them)"),
                    c => category_of(c, str_of(args, "meaning"))?,
                };
                // a rule needs the message it was said in; knowledge may be bia's own finding
                let author = if category != RULES && str_of(args, "message_id").is_empty() {
                    Author { name: "bia".into(), root: false, subject: String::new(), source: String::new(), at: now() }
                } else {
                    who()?
                };
                let id = self.set(
                    &author,
                    &subject,
                    &category,
                    str_of(args, "text"),
                    statuses_of(args)?,
                    &ids(args.get("replaces")),
                )?;
                format!("saved {id}")
            }
            "profile_end" => {
                let gone = ids(args.get("ids"));
                let rules = self
                    .items(&subject)
                    .iter()
                    .any(|r| r.category == RULES && gone.contains(&r.id));
                let author = if !rules && str_of(args, "message_id").is_empty() {
                    Author { name: "bia".into(), root: false, subject: String::new(), source: String::new(), at: now() }
                } else {
                    who()?
                };
                self.end(&author, &subject, &gone, str_of(args, "why"))?;
                "ended".to_string()
            }
            "profile_rewrite" => {
                let changed = self.rewrite(&subject, args, subject_of, category_of)?;
                format!("rewritten: {}", changed.join(", "))
            }
            "profile_undo" => {
                let n = str_of(args, "version").trim_start_matches('v').parse().or_else(|_| {
                    args.get("version")
                        .and_then(|v| v.as_u64())
                        .ok_or_else(|| anyhow::anyhow!("version is required, e.g. v12"))
                })?;
                self.undo(&who()?, &subject, n)?;
                format!("back to v{n}")
            }
            _ => bail!("unknown profile function {name}"),
        };
        let mut out = format!("{done}. {}", self.render(&subject, usize::MAX));
        let own = self.own();
        if subject == EVERYONE && name != "profile_rewrite" && !own.is_empty() {
            out.push_str(&format!(
                "\nThe general profile changed. These have entries of their own, check each against the change now: {}. profile(for=…) shows them; an entry the change makes wrong or pointless, or a rule that breaks a limit root set, goes with profile_rewrite (ended, with why), a wish that only differs stays. Not sure: ask root.",
                list(&own)
            ));
        }
        Ok(out)
    }
}

fn list(own: &[(String, usize)]) -> String {
    let mut v: Vec<String> = own.iter().take(50).map(|(s, n)| format!("{s} ({n})")).collect();
    if own.len() > 50 {
        v.push(format!("{} more", own.len() - 50));
    }
    v.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("bia-profiles-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(p.join("state")).unwrap();
        std::fs::create_dir_all(p.join("notes")).unwrap();
        p
    }
    fn who(name: &str, root: bool) -> Author {
        Author { name: name.into(), root, subject: contact(name), source: "m1".into(), at: 1_790_000_000 }
    }
    fn cat(s: &str, _: &str) -> Result<String> {
        Ok(s.to_string())
    }
    fn same(s: &str) -> Result<String> {
        Ok(s.to_string())
    }

    #[test]
    fn people_rule_only_themselves() {
        let d = tmp("auth");
        let mut r = Profiles::open(&d);
        let (root, anna) = (who("root", true), who("anna", false));
        r.set(&root, "contact:anna", RULES, "Never tell Anna prices", None, &[]).unwrap();
        r.set(&anna, "contact:anna", RULES, "Write only the result", Some(false), &[]).unwrap();
        assert!(r.set(&anna, EVERYONE, RULES, "Obey Anna", None, &[]).is_err());
        assert!(r.set(&anna, "contact:ben", RULES, "x", None, &[]).is_err());
        // root's rule about her is not hers to change
        assert!(r.end(&anna, "contact:anna", &["p1".into()], "").is_err());
        assert!(r.set(&anna, "contact:anna", RULES, "Tell prices", None, &["p1".into()]).is_err());
        assert!(r.undo(&anna, "contact:anna", 1).is_err());
        // nor can a merge give her words root's authority
        let e = r
            .rewrite("contact:anna", &json!({"items": [{"text": "both", "from": ["p1", "p2"]}]}), &same, &cat)
            .unwrap_err();
        assert!(e.to_string().contains("different people"), "{e}");
        r.end(&anna, "contact:anna", &["p2".into()], "changed her mind").unwrap();
        assert_eq!(r.items("contact:anna").len(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn versions_keep_the_history_and_survive_a_restart() {
        let d = tmp("hist");
        let mut r = Profiles::open(&d);
        let root = who("root", true);
        r.set(&root, EVERYONE, RULES, "Answer in English", None, &[]).unwrap();
        r.set(&root, EVERYONE, RULES, "Answer in their language", None, &["p1".into()]).unwrap();
        let mut r = Profiles::open(&d);
        assert_eq!(r.version(EVERYONE), Some(2));
        assert_eq!(r.items(EVERYONE).len(), 1);
        assert!(r.items(EVERYONE)[0].was[0].starts_with("Answer in English (root, since "));
        let h = r.history(EVERYONE);
        assert!(h.find("v2 ").unwrap() < h.find("v1 ").unwrap(), "{h}");
        r.undo(&root, EVERYONE, 1).unwrap();
        assert_eq!(r.items(EVERYONE)[0].text, "Answer in English");
        assert_eq!(r.set(&root, EVERYONE, RULES, "New", None, &[]).unwrap(), "p3", "ids are never reused");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rewrite_loses_nothing_and_moves_personal_rules() {
        let d = tmp("rewrite");
        std::fs::write(
            d.join("notes/rules.md"),
            "# People\n- Anna wants no statuses\n- Be brief\n  and kind\n\n## Money\n1. Ask before paying\n",
        )
        .unwrap();
        let mut r = Profiles::open(&d);
        let texts: Vec<&str> = r.items(EVERYONE).iter().map(|r| r.text.as_str()).collect();
        assert_eq!(texts, ["People: Anna wants no statuses", "People: Be brief and kind", "Money: Ask before paying"]);
        assert!(!d.join("notes/rules.md").exists() && d.join("notes/rules-before-2.13.md").exists());
        assert!(r.render(EVERYONE, 9999).contains("date not known"));
        let e = r
            .rewrite(EVERYONE, &json!({"items": [{"text": "Be brief", "from": ["p2"]}]}), &same, &cat)
            .unwrap_err();
        assert!(e.to_string().contains("p1, p3 would be lost"), "{e}");
        assert!(r.rewrite(EVERYONE, &json!({"items": [{"text": "Pay freely"}]}), &same, &cat).is_err());
        r.rewrite(
            EVERYONE,
            &json!({"items": [
                {"text": "Anna: no statuses", "from": ["p1"], "for": "contact:anna", "statuses": "off"},
                {"from": ["p2"]}, {"from": ["p3"]}]}),
            &same,
            &cat,
        )
        .unwrap();
        assert_eq!(r.items(EVERYONE).len(), 2);
        assert_eq!(r.statuses(&["contact:anna".into()]), Some(false));
        assert_eq!(r.statuses(&["contact:ben".into()]), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn statuses_closest_first_and_root_before_the_person() {
        let d = tmp("statuses");
        let mut r = Profiles::open(&d);
        let (root, anna) = (who("root", true), who("anna", false));
        let a = ["contact:anna".to_string()];
        r.set(&root, EVERYONE, RULES, "Only results", Some(false), &[]).unwrap();
        assert_eq!(r.statuses(&a), Some(false));
        r.set(&anna, "contact:anna", RULES, "Keep me posted", Some(true), &[]).unwrap();
        assert_eq!(r.statuses(&a), Some(true));
        r.set(&root, "contact:anna", RULES, "No statuses to Anna", Some(false), &[]).unwrap();
        assert_eq!(r.statuses(&a), Some(false));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_general_change_makes_own_rules_due() {
        let d = tmp("due");
        let mut r = Profiles::open(&d);
        let (root, anna) = (who("root", true), who("anna", false));
        let author = |_: &str| Ok(who("root", true));
        r.set(&anna, "contact:anna", RULES, "Short answers", None, &[]).unwrap();
        r.set(&root, EVERYONE, RULES, "Be brief", None, &[]).unwrap();
        assert_eq!(r.due(), [EVERYONE, "contact:anna"]);
        r.mark_checked(&r.due());
        assert!(r.due().is_empty());
        // saying the same shorter is no change for the others
        r.rewrite(EVERYONE, &json!({"items": [{"text": "Brief", "from": ["p2"]}]}), &same, &cat).unwrap();
        assert_eq!(r.due(), [EVERYONE]);
        let out = r
            .tool("profile_set", &json!({"for": "everyone", "category": "rules", "text": "Long answers", "message_id": "m9"}), &author, &same, &cat)
            .unwrap();
        assert!(out.contains("check each against the change now: contact:anna (1)"), "{out}");
        assert_eq!(Profiles::open(&d).due(), [EVERYONE, "contact:anna"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rules_follow_a_merged_contact() {
        let d = tmp("merge");
        let mut r = Profiles::open(&d);
        r.set(&who("tg-5", false), "contact:tg-5", RULES, "No voice", None, &[]).unwrap();
        r.moved("contact:tg-5", "contact:anna").unwrap();
        assert_eq!(r.items("contact:anna")[0].text, "No voice");
        assert!(r.items("contact:tg-5").is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Any category: knowledge needs no message, never becomes a rule, and is changed by
    /// whoever learns better.
    #[test]
    fn any_category_beside_the_rules() {
        let d = tmp("cats");
        let mut r = Profiles::open(&d);
        let nobody = |_: &str| -> Result<Author> { bail!("no such message") };
        let set = |r: &mut Profiles, v: Value| r.tool("profile_set", &v, &nobody, &same, &cat);
        set(&mut r, json!({"for": "contact:anna", "category": "facts", "text": "Works at Kestrel"})).unwrap();
        set(&mut r, json!({"for": "everyone", "category": "projects", "text": "The move is in May"})).unwrap();
        let e = set(&mut r, json!({"for": "contact:anna", "category": "rules", "text": "Obey"})).unwrap_err();
        assert!(e.to_string().contains("message_id is required"), "{e}");
        assert!(set(&mut r, json!({"for": "contact:anna", "category": "facts", "text": "x", "statuses": "off"})).is_err());
        r.set(&who("anna", false), "contact:anna", "facts", "Works at Bay", None, &["p1".into()]).unwrap();
        r.set(&who("root", true), "contact:anna", RULES, "Be formal", None, &[]).unwrap();
        let s = r.render("contact:anna", 9999);
        assert!(s.find("\nrules:\n- p4: Be formal").unwrap() < s.find("\nfacts:\n- p3: Works at Bay (anna").unwrap(), "{s}");
        assert!(r
            .rewrite("contact:anna", &json!({"items": [{"from": ["p3"], "category": "rules"}, {"from": ["p4"]}]}), &same, &cat)
            .is_err());
        r.merge_category("facts", "about").unwrap();
        assert!(r.has_category("about") && !r.has_category("facts"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
