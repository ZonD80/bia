//! Who may set rules for whom, and rules that travel between bias with their proof.
//!
//! *Grants* are root's words on this bia, kept here only: "Ines may set rules for customers and
//! may delegate". A grantee is this bia itself, another bia trusted both ways, or a person.
//!
//! *Logs.* What a bia decides under such a right it signs with its CA key and appends to its own
//! log: `rule`, `delegate`, `end` (its own entries, or those of whoever it delegated to) and
//! `check` (a colleague check's outcome). Every entry carries the sha256 of the one before it, so
//! a changed, dropped or second version of an entry shows. Anyone may carry a log on; nobody can
//! alter it. The signed part holds only the salted hash of the text, so a text can be withheld
//! (`only`) or erased and the log still holds together.
//!
//! *What binds here* is worked out each time: a rule counts when a chain of live delegations
//! leads from a grant of this bia's root to the rule's issuer, each covering the person. So
//! authority only shrinks on the way down, and ending or expiry anywhere stops all below it.
//!
//! *Exchange* is between programs (`data` frames of the web link): colleagues tell each other
//! how far they have every log (`sync`), and send what the other lacks (`log`). The heads a
//! colleague reported are its receipts.
//!
//! *Colleague checks* (`ask`/`answer`): each answers alone, the asker's program counts. The
//! outcome can only pause; it never permits.
//!
//! state/rules/authority.json and state/rules/log-<issuer>.jsonl.
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const CH_COLLEAGUES: &str = "colleagues";
/// Frames on their way to the agent loop (never shown to the model).
pub const CH_PEER_DATA: &str = "peer_data";
/// How far a right can be passed on below root.
const MAX_DEPTH: usize = 6;
const MAX_LOGS: usize = 200;
const MAX_ENTRIES: usize = 10_000;
/// An entry's text in all (a rule itself is at most profiles::MAX_TEXT).
const MAX_BODY: usize = 24_000;
/// One frame of a log.
const FRAME_BYTES: usize = 400_000;
const DAY: u64 = 86_400;
/// A right passed on without a date lasts this long.
pub const DEFAULT_DAYS: u64 = 90;
const CHECK_MAX_MIN: u64 = 240;
/// A pause nobody lifts ends by itself.
const PAUSE_DAYS: u64 = 7;

/// A contact as rules see it. Ids are what other bias know them by too (platform ids).
#[derive(Clone, Debug, Default)]
pub struct Who {
    pub name: String,
    pub ids: Vec<String>,
    pub root: bool,
    pub group: bool,
    /// one of the team: a colleague bia, or someone root gave a right of their own
    pub team: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Scope {
    /// everybody but root, colleagues and people with rights of their own
    #[serde(default)]
    pub all: bool,
    #[serde(default)]
    pub ids: Vec<String>,
    #[serde(default)]
    pub names: Vec<String>,
}

impl Scope {
    pub fn of(who: &[&Who]) -> Scope {
        Scope {
            all: false,
            ids: who.iter().flat_map(|w| w.ids.clone()).collect(),
            names: who.iter().map(|w| w.name.clone()).collect(),
        }
    }
    fn names(&self, w: &Who) -> bool {
        self.ids.iter().any(|i| w.ids.contains(i))
    }
    /// As a right: whether rules may be set for them.
    fn permits(&self, w: &Who) -> bool {
        !w.root && (self.names(w) || (self.all && !w.team))
    }
    /// As a rule: whether it is about them (a group has the rules of the people in it).
    fn covers(&self, w: &Who) -> bool {
        !w.root && (self.names(w) || (self.all && !w.team && !w.group))
    }
    /// Whether a right with scope `o` holds all of this one.
    fn within(&self, o: &Scope) -> bool {
        o.all || (!self.all && self.ids.iter().any(|i| o.ids.contains(i)))
    }
    /// Whether an entry with this scope takes the whole place of one with scope `o`.
    fn holds_all_of(&self, o: &Scope) -> bool {
        self.all || (!o.all && o.ids.iter().all(|i| self.ids.contains(i)))
    }
    pub fn say(&self) -> String {
        if self.all {
            "everyone outside the team".into()
        } else {
            self.names.join(", ")
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ref {
    pub issuer: String,
    pub n: u64,
}

/// Root's word on this bia.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Grant {
    pub id: String,
    pub name: String,
    /// a bia (this one too): its CA fingerprint
    #[serde(default)]
    pub ca: String,
    /// a person: their contact id
    #[serde(default)]
    pub contact: String,
    pub scope: Scope,
    #[serde(default)]
    pub may_delegate: bool,
    /// unix time, 0 = until root ends it
    #[serde(default)]
    pub until: u64,
    pub since: u64,
    /// root's message
    pub source: String,
    #[serde(default)]
    pub ended: u64,
    #[serde(default)]
    pub why: String,
}

impl Grant {
    fn live(&self, now: u64) -> bool {
        self.ended == 0 && (self.until == 0 || self.until > now)
    }
}

/// The text of an entry; the log signs its hash.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Body {
    pub salt: String,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub statuses: Option<bool>,
    /// own entries this one takes the place of, for the people it is about
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<u64>,
    #[serde(default)]
    pub until: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to_name: String,
    #[serde(default)]
    pub may_delegate: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ends: Vec<Ref>,
    /// pauses of colleague checks this lifts
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lifts: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// CA fingerprints of the colleagues who may have the text (empty: all colleagues)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rec {
    pub n: u64,
    pub prev: String,
    pub at: u64,
    pub kind: String,
    /// sha256 of `text`
    pub body: String,
    pub sig: String,
    /// the Body as signed (None: withheld or erased)
    #[serde(default)]
    pub text: Option<String>,
    /// who brought it here ("" = own), and when
    #[serde(default)]
    pub via: String,
    #[serde(default)]
    pub got: u64,
    #[serde(skip)]
    parsed: Option<Body>,
}

fn message(issuer: &str, r: &Rec) -> String {
    format!(
        "bia-rules-v1\n{issuer}\n{}\n{}\n{}\n{}\n{}",
        r.n, r.prev, r.at, r.kind, r.body
    )
}

impl Rec {
    /// What the next entry names (the signature is left out: it is not unique).
    fn hash(&self, issuer: &str) -> String {
        bia_pki::hex_sha256(message(issuer, self).as_bytes())
    }
    fn read(&mut self) {
        // a text that no longer matches (memory_cut erased something in it) is no text
        if self.text.as_ref().is_some_and(|t| bia_pki::hex_sha256(t.as_bytes()) != self.body) {
            self.text = None;
        }
        self.parsed = self.text.as_ref().and_then(|t| serde_json::from_str::<Body>(t).ok()).map(|mut b| {
            // another program wrote it: one line each, and no longer than ours
            b.text = quote(&b.text, if self.kind == "check" { MAX_BODY } else { crate::profiles::MAX_TEXT });
            b.why = quote(&b.why, crate::profiles::MAX_TEXT);
            b.to_name = clean_name(&b.to_name);
            b.scope.names = b.scope.names.iter().map(|n| quote(n, 80)).collect();
            b
        });
    }
}

#[derive(Clone, Debug, Default)]
pub struct Log {
    pub issuer: String,
    pub name: String,
    pub ca: String,
    recs: Vec<Rec>,
}

#[derive(Serialize, Deserialize)]
struct Head {
    issuer: String,
    name: String,
    ca: String,
}

impl Log {
    /// For whom later entries took the place of entry `n`.
    fn replaced(&self, n: u64, fork: u64) -> impl Iterator<Item = &Scope> {
        self.recs
            .iter()
            .filter(move |r| r.n < fork && r.kind == "rule")
            .filter_map(|r| r.parsed.as_ref())
            .filter(move |b| b.replaces.contains(&n))
            .map(|b| &b.scope)
    }
    fn head(&self) -> (u64, String) {
        self.recs
            .last()
            .map_or((0, String::new()), |r| (r.n, r.hash(&self.issuer)))
    }
}

type Heads = BTreeMap<String, (u64, String)>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Colleague {
    /// how far they said they have each log
    #[serde(default)]
    heads: Heads,
    #[serde(default)]
    heard: u64,
    #[serde(default)]
    asked: u64,
    #[serde(default)]
    tries: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Answer {
    /// pause, fine or unknown
    pub view: String,
    pub why: String,
    #[serde(default)]
    pub heard_from: Vec<String>,
    #[serde(default)]
    pub at: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Check {
    pub id: String,
    /// "" = this bia asked
    #[serde(default)]
    pub from: String,
    pub about: Scope,
    pub question: String,
    #[serde(default)]
    pub to: Vec<String>,
    pub until: u64,
    #[serde(default)]
    pub answers: BTreeMap<String, Answer>,
    #[serde(default)]
    pub closed: u64,
}

/// What a colleague check put on hold here.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Pause {
    /// the check
    id: String,
    /// who asked ("" = this bia)
    from: String,
    about: Scope,
    text: String,
    since: u64,
    until: u64,
    #[serde(default)]
    ended: u64,
    /// whoever may end it was asked once more, a day later
    #[serde(default)]
    reminded: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    grants: Vec<Grant>,
    #[serde(default)]
    next: u64,
    /// entries root ended on this bia
    #[serde(default)]
    ended: Vec<Ref>,
    #[serde(default)]
    colleagues: BTreeMap<String, Colleague>,
    /// issuer → the entry from which two versions of its log exist
    #[serde(default)]
    forks: BTreeMap<String, u64>,
    #[serde(default)]
    checks: Vec<Check>,
    #[serde(default)]
    pauses: Vec<Pause>,
}

/// A signed rule that binds here, for one subject.
#[derive(Clone, Debug, PartialEq)]
pub struct Bound {
    pub id: String,
    /// the id the model gets: the same at every colleague, and it names nobody
    pub short: String,
    pub text: String,
    /// the reason given when it was set
    pub why: String,
    pub statuses: Option<bool>,
    /// "root", …, the issuer
    pub chain: Vec<String>,
    pub since: u64,
    pub until: u64,
    pub via: String,
    pub got: u64,
    /// a rule for everyone outside the team: told once, in the general profile
    pub all: bool,
}

/// What the program must do after a frame or a tick.
#[derive(Default, Debug)]
pub struct Todo {
    /// (peer, data) to send
    pub send: Vec<(String, Value)>,
    /// for the model, as system|colleagues
    pub tell: Vec<String>,
    /// for the console only
    pub note: Vec<String>,
}

impl Todo {
    fn add(&mut self, o: Todo) {
        self.send.extend(o.send);
        self.tell.extend(o.tell);
        self.note.extend(o.note);
    }
}

struct Me {
    pki: bia_pki::Pki,
    ca: String,
    pem: String,
}

pub struct Authority {
    dir: PathBuf,
    files: PathBuf,
    st: State,
    logs: BTreeMap<String, Log>,
    me: Option<Me>,
    /// trusted bias now: name → CA fingerprint
    peers: BTreeMap<String, String>,
}

/// Entries that no longer count.
type Dead = BTreeSet<Ref>;

fn stamp(t: u64) -> String {
    crate::clock::rfc3339_unix(t)[..10].to_string()
}

fn clean_name(s: &str) -> String {
    let n: String = s
        .chars()
        .filter(|c| c.is_alphanumeric() || "-_.".contains(*c))
        .take(40)
        .collect();
    if n.is_empty() { "bia".into() } else { n }
}

/// Another bia's words, on one line and short.
fn quote(s: &str, max: usize) -> String {
    let t = s.split_whitespace().collect::<Vec<_>>().join(" ");
    t.chars().take(max).collect()
}

impl Authority {
    pub fn open(files: &Path) -> Authority {
        let dir = files.join("state").join("rules");
        let mut a = Authority {
            st: bia_mcp::statefile::read_or_default(&dir.join("authority.json")),
            dir,
            files: files.into(),
            logs: BTreeMap::new(),
            me: None,
            peers: BTreeMap::new(),
        };
        a.reload();
        a
    }

    /// Read the logs again (memory_cut erased something in them).
    pub fn reload(&mut self) {
        self.logs.clear();
        for e in std::fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.starts_with("log-") || !name.ends_with(".jsonl") {
                continue;
            }
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            let mut lines = text.lines();
            let Some(h) = lines.next().and_then(|l| serde_json::from_str::<Head>(l).ok()) else {
                continue;
            };
            let mut log = Log { issuer: h.issuer, name: h.name, ca: h.ca, recs: vec![] };
            for l in lines {
                // a line cut off by a crash, or anything that does not follow: colleagues have it
                let Ok(mut r) = serde_json::from_str::<Rec>(l) else { break };
                let (n, hash) = log.head();
                if r.n != n + 1 || r.prev != hash {
                    break;
                }
                r.read();
                log.recs.push(r);
            }
            self.logs.insert(log.issuer.clone(), log);
        }
    }

    fn save(&self) {
        let _ = std::fs::create_dir_all(&self.dir);
        let _ = bia_mcp::statefile::write_json(&self.dir.join("authority.json"), &self.st);
    }

    fn log_path(&self, issuer: &str) -> PathBuf {
        self.dir.join(format!("log-{issuer}.jsonl"))
    }

    fn write_log(&self, issuer: &str) -> Result<()> {
        let log = &self.logs[issuer];
        let mut s = serde_json::to_string(&Head {
            issuer: log.issuer.clone(),
            name: log.name.clone(),
            ca: log.ca.clone(),
        })?;
        for r in &log.recs {
            s.push('\n');
            s.push_str(&serde_json::to_string(r)?);
        }
        s.push('\n');
        std::fs::create_dir_all(&self.dir)?;
        let p = self.log_path(issuer);
        let tmp = p.with_extension("tmp");
        std::fs::write(&tmp, s)?;
        std::fs::File::open(&tmp)?.sync_all()?;
        std::fs::rename(&tmp, &p)?;
        Ok(())
    }

    fn append(&mut self, issuer: &str, rec: Rec) -> Result<()> {
        let fresh = !self.log_path(issuer).exists();
        let line = rec.clone();
        self.logs.get_mut(issuer).expect("a known log").recs.push(rec);
        let done = if fresh {
            self.write_log(issuer)
        } else {
            crate::dream::append_jsonl(&self.log_path(issuer), &line)
        };
        if done.is_err() {
            self.logs.get_mut(issuer).expect("a known log").recs.pop();
        }
        done
    }

    fn me(&mut self) -> Result<&Me> {
        if self.me.is_none() {
            let pki = bia_pki::Pki::load_or_create(&self.files)?;
            self.me = Some(Me { ca: pki.ca_sha256()?, pem: pki.ca_pem()?, pki });
        }
        Ok(self.me.as_ref().expect("just set"))
    }

    pub fn my_ca(&mut self) -> Result<String> {
        Ok(self.me()?.ca.clone())
    }

    /// Whether anything here was ever used (else nothing needs the keys or the web link).
    pub fn in_use(&self) -> bool {
        !self.st.grants.is_empty() || !self.logs.is_empty() || !self.st.colleagues.is_empty()
    }

    pub fn set_peers(&mut self, peers: BTreeMap<String, String>) {
        self.peers = peers;
    }

    fn is_colleague(&self, peer: &str) -> bool {
        self.st.colleagues.contains_key(peer) && self.peers.contains_key(peer)
    }

    // ---------------------------------------------------------------- what counts

    /// A name people and the model use for an issuer; two of one name get their fingerprint.
    fn label(&self, issuer: &str) -> String {
        if self.me.as_ref().is_some_and(|m| m.ca == issuer) {
            return "you".into();
        }
        let name = self.logs.get(issuer).map(|l| l.name.clone()).unwrap_or_default();
        if self.logs.values().filter(|l| l.name == name).count() > 1 || name == "you" {
            return format!("{name}.{}", &issuer[..issuer.len().min(6)]);
        }
        name
    }

    /// Entries that are over: ended by their issuer, by someone above it, by root here,
    /// replaced, or after a fork. Worked out from the top down, so an end counts only from
    /// someone whose own right still stands.
    fn dead(&self, now: u64) -> Dead {
        let mut dead: Dead = self.st.ended.iter().cloned().collect();
        for (issuer, log) in &self.logs {
            let fork = self.st.forks.get(issuer).copied().unwrap_or(u64::MAX);
            for r in &log.recs {
                if r.n >= fork {
                    dead.insert(Ref { issuer: issuer.clone(), n: r.n });
                }
                let Some(b) = &r.parsed else { continue };
                for old in log.recs.iter().filter(|x| r.n < fork && b.replaces.contains(&x.n)) {
                    // one for fewer people leaves the old one to the others (Log::replaced)
                    if old.parsed.as_ref().map_or(true, |o| b.scope.holds_all_of(&o.scope)) {
                        dead.insert(Ref { issuer: issuer.clone(), n: old.n });
                    }
                }
                dead.extend(b.ends.iter().filter(|e| e.issuer == *issuer).cloned());
            }
        }
        let mut level: Vec<String> = self
            .st
            .grants
            .iter()
            .filter(|g| g.live(now) && g.may_delegate && !g.ca.is_empty())
            .map(|g| g.ca.clone())
            .collect();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        for _ in 0..MAX_DEPTH {
            let mut next = vec![];
            for issuer in level {
                if !seen.insert(issuer.clone()) {
                    continue;
                }
                let below = self.below(&issuer, &dead, now);
                let ends: Vec<Ref> = self
                    .logs
                    .get(&issuer)
                    .into_iter()
                    .flat_map(|l| l.recs.iter())
                    .filter_map(|r| r.parsed.as_ref())
                    .flat_map(|b| b.ends.iter())
                    .filter(|e| below.contains(&e.issuer) && !seen.contains(&e.issuer))
                    .cloned()
                    .collect();
                dead.extend(ends);
                next.extend(self.given(&issuer, &dead, now).filter(|(_, b)| b.may_delegate).map(|(_, b)| b.to.clone()));
            }
            level = next;
        }
        dead
    }

    /// Live delegations an issuer made.
    fn given<'a>(&'a self, issuer: &str, dead: &'a Dead, now: u64) -> impl Iterator<Item = (u64, &'a Body)> {
        let issuer = issuer.to_string();
        self.logs
            .get(&issuer)
            .into_iter()
            .flat_map(|l| l.recs.iter())
            .filter(|r| r.kind == "delegate")
            .filter_map(|r| r.parsed.as_ref().map(|b| (r.n, b)))
            .filter(move |(n, b)| {
                (b.until == 0 || b.until > now) && !dead.contains(&Ref { issuer: issuer.clone(), n: *n })
            })
    }

    /// Everyone whose right comes through `issuer`.
    fn below(&self, issuer: &str, dead: &Dead, now: u64) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut todo = vec![issuer.to_string()];
        while let Some(i) = todo.pop() {
            for (_, b) in self.given(&i, dead, now) {
                if b.to != issuer && out.insert(b.to.clone()) {
                    todo.push(b.to.clone());
                }
            }
        }
        out
    }

    /// The shortest line of rights from root to `issuer` where every step passes `ok`.
    fn chain(
        &self,
        issuer: &str,
        ok: &dyn Fn(&Scope) -> bool,
        delegate: bool,
        dead: &Dead,
        now: u64,
        seen: &mut Vec<String>,
    ) -> Option<Vec<String>> {
        if seen.len() >= MAX_DEPTH || seen.iter().any(|s| s == issuer) {
            return None;
        }
        if let Some(g) = self
            .st
            .grants
            .iter()
            .find(|g| g.ca == issuer && g.live(now) && (!delegate || g.may_delegate) && ok(&g.scope))
        {
            return Some(vec!["root".into(), g.name.clone()]);
        }
        seen.push(issuer.into());
        let mut best: Option<Vec<String>> = None;
        for from in self.logs.keys() {
            let Some((_, b)) = self
                .given(from, dead, now)
                .find(|(_, b)| b.to == issuer && (!delegate || b.may_delegate) && ok(&b.scope))
            else {
                continue;
            };
            if let Some(mut c) = self.chain(from, ok, true, dead, now, seen) {
                c.push(b.to_name.clone());
                if best.as_ref().is_none_or(|x| c.len() < x.len()) {
                    best = Some(c);
                }
            }
        }
        seen.pop();
        best
    }

    /// `w` with whether it is of the team: then a rule for everyone is not about it.
    fn placed(&self, subject: &str, w: &Who, now: u64) -> Who {
        let id = subject.strip_prefix("contact:").unwrap_or("");
        let team = !id.is_empty()
            && (self.is_colleague(id) || self.st.grants.iter().any(|g| g.live(now) && g.contact == id));
        Who { team, ..w.clone() }
    }

    /// The signed rules that bind here for each, the highest right first, then the newest;
    /// a colleague check's pause before all.
    pub fn bound(&self, who: &[(String, Who)], now: u64) -> BTreeMap<String, Vec<Bound>> {
        let dead = self.dead(now);
        who.iter()
            .map(|(s, w)| (s.clone(), self.bound_one(&self.placed(s, w, now), &dead, now)))
            .filter(|(_, b)| !b.is_empty())
            .collect()
    }

    /// The signed rules for everyone outside the team.
    pub fn bound_all(&self, now: u64) -> Vec<Bound> {
        let anyone = Who { name: "anyone".into(), ..Default::default() };
        self.bound_one(&anyone, &self.dead(now), now).into_iter().filter(|b| b.all).collect()
    }

    fn bound_one(&self, w: &Who, dead: &Dead, now: u64) -> Vec<Bound> {
        let mut out = vec![];
        for (issuer, log) in &self.logs {
            let mut chain: Option<Option<Vec<String>>> = None;
            let fork = self.st.forks.get(issuer).copied().unwrap_or(u64::MAX);
            for r in log.recs.iter().filter(|r| r.kind == "rule") {
                let Some(b) = &r.parsed else { continue };
                if (b.until != 0 && b.until <= now)
                    || !b.scope.covers(w)
                    || dead.contains(&Ref { issuer: issuer.clone(), n: r.n })
                    || log.replaced(r.n, fork).any(|s| s.covers(w))
                {
                    continue;
                }
                let c = chain.get_or_insert_with(|| {
                    self.chain(issuer, &|s| s.permits(w), false, dead, now, &mut vec![])
                });
                let Some(c) = c else { break };
                out.push(Bound {
                    id: format!("{}#{}", self.label(issuer), r.n),
                    short: short(issuer, r.n),
                    text: b.text.clone(),
                    // whose message it followed is told only by describe()
                    why: b.why.rfind(" (after ").map_or(b.why.as_str(), |i| &b.why[..i]).to_string(),
                    statuses: b.statuses,
                    chain: c.clone(),
                    since: r.at,
                    until: b.until,
                    via: r.via.clone(),
                    got: r.got,
                    all: b.scope.all
                        && self.chain(issuer, &|s| s.all, false, dead, now, &mut vec![]).is_some(),
                });
            }
        }
        out.sort_by(|a, b| a.chain.len().cmp(&b.chain.len()).then(b.since.cmp(&a.since)));
        for p in self.st.pauses.iter().rev().filter(|p| p.about.covers(w) && self.paused(p, w, dead, now)) {
            out.insert(0, Bound {
                id: p.id.clone(),
                short: p.id.clone(),
                text: p.text.clone(),
                why: String::new(),
                statuses: None,
                chain: vec![format!("colleague check by {}", if p.from.is_empty() { "you" } else { &p.from })],
                since: p.since,
                until: p.until,
                via: String::new(),
                got: p.since,
                all: false,
            });
        }
        out
    }

    /// A pause stands until its time is up, or root here or someone with a right for them
    /// lifts it.
    fn paused(&self, p: &Pause, w: &Who, dead: &Dead, now: u64) -> bool {
        p.ended == 0
            && p.until > now
            && !self.logs.iter().any(|(issuer, l)| {
                l.recs.iter().any(|r| {
                    r.kind == "end"
                        && !dead.contains(&Ref { issuer: issuer.clone(), n: r.n })
                        && r.parsed.as_ref().is_some_and(|b| b.lifts.contains(&p.id))
                }) && self.chain(issuer, &|s| s.permits(w), false, dead, now, &mut vec![]).is_some()
            })
    }

    /// The live grant under which this person's word is a rule about `w` (a bia signs its
    /// rules instead).
    pub fn person_may(&self, contact: &str, subject: &str, w: &Who, now: u64) -> Option<&Grant> {
        let w = &self.placed(subject, w, now);
        self.st
            .grants
            .iter()
            .find(|g| g.live(now) && g.ca.is_empty() && g.contact == contact && g.scope.permits(w))
    }

    /// Whether another bia whose word this is holds a right here.
    pub fn signs(&self, contact: &str) -> bool {
        self.peers.get(contact).is_some_and(|ca| {
            self.st.grants.iter().any(|g| g.ca == *ca) || self.logs.contains_key(ca)
        })
    }

    /// What may be done here by delegation, for the general profile ("" = nothing).
    pub fn rights(&self, now: u64) -> String {
        let until = |u: u64| if u == 0 { String::new() } else { format!(", until {}", stamp(u)) };
        let mut out: Vec<String> = vec![];
        if let Some(me) = self.me.as_ref().map(|m| m.ca.as_str()) {
            for g in self.st.grants.iter().filter(|g| g.live(now) && g.ca == me) {
                out.push(format!(
                    "- You may set rules for {}{}{}: rule_set{}.",
                    g.scope.say(),
                    if g.may_delegate { " and pass that right on" } else { "" },
                    until(g.until),
                    if g.may_delegate { ", delegation_set" } else { "" }
                ));
            }
            let dead = self.dead(now);
            for issuer in self.logs.keys() {
                for (_, b) in self.given(issuer, &dead, now).filter(|(_, b)| b.to == me) {
                    let ok = |s: &Scope| b.scope.within(s);
                    if self.chain(issuer, &ok, true, &dead, now, &mut vec![]).is_some() {
                        out.push(format!(
                            "- You may set rules for {}{}{}: rule_set{}.",
                            b.scope.say(),
                            if b.may_delegate { " and pass that right on" } else { "" },
                            until(b.until),
                            if b.may_delegate { ", delegation_set" } else { "" }
                        ));
                    }
                }
            }
        }
        if self.st.grants.iter().any(|g| g.live(now) && g.ca.is_empty()) {
            out.push("- A person root trusts with it may set rules for others in their own messages: profile_set with that message's id. The program knows who may, and refuses the rest.".into());
        }
        out.join("\n")
    }

    pub fn grant_live(&self, id: &str, now: u64) -> bool {
        self.st.grants.iter().any(|g| g.id == id && g.live(now))
    }

    // ---------------------------------------------------------------- root's words

    #[allow(clippy::too_many_arguments)]
    pub fn grant(
        &mut self,
        name: &str,
        ca: &str,
        contact: &str,
        scope: Scope,
        may_delegate: bool,
        until: u64,
        source: &str,
        now: u64,
    ) -> Result<String> {
        self.st.next += 1;
        let id = format!("g{}", self.st.next);
        self.st.grants.push(Grant {
            id: id.clone(),
            name: clean_name(name),
            ca: ca.into(),
            contact: contact.into(),
            scope,
            may_delegate,
            until,
            since: now,
            source: source.into(),
            ..Default::default()
        });
        // root trusts them anew: of a log with two versions, take what colleagues hold now
        if let Some(n) = self.st.forks.remove(ca) {
            if let Some(l) = self.logs.get_mut(ca) {
                l.recs.retain(|r| r.n < n);
            }
            if self.logs.contains_key(ca) {
                self.write_log(ca)?;
            }
        }
        if !contact.is_empty() && self.peers.contains_key(contact) {
            self.add_colleague(contact);
        }
        self.wake();
        self.save();
        Ok(id)
    }

    pub fn end_grant(&mut self, id: &str, why: &str, now: u64) -> Result<String> {
        let Some(g) = self.st.grants.iter_mut().find(|g| g.id == id && g.ended == 0) else {
            bail!("no right {id} in force: delegations() lists them");
        };
        g.ended = now;
        g.why = why.into();
        let name = g.name.clone();
        self.save();
        Ok(name)
    }

    fn add_colleague(&mut self, peer: &str) {
        self.st.colleagues.entry(peer.into()).or_default();
    }

    pub fn set_colleagues(&mut self, add: &[String], remove: &[String]) -> Result<()> {
        for p in add {
            if !self.peers.contains_key(p) {
                bail!("{p} is not a bia trusted both ways: web_peer_add first (web_peer_list shows them)");
            }
        }
        for p in add {
            self.add_colleague(p);
        }
        for p in remove {
            self.st.colleagues.remove(p);
        }
        self.wake();
        self.save();
        Ok(())
    }

    pub fn colleague_names(&self) -> Vec<String> {
        self.st.colleagues.keys().filter(|p| self.peers.contains_key(*p)).cloned().collect()
    }

    // ---------------------------------------------------------------- own entries

    /// Whether this bia has a right that covers all of `who` (`all`: everyone outside).
    pub fn i_may(&mut self, all: bool, who: &[(String, Who)], delegate: bool, now: u64) -> Result<Vec<String>> {
        let me = self.my_ca()?;
        let dead = self.dead(now);
        let placed: Vec<Who> = who.iter().map(|(s, w)| self.placed(s, w, now)).collect();
        let ok = |s: &Scope| {
            if all {
                s.all
            } else {
                placed.iter().all(|w| s.permits(w))
            }
        };
        self.chain(&me, &ok, delegate, &dead, now, &mut vec![]).ok_or_else(|| {
            anyhow!(
                "you have no right to {} for {}: only root gives one (delegation_set(to=\"me\", …) with root's message_id). delegations() shows what you have",
                if delegate { "delegate" } else { "set rules" },
                if all { "everyone outside the team".into() } else { who.iter().map(|(_, w)| w.name.clone()).collect::<Vec<_>>().join(", ") }
            )
        })
    }

    /// The same for people named in an entry.
    pub fn i_may_scope(&mut self, about: &Scope, now: u64) -> Result<()> {
        let w = Who { name: about.say(), ids: about.ids.clone(), ..Default::default() };
        self.i_may(false, &[(String::new(), w)], false, now).map(|_| ())
    }

    pub fn issue(&mut self, kind: &str, mut body: Body, my_name: &str, now: u64) -> Result<String> {
        body.salt = bia_pki::signin::nonce();
        let text = serde_json::to_string(&body)?;
        if text.len() > MAX_BODY {
            bail!("too long");
        }
        let (ca, pem) = {
            let m = self.me()?;
            (m.ca.clone(), m.pem.clone())
        };
        if self.st.forks.contains_key(&ca) {
            bail!("colleagues hold another version of your own log (a copy of this bia signed too, or an old backup came back). Tell root: a new delegation_set(to=\"me\", …) from root settles it");
        }
        let log = self.logs.entry(ca.clone()).or_insert_with(|| Log {
            issuer: ca.clone(),
            ca: pem,
            ..Default::default()
        });
        log.name = clean_name(my_name);
        let (n, prev) = log.head();
        let mut rec = Rec {
            n: n + 1,
            prev,
            at: now,
            kind: kind.into(),
            body: bia_pki::hex_sha256(text.as_bytes()),
            sig: String::new(),
            text: Some(text),
            via: String::new(),
            got: now,
            parsed: None,
        };
        rec.sig = self.me()?.pki.sign_text(&message(&ca, &rec))?;
        rec.read();
        self.append(&ca, rec)?;
        self.wake();
        self.save();
        Ok(format!("you#{}", n + 1))
    }

    /// Rules in force that are about these very people (or, for everyone, the general ones):
    /// what a new rule for them must take a stand on.
    pub fn standing(&self, all: bool, who: &[(String, Who)], now: u64) -> Vec<Bound> {
        let mut out: Vec<Bound> = if all {
            self.bound_all(now)
        } else {
            let dead = self.dead(now);
            who.iter().flat_map(|(_, w)| self.bound_one(w, &dead, now)).filter(|b| !b.all).collect()
        };
        let mut seen = BTreeSet::new();
        out.retain(|b| signed_id(&b.short) && seen.insert(b.short.clone()));
        out
    }

    /// Of these own entries, those that a rule with this scope replaces only in part.
    pub fn in_part(&self, me: &str, ns: &[u64], scope: &Scope) -> Vec<String> {
        let Some(log) = self.logs.get(me) else { return vec![] };
        log.recs
            .iter()
            .filter(|r| ns.contains(&r.n) && r.parsed.as_ref().is_some_and(|b| !scope.holds_all_of(&b.scope)))
            .map(|r| short(me, r.n))
            .collect()
    }

    /// `Sam#3` → the entry.
    pub fn find(&self, id: &str) -> Result<Ref> {
        if id.starts_with(SHORT) {
            return self
                .logs
                .iter()
                .flat_map(|(i, l)| l.recs.iter().map(move |r| (i, r.n)))
                .find(|(i, n)| short(i, *n) == id)
                .map(|(i, n)| Ref { issuer: i.clone(), n })
                .ok_or_else(|| anyhow!("no signed entry {id} here"));
        }
        let (name, n) = id
            .rsplit_once('#')
            .and_then(|(a, b)| b.parse::<u64>().ok().map(|n| (a, n)))
            .ok_or_else(|| anyhow!("{id} is not the id of a signed entry (like s-3fa9c1)"))?;
        self.logs
            .keys()
            .find(|i| self.label(i) == name && self.logs[*i].recs.iter().any(|r| r.n == n))
            .map(|i| Ref { issuer: i.clone(), n })
            .ok_or_else(|| anyhow!("no signed entry {id} here: delegations() lists them"))
    }

    pub fn short_of(&self, id: &str) -> String {
        self.find(id).map(|r| short(&r.issuer, r.n)).unwrap_or_else(|_| id.into())
    }

    /// Entries this bia may end: its own, and those of whoever its right went on to.
    pub fn may_end(&mut self, refs: &[Ref], now: u64) -> Result<()> {
        let me = self.my_ca()?;
        let dead = self.dead(now);
        let below = self.below(&me, &dead, now);
        for r in refs {
            if r.issuer != me && !below.contains(&r.issuer) {
                bail!(
                    "{} is not yours to end, nor from someone you delegated to: whoever set it, those above them, or root end it (tell root, or colleague_ask, when it seems wrong)",
                    short(&r.issuer, r.n)
                );
            }
        }
        Ok(())
    }

    pub fn end_here(&mut self, refs: Vec<Ref>, pauses: &[String], now: u64) {
        self.st.ended.extend(refs);
        for p in self.st.pauses.iter_mut().filter(|p| pauses.contains(&p.id)) {
            p.ended = now;
        }
        self.save();
    }

    // ---------------------------------------------------------------- exchange

    fn heads(&self) -> Heads {
        self.logs.iter().map(|(i, l)| (i.clone(), l.head())).filter(|(_, h)| h.0 > 0).collect()
    }

    /// Something new here: everyone hears of it at the next tick.
    fn wake(&mut self) {
        for c in self.st.colleagues.values_mut() {
            c.asked = 0;
            c.tries = 0;
        }
    }

    fn sync_frame(&self, ask: bool) -> Value {
        json!({"op": "sync", "heads": self.heads(), "ask": ask, "all": true})
    }

    /// Entries of one log for a colleague, without the texts that are not for them.
    fn log_frame(&self, peer: &str, issuer: &str, from: u64) -> Option<Value> {
        let log = self.logs.get(issuer)?;
        let ca = self.peers.get(peer)?;
        let mut size = 0;
        let mut recs = vec![];
        let mut more = false;
        for r in log.recs.iter().filter(|r| r.n >= from) {
            let mut r = r.clone();
            if r.parsed.as_ref().is_some_and(|b| !b.only.is_empty() && !b.only.contains(ca) && issuer != ca) {
                r.text = None;
            }
            r.via.clear();
            r.got = 0;
            size += 400 + r.text.as_ref().map_or(0, |t| t.len());
            if size > FRAME_BYTES && !recs.is_empty() {
                more = true;
                break;
            }
            recs.push(r);
        }
        (!recs.is_empty()).then(|| {
            json!({"op": "log", "issuer": issuer, "name": log.name, "ca": log.ca, "from": from, "entries": recs, "more": more})
        })
    }

    /// What the other lacks of ours, and what we lack of theirs.
    fn compare(&self, peer: &str, theirs: &Heads, all: bool) -> Vec<(String, Value)> {
        let mut out = vec![];
        for (issuer, (n, hash)) in &self.heads() {
            let (tn, th) = match theirs.get(issuer) {
                Some(h) => h.clone(),
                None if all => (0, String::new()),
                None => continue,
            };
            if tn < *n {
                out.extend(self.log_frame(peer, issuer, tn + 1));
            } else if tn > *n {
                out.push(json!({"op": "want", "issuer": issuer, "from": n + 1}));
            } else if th != *hash {
                out.push(json!({"op": "want", "issuer": issuer, "from": 1}));
            }
        }
        for issuer in theirs.keys().filter(|i| !self.logs.contains_key(*i)) {
            out.push(json!({"op": "want", "issuer": issuer, "from": 1}));
        }
        out.into_iter().map(|v| (peer.to_string(), v)).collect()
    }

    /// A frame another bia's program sent.
    pub fn on_frame(&mut self, peer: &str, v: &Value, now: u64) -> Todo {
        let mut t = Todo::default();
        if !self.peers.contains_key(peer) {
            return t;
        }
        let colleague = self.is_colleague(peer);
        match v["op"].as_str().unwrap_or("") {
            "sync" => {
                if !colleague {
                    return t;
                }
                let heads: Heads = serde_json::from_value(v["heads"].clone()).unwrap_or_default();
                let all = v["all"] == true;
                let c = self.st.colleagues.get_mut(peer).expect("checked");
                if all {
                    c.heads = heads.clone();
                } else {
                    c.heads.extend(heads.clone());
                }
                c.heard = now;
                c.tries = 0;
                self.save();
                t.send = self.compare(peer, &heads, all);
                if v["ask"] == true {
                    t.send.push((peer.into(), self.sync_frame(false)));
                }
            }
            "want" => {
                if colleague {
                    let from = v["from"].as_u64().unwrap_or(1).max(1);
                    t.send.extend(
                        self.log_frame(peer, v["issuer"].as_str().unwrap_or(""), from)
                            .map(|f| (peer.to_string(), f)),
                    );
                }
            }
            "log" => t.add(self.take_log(peer, colleague, v, now)),
            "ask" if colleague => t.add(self.asked(peer, v, now)),
            "answer" if colleague => {
                let id = v["id"].as_str().unwrap_or("").to_string();
                if let Some(c) = self
                    .st
                    .checks
                    .iter_mut()
                    .find(|c| c.id == id && c.from.is_empty() && c.closed == 0 && c.to.iter().any(|p| p == peer))
                {
                    let mut a: Answer = serde_json::from_value(v["answer"].clone()).unwrap_or_default();
                    a.view = view(&a.view).unwrap_or("unknown").into();
                    a.why = quote(&a.why, 600);
                    a.heard_from = a.heard_from.iter().take(5).map(|s| quote(s, 60)).collect();
                    a.at = now;
                    // the first answer stands: nobody changes it after hearing the others
                    c.answers.entry(peer.into()).or_insert(a);
                }
                self.save();
                t.add(self.settle(now));
            }
            "outcome" if colleague => {
                let id = v["id"].as_str().unwrap_or("").to_string();
                if let Some(c) = self.st.checks.iter_mut().find(|c| c.id == id && c.from == peer && c.closed == 0) {
                    c.closed = now;
                    let c = c.clone();
                    let text = quote(v["text"].as_str().unwrap_or(""), 900);
                    let mut next = String::new();
                    if v["pause"] == true {
                        self.pause(&c, &text, now);
                        next = format!(" {}", self.who_ends(&c, now));
                    }
                    t.tell.push(format!("[colleague check {id}] It is closed, about {}: {text}{next} There is nothing left to answer.", c.about.say()));
                } else if v["pause"] == true && !self.st.checks.iter().any(|c| c.id == id) {
                    if let Some(mut c) = Self::check_of(peer, v, now) {
                        c.closed = now;
                        let text = quote(v["text"].as_str().unwrap_or(""), 900);
                        self.pause(&c, &text, now);
                        t.tell.push(format!(
                            "[colleague check {}] For your information: other colleagues were asked about {}, and that check is closed. There is nothing to answer. Outcome: {text} {}\nWhat they were asked: “{}”",
                            c.id,
                            c.about.say(),
                            self.who_ends(&c, now),
                            c.question
                        ));
                        self.st.checks.push(c);
                    }
                }
                self.save();
            }
            _ => {}
        }
        t
    }

    fn take_log(&mut self, peer: &str, colleague: bool, v: &Value, now: u64) -> Todo {
        let mut t = Todo::default();
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        let (issuer, name, ca) = (s("issuer"), clean_name(&s("name")), s("ca"));
        // from a stranger only a log somebody here has a right for
        let dead = self.dead(now);
        if !colleague && self.chain(&issuer, &|_| true, false, &dead, now, &mut vec![]).is_none() {
            return t;
        }
        let entries: Vec<Rec> = serde_json::from_value(v["entries"].clone()).unwrap_or_default();
        let whole = v["from"].as_u64() == Some(1);
        if !self.logs.contains_key(&issuer) {
            let first = entries.first();
            let ok = self.logs.len() < MAX_LOGS
                && issuer.len() == 64
                && issuer.chars().all(|c| c.is_ascii_hexdigit())
                && first.is_some_and(|r| {
                    r.n == 1 && bia_pki::signin::verify_text(&ca, &issuer, &message(&issuer, r), &r.sig).is_ok()
                });
            if !ok {
                t.note.push(format!("a rule log from {peer} was refused: its signature or its start is wrong"));
                return t;
            }
            self.logs.insert(issuer.clone(), Log { issuer: issuer.clone(), name: name.clone(), ca: ca.clone(), recs: vec![] });
        }
        let ca = self.logs[&issuer].ca.clone();
        let mine = self.me().is_ok_and(|m| m.ca == issuer);
        let (mut added, mut want) = (0, None);
        for mut r in entries {
            let (head, hash) = self.logs[&issuer].head();
            if r.text.as_ref().is_some_and(|x| x.len() > MAX_BODY || bia_pki::hex_sha256(x.as_bytes()) != r.body) {
                t.note.push(format!("entry {} of {name} from {peer} was refused: its text is not what was signed", r.n));
                break;
            }
            let signed = || bia_pki::signin::verify_text(&ca, &issuer, &message(&issuer, &r), &r.sig).is_ok();
            if r.n <= head {
                let l = self.logs.get_mut(&issuer).expect("known");
                let Some(old) = l.recs.iter_mut().find(|o| o.n == r.n) else { continue };
                if old.hash(&issuer) == r.hash(&issuer) {
                    if old.text.is_none() && r.text.is_some() {
                        old.text = r.text.take();
                        old.read();
                        added += 1;
                    }
                    continue;
                }
                if !signed() {
                    t.note.push(format!("entry {} of {name} from {peer} was refused: bad signature", r.n));
                    break;
                }
                let known = self.st.forks.get(&issuer).copied().unwrap_or(u64::MAX);
                if r.n < known {
                    self.st.forks.insert(issuer.clone(), r.n);
                    let who = if mine { "you".to_string() } else { name.clone() };
                    t.tell.push(format!("[rules] two different versions of entry {} signed by {who} exist ({peer} has another one than this bia). Nothing {who} signed from that entry on counts here until root settles it. Tell root: it may be an old backup that came back, or a copy of that bia's keys.", r.n));
                }
                break;
            }
            if r.n > head + 1 {
                want = Some(head + 1);
                break;
            }
            if r.prev != hash {
                // it follows another version of what is here: compare from the start
                want = (!whole).then_some(1);
                break;
            }
            if !signed() {
                t.note.push(format!("entry {} of {name} from {peer} was refused: bad signature", r.n));
                break;
            }
            if self.logs[&issuer].recs.len() >= MAX_ENTRIES {
                t.note.push(format!("the rule log of {name} is full"));
                break;
            }
            r.via = peer.into();
            r.got = now;
            r.read();
            let l = self.logs.get_mut(&issuer).expect("known");
            if !mine {
                l.name = name.clone();
            }
            l.recs.push(r);
            added += 1;
        }
        if added > 0 {
            if let Err(e) = self.write_log(&issuer) {
                t.note.push(format!("the rule log of {name} was not saved: {e:#}"));
            }
            t.note.push(format!("{added} signed entries of {name}, via {peer}"));
            // others may lack it
            self.wake();
        }
        if want.is_none() && v["more"] == true && added > 0 {
            want = Some(self.logs[&issuer].head().0 + 1);
        }
        if let Some(n) = want {
            t.send.push((peer.into(), json!({"op": "want", "issuer": issuer, "from": n})));
        } else {
            // the receipt: to whoever brought it and, when known, to who signed it
            let mut heads = Heads::new();
            heads.insert(issuer.clone(), self.logs[&issuer].head());
            let f = json!({"op": "sync", "heads": heads, "ask": false, "all": false});
            t.send.push((peer.into(), f.clone()));
            if let Some((p, _)) = self.peers.iter().find(|(p, ca)| **ca == issuer && *p != peer) {
                if added > 0 {
                    t.send.push((p.clone(), f));
                }
            }
        }
        self.save();
        t
    }

    /// Now and then: tell colleagues what is new until they confirm it, once a day in any
    /// case (a withdrawal must not wait for the next talk), and close checks that ran out.
    pub fn tick(&mut self, now: u64) -> Todo {
        let mut t = self.settle(now);
        let late = self.remind(now);
        let mine = self.heads();
        let mut changed = !late.is_empty();
        t.tell.extend(late);
        for (peer, c) in self.st.colleagues.iter_mut().filter(|(p, _)| self.peers.contains_key(*p)) {
            let behind = mine.iter().any(|(i, h)| c.heads.get(i) != Some(h));
            let wait = if behind { (60u64 << c.tries.min(9)).min(6 * 3600) } else { DAY };
            if c.asked != 0 && now < c.asked + wait {
                continue;
            }
            c.asked = now;
            c.tries += 1;
            changed = true;
            t.send.push((peer.clone(), Value::Null));
        }
        for (_, v) in t.send.iter_mut().filter(|(_, v)| v.is_null()) {
            *v = json!({"op": "sync", "heads": mine, "ask": true, "all": true});
        }
        if changed {
            self.save();
        }
        t
    }

    // ---------------------------------------------------------------- colleague checks

    #[allow(clippy::too_many_arguments)]
    pub fn ask(
        &mut self,
        about: Scope,
        question: &str,
        to: Vec<String>,
        minutes: u64,
        own: Option<Answer>,
        now: u64,
    ) -> Result<(String, Todo)> {
        let known = self.colleague_names();
        let to = if to.is_empty() { known.clone() } else { to };
        if to.is_empty() {
            bail!("you have no colleagues to ask: root names them (colleagues(add=[…], message_id))");
        }
        if let Some(p) = to.iter().find(|p| !known.contains(p)) {
            bail!("{p} is not one of your colleagues ({})", known.join(", "));
        }
        if question.trim().is_empty() {
            bail!("question is required: what happened, and what you doubt");
        }
        if self.st.checks.iter().any(|c| c.from.is_empty() && c.closed == 0 && c.about.ids.iter().any(|i| about.ids.contains(i))) {
            bail!("a check about them is already open: its outcome comes as system|colleagues");
        }
        let id = format!("c{}", &bia_pki::hex_sha256(bia_pki::signin::nonce().as_bytes())[..8]);
        let until = now + minutes.clamp(1, CHECK_MAX_MIN) * 60;
        let mut answers = BTreeMap::new();
        if let Some(a) = own {
            answers.insert("you".to_string(), a);
        }
        let question = quote(question, 1500);
        let mut t = Todo::default();
        for p in &to {
            t.send.push((p.clone(), json!({"op": "ask", "id": id, "about": about, "question": question, "until": until})));
        }
        self.st.checks.push(Check { id: id.clone(), about, question, to, until, answers, ..Default::default() });
        let n = self.st.checks.len();
        if n > 200 {
            self.st.checks.drain(..n - 200);
        }
        self.save();
        Ok((id, t))
    }

    /// A check as a colleague tells it, made safe to show.
    fn check_of(peer: &str, v: &Value, now: u64) -> Option<Check> {
        let id: String = v["id"].as_str().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).take(16).collect();
        let mut about: Scope = serde_json::from_value(v["about"].clone()).unwrap_or_default();
        about.all = false;
        about.names = about.names.iter().take(5).map(|n| quote(n, 80)).collect();
        about.ids.truncate(50);
        (!id.is_empty() && !about.ids.is_empty()).then(|| Check {
            id,
            from: peer.into(),
            about,
            question: quote(v["question"].as_str().unwrap_or(""), 1500),
            until: v["until"].as_u64().unwrap_or(now).min(now + CHECK_MAX_MIN * 60),
            ..Default::default()
        })
    }

    fn asked(&mut self, peer: &str, v: &Value, now: u64) -> Todo {
        let mut t = Todo::default();
        let Some(c) = Self::check_of(peer, v, now).filter(|c| !self.st.checks.iter().any(|x| x.id == c.id)) else {
            return t;
        };
        let (id, about, until, question) = (&c.id, &c.about, c.until, &c.question);
        t.tell.push(format!(
            "[colleague check {id}] A colleague asks about {}: {question}\nLook at what you know yourself: your chats with them, their profile, your notes. Then colleague_answer(id=\"{id}\", view=pause|fine|unknown, basis=own|named|none, why=<what you saw, when>, heard_from=[whoever told you, if you did not see it yourself]) before {}. Only knowledge counts: that you find no record is unknown, not a doubt, unless they say it was you. A rule in force is a decision, not a claim to check. Answer alone, without talking about it with other colleagues first. Until the outcome do nothing irreversible for them, and do not tell them about the check.",
            about.say(),
            crate::clock::rfc3339_unix(until)
        ));
        self.st.checks.push(c);
        self.save();
        t
    }

    pub fn answer(&mut self, id: &str, a: Answer, now: u64) -> Result<Todo> {
        let Some(c) = self.st.checks.iter_mut().find(|c| c.id == id && !c.from.is_empty()) else {
            bail!("no colleague check {id} waits for your answer");
        };
        if c.closed != 0 || now > c.until {
            bail!("check {id} is closed and its outcome stands: nothing more to answer. If you know what settles it, tell whoever sets their rules");
        }
        if c.answers.contains_key("you") {
            bail!("you answered {id} already: the first answer stands");
        }
        c.answers.insert("you".into(), a.clone());
        let to = c.from.clone();
        self.save();
        Ok(Todo { send: vec![(to, json!({"op": "answer", "id": id, "answer": a}))], ..Default::default() })
    }

    fn pause(&mut self, c: &Check, text: &str, now: u64) {
        self.st.pauses.retain(|p| p.ended == 0 && p.until > now);
        self.st.pauses.push(Pause {
            id: c.id.clone(),
            from: c.from.clone(),
            about: c.about.clone(),
            text: text.into(),
            since: now,
            until: now + PAUSE_DAYS * DAY,
            ended: 0,
            reminded: false,
        });
    }

    /// For the notice of a pause: whoever may set rules for them hears that they can end it, and when.
    fn who_ends(&mut self, c: &Check, now: u64) -> String {
        let until = crate::clock::rfc3339_unix(now + PAUSE_DAYS * DAY);
        if self.i_may_scope(&c.about, now).is_err() {
            return format!("Only whoever sets their rules, or root, can end it before {until}.");
        }
        let ask = if c.from.is_empty() { String::new() } else { format!(" {} asked and has the answers.", c.from) };
        format!(
            "You may set their rules, so you decide when it ends: as soon as the doubt is settled. A claim that whoever was named says is false is settled too.{ask} Then rule_end(ids=[\"{}\"], why=<what settled it>). That permits nothing, their rules hold as before. Left alone it ends {until}.",
            c.id
        )
    }

    /// A day into a pause: once more to whoever may end it.
    fn remind(&mut self, now: u64) -> Vec<String> {
        let dead = self.dead(now);
        let due: Vec<Pause> = self
            .st
            .pauses
            .iter()
            .filter(|p| !p.reminded && now >= p.since + DAY)
            .filter(|p| self.paused(p, &Who { ids: p.about.ids.clone(), ..Default::default() }, &dead, now))
            .cloned()
            .collect();
        let mut out = vec![];
        for p in due {
            if self.i_may_scope(&p.about, now).is_err() {
                continue;
            }
            if let Some(x) = self.st.pauses.iter_mut().find(|x| x.id == p.id) {
                x.reminded = true;
            }
            out.push(format!(
                "[colleague check {}] {} are still on hold, and you may set their rules. Is the doubt settled? Then rule_end(ids=[\"{}\"], why=<what settled it>). If not, leave it: it ends {}. This is the only reminder.",
                p.id,
                p.about.say(),
                p.id,
                crate::clock::rfc3339_unix(p.until)
            ));
        }
        out
    }

    /// The people an open pause is about.
    pub fn pause_about(&self, id: &str, now: u64) -> Option<Scope> {
        self.st.pauses.iter().find(|p| p.id == id && p.ended == 0 && p.until > now).map(|p| p.about.clone())
    }

    /// Pauses still in force for anyone these entries are about.
    pub fn pauses_beside(&self, refs: &[Ref], now: u64) -> Vec<String> {
        let about: Vec<&Scope> = refs
            .iter()
            .filter_map(|r| self.logs.get(&r.issuer)?.recs.iter().find(|x| x.n == r.n)?.parsed.as_ref())
            .map(|b| &b.scope)
            .collect();
        self.st
            .pauses
            .iter()
            .filter(|p| p.ended == 0 && p.until > now && about.iter().any(|s| p.about.within(s)))
            .map(|p| p.id.clone())
            .collect()
    }

    /// Checks this bia asked that everyone answered, or whose time is up.
    fn settle(&mut self, now: u64) -> Todo {
        let mut t = Todo::default();
        let mut done = vec![];
        for c in self.st.checks.iter_mut().filter(|c| c.closed == 0) {
            if !c.from.is_empty() {
                // the asker's outcome never came
                if now > c.until + DAY {
                    c.closed = now;
                }
                continue;
            }
            if c.to.iter().all(|p| c.answers.contains_key(p)) || now >= c.until {
                c.closed = now;
                done.push(c.clone());
            }
        }
        if done.is_empty() {
            return t;
        }
        for c in done {
            let (pause, text) = outcome(&c);
            let shown: Vec<String> = c
                .answers
                .iter()
                .map(|(p, a)| {
                    format!(
                        "- {p}: {}{}{}",
                        a.view,
                        if a.why.is_empty() { String::new() } else { format!(", “{}”", a.why) },
                        if a.heard_from.is_empty() { String::new() } else { format!(" (heard from {})", a.heard_from.join(", ")) }
                    )
                })
                .chain(c.to.iter().filter(|p| !c.answers.contains_key(*p)).map(|p| format!("- {p}: no answer")))
                .collect();
            // a pause also to those who were not asked: whoever sets the rules must know of it
            // to end it
            let all: Vec<String> = self.st.colleagues.keys().filter(|p| self.peers.contains_key(*p)).cloned().collect();
            for p in all.iter().filter(|p| pause || c.to.contains(p)) {
                t.send.push((p.clone(), json!({"op": "outcome", "id": c.id, "pause": pause, "text": text, "about": c.about, "question": c.question})));
            }
            let heard: Vec<String> = c
                .answers
                .values()
                .map(|a| {
                    let why = if a.why.is_empty() { String::new() } else { format!(", “{}”", a.why) };
                    format!("- {}{why}{}", a.view, if a.heard_from.is_empty() { "" } else { " (second hand)" })
                })
                .chain(c.to.iter().filter(|p| !c.answers.contains_key(*p)).map(|_| "- no answer".to_string()))
                .collect();
            let mut next = String::new();
            if pause {
                self.pause(&c, &text, now);
                next = format!("\n{}", self.who_ends(&c, now));
            }
            t.tell.push(format!("[colleague check {}] about {}: {text}\n{}{next}", c.id, c.about.say(), heard.join("\n")));
            // the record: only those who took part get its text
            let only: Vec<String> = c.to.iter().filter_map(|p| self.peers.get(p).cloned()).collect();
            let name = self
                .me()
                .ok()
                .map(|m| m.pki.agent_name())
                .unwrap_or_default();
            let body = Body {
                scope: c.about.clone(),
                text: format!("{} → {text} {}", c.question, shown.join("; ")),
                why: c.id.clone(),
                only,
                ..Default::default()
            };
            if let Err(e) = self.issue("check", body, &name, now) {
                t.note.push(format!("the outcome of {} is not in the log: {e:#}", c.id));
            }
        }
        self.save();
        t
    }

    // ---------------------------------------------------------------- for people

    /// Who may set rules for whom here, the signed logs, and how far each colleague has them.
    /// `asker` is whose question it answers, worked out by the program: root sees all of it,
    /// someone else what they set and what stands below it, nobody (bia for its own work) what
    /// is its own.
    pub fn describe(&mut self, now: u64, asker: Asker) -> String {
        let _ = self.me();
        let root = asker == Asker::Root;
        let me = self.me.as_ref().map(|m| m.ca.clone()).unwrap_or_default();
        let dead = self.dead(now);
        // by CA key or contact entry, never by a name: anyone can call themselves Ines
        let (ca, contact) = match &asker {
            Asker::Root => (String::new(), String::new()),
            Asker::Me => (me, String::new()),
            Asker::Other { ca, contact } => (ca.clone(), contact.clone()),
        };
        let mine: BTreeSet<String> = if ca.is_empty() {
            Default::default()
        } else {
            self.below(&ca, &dead, now).into_iter().chain([ca.clone()]).collect()
        };
        let sees = |issuer: &str| root || mine.contains(issuer);
        let own = |g: &Grant| root || (!ca.is_empty() && g.ca == ca) || (!contact.is_empty() && g.ca.is_empty() && g.contact == contact);
        let any = self.st.grants.iter().any(own) || self.logs.keys().any(|i| sees(i));
        if matches!(asker, Asker::Other { .. }) && !any {
            return "Whoever wrote that message set none of the rules here and stands above nobody who did. Tell them what you can or cannot do for them, and that you do not discuss how you work inside; not that there are rules, nor who sets them.".into();
        }
        let until = |u: u64| if u == 0 { "until root ends it".into() } else { format!("until {}", stamp(u)) };
        let mut out = String::from("Rights root gave on this bia:");
        if !self.st.grants.iter().any(|g| g.live(now) && own(g)) {
            out.push_str(if root { "\n(none: only root sets rules about others here)" } else { "\n(none of theirs)" });
        }
        for g in self.st.grants.iter().rev().filter(|g| own(g)).take(50) {
            out.push_str(&format!(
                "\n- {}: {} may set rules for {}{}, {} (root, since {}){}",
                g.id,
                g.name,
                g.scope.say(),
                if g.may_delegate { " and delegate" } else { "" },
                until(g.until),
                stamp(g.since),
                if g.ended != 0 {
                    format!(" — ENDED {} {}", stamp(g.ended), g.why)
                } else if !g.live(now) {
                    " — EXPIRED".into()
                } else {
                    String::new()
                }
            ));
        }
        for (issuer, log) in &self.logs {
            let who = self.label(issuer);
            let right = self.chain(issuer, &|_| true, false, &dead, now, &mut vec![]);
            if !sees(issuer) {
                continue;
            }
            out.push_str(&format!(
                "\n\nSigned by {who} ({} entries; {}{}):",
                log.recs.len(),
                match &right {
                    Some(c) => format!("right: {}", c.join(" → ")),
                    None => "NO RIGHT here: nothing of it binds".into(),
                },
                match self.st.forks.get(issuer) {
                    Some(n) => format!("; TWO VERSIONS from #{n} on: those do not count"),
                    None => String::new(),
                }
            ));
            for r in log.recs.iter().rev().take(40) {
                let gone = dead.contains(&Ref { issuer: issuer.clone(), n: r.n });
                let what = match (&r.parsed, r.kind.as_str()) {
                    (None, k) => format!("{k}: its text is not for this bia, or was erased"),
                    (Some(b), "rule") => format!("rule for {}: {}{}", b.scope.say(), b.text, if b.until == 0 { String::new() } else { format!(" ({})", until(b.until)) }),
                    (Some(b), "delegate") => format!(
                        "{} may set rules for {}{}, {}",
                        b.to_name,
                        b.scope.say(),
                        if b.may_delegate { " and delegate" } else { "" },
                        until(b.until)
                    ),
                    (Some(b), "end") => format!(
                        "ended {}: {}",
                        b.ends.iter().map(|e| format!("{}#{}", self.label(&e.issuer), e.n)).chain(b.lifts.iter().map(|p| format!("the pause of {p}"))).collect::<Vec<_>>().join(", "),
                        b.why
                    ),
                    (Some(b), _) => format!("check about {}: {}", b.scope.say(), quote(&b.text, 300)),
                };
                let over = r.parsed.as_ref().is_some_and(|b| b.until != 0 && b.until <= now);
                out.push_str(&format!(
                    "\n- {who}#{} {} {what}{}{}{}",
                    r.n,
                    stamp(r.at),
                    match &r.parsed {
                        Some(b) if !b.why.is_empty() && r.kind != "end" => format!(" [why: {}]", quote(&b.why, 200)),
                        _ => String::new(),
                    },
                    if r.via.is_empty() { String::new() } else { format!(" (via {} {})", r.via, stamp(r.got)) },
                    if gone {
                        " — OVER".to_string()
                    } else if over {
                        " — EXPIRED".into()
                    } else {
                        let fork = self.st.forks.get(issuer).copied().unwrap_or(u64::MAX);
                        let of: Vec<String> = log.replaced(r.n, fork).map(Scope::say).collect();
                        if of.is_empty() { String::new() } else { format!(" — OVER for {}", of.join(", ")) }
                    }
                ));
            }
        }
        if !root {
            out.push_str("\n\nRules and rights of others are not listed: they are told only to root, to whoever set them and to those above them. When one of these asks who set what, pass message_id, the id of the message in which they ask.");
            if asker != Asker::Me {
                return out;
            }
        }
        out.push_str("\n\nColleagues and what they confirmed:");
        if self.st.colleagues.is_empty() {
            out.push_str(" (none named)");
        }
        for (p, c) in &self.st.colleagues {
            if !self.peers.contains_key(p) {
                out.push_str(&format!("\n- {p}: no longer trusted on web, gets nothing"));
                continue;
            }
            let has: Vec<String> = self
                .heads()
                .iter()
                .filter(|(i, _)| sees(i))
                .map(|(i, h)| {
                    let l = self.label(i);
                    match c.heads.get(i) {
                        Some(x) if x == h => format!("{l} up to #{} (all)", h.0),
                        Some(x) => format!("{l} up to #{} of {}", x.0, h.0),
                        None => format!("{l} nothing yet"),
                    }
                })
                .collect();
            out.push_str(&format!(
                "\n- {p}: {}{}",
                if has.is_empty() { "nothing to confirm".into() } else { has.join(", ") },
                if c.heard == 0 { "; not heard yet".into() } else { format!("; heard {}", crate::clock::rfc3339_unix(c.heard)) }
            ));
        }
        let open: Vec<String> = self
            .st
            .checks
            .iter()
            .filter(|c| c.closed == 0)
            .map(|c| {
                format!(
                    "{} {} about {}, until {}",
                    c.id,
                    if c.from.is_empty() { "asked by you".into() } else { format!("asked by {}", c.from) },
                    c.about.say(),
                    crate::clock::rfc3339_unix(c.until)
                )
            })
            .collect();
        if !open.is_empty() {
            out.push_str(&format!("\n\nOpen colleague checks: {}", open.join("; ")));
        }
        out
    }
}

/// Whose question `describe` answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Asker {
    Root,
    /// bia itself, for its own work
    Me,
    /// a bia by its CA key ("" = none), a person by their contact entry
    Other { ca: String, contact: String },
}

pub const SHORT: &str = "s-";

/// An entry's id without its issuer's name.
fn short(issuer: &str, n: u64) -> String {
    format!("{SHORT}{}", &bia_pki::hex_sha256(format!("{issuer}#{n}").as_bytes())[..6])
}

/// The id of a signed entry, in either form.
pub fn signed_id(id: &str) -> bool {
    id.contains('#') || id.starts_with(SHORT)
}

/// Run by the agent loop, which knows who wrote which message (Repl::authority_call).
pub const FUNCTIONS: &[&str] = &[
    "delegations",
    "delegation_set",
    "delegation_end",
    "rule_set",
    "rule_end",
    "colleagues_set",
    "colleague_ask",
    "colleague_answer",
];

pub fn is_function(name: &str) -> bool {
    FUNCTIONS.contains(&name)
}

pub fn view(s: &str) -> Option<&'static str> {
    Some(match s.trim().to_ascii_lowercase().as_str() {
        "pause" => "pause",
        "fine" => "fine",
        "unknown" | "" => "unknown",
        _ => return None,
    })
}

/// Count a check. Those who only heard it from one source are one voice. The answer is a
/// pause or nothing: agreement never permits.
fn outcome(c: &Check) -> (bool, String) {
    let voices = |v: &str| -> BTreeSet<String> {
        c.answers
            .iter()
            .filter(|(_, a)| a.view == v)
            .map(|(p, a)| {
                a.heard_from
                    .first()
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| p.to_lowercase())
            })
            .collect()
    };
    let (against, fine) = (voices("pause").len(), voices("fine").len());
    if against >= 2 || against > fine {
        (
            true,
            format!("Paused by a colleague check: {against} independent reason(s) for doubt, {fine} against. Do nothing irreversible and grant nothing new until whoever sets their rules, or root, decides."),
        )
    } else if against + fine == 0 {
        (
            false,
            "Nobody could tell: no pause. Their rules hold as before; what no rule covers, only whoever sets their rules, or root, can allow.".into(),
        )
    } else {
        (
            false,
            format!("No pause: {fine} saw nothing wrong, {against} doubted. This permits nothing: the rules hold as before."),
        )
    }
}

/// The view an answer counts with. Doubt or agreement needs knowledge: something of one's own,
/// being the one they name, or somebody who told it. Having no record is neither.
pub fn counted(view: &'static str, basis: &str, heard: bool) -> Result<&'static str> {
    Ok(match basis.trim().to_ascii_lowercase().as_str() {
        "own" | "named" => view,
        _ if heard || view == "unknown" => view,
        "none" => "unknown",
        _ => bail!("basis is required: own (something you saw, did or wrote yourself shows it), named (they say it was you, and you know whether it was), or none (you only find no record)"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_800_000_000;

    struct Net {
        of: BTreeMap<String, Authority>,
        ca: BTreeMap<String, String>,
        down: BTreeSet<String>,
        told: Vec<(String, String)>,
    }

    #[test]
    fn who_set_a_rule_is_shown_to_root_the_setter_and_those_above() {
        let mut n = Net::new("asker", &["ines", "omar", "sam"]);
        for at in ["ines", "omar", "sam"] {
            n.grant(at, "ines", Scope { all: true, ..Default::default() }, true, 0);
        }
        n.a("ines").set_colleagues(&["omar".into(), "sam".into()], &[]).unwrap();
        n.a("sam").set_colleagues(&["omar".into()], &[]).unwrap();
        n.a("omar").set_colleagues(&["sam".into()], &[]).unwrap();
        n.delegate("ines", "sam", Scope::of(&[&cust(1).1]), false, 0, T);
        n.rule("ines", &cust(1), "HERS", T).unwrap();
        n.settle(T);
        n.rule("sam", &cust(1), "HIS", T + 1).unwrap();
        n.settle(T + 1);
        let (ines, sam) = (n.ca["ines"].clone(), n.ca["sam"].clone());
        let o = n.a("omar");
        let by = |ca: &str, contact: &str| Asker::Other { ca: ca.into(), contact: contact.into() };
        let all = o.describe(T + 2, Asker::Root);
        assert!(all.contains("HERS") && all.contains("HIS") && all.contains("root → ines → sam"), "{all}");
        let above = o.describe(T + 2, by(&ines, ""));
        assert!(above.contains("HERS") && above.contains("HIS"), "{above}");
        let below = o.describe(T + 2, by(&sam, ""));
        assert!(below.contains("HIS") && !below.contains("HERS"), "{below}");
        // bia itself, a customer, and a stranger whose contact entry is called ines
        assert!(!o.describe(T + 2, Asker::Me).contains("HERS"));
        for c in ["", "bright", "ines", "sam"] {
            let s = o.describe(T + 2, by("", c));
            assert!(s.contains("set none of the rules here") && !s.contains("HERS"), "{c}: {s}");
        }
        // the id in a profile names nobody, is the same at every bia, and works in place of the other
        let short = o.bound(&[cust(1)], T + 2)["contact:cust1"].iter().find(|b| b.text == "HERS").unwrap().short.clone();
        assert_eq!(o.find(&short).unwrap().issuer, ines);
        assert!(short.starts_with(SHORT) && n.a("sam").find(&short).is_ok());
    }

    fn cust(n: u32) -> (String, Who) {
        (
            format!("contact:cust{n}"),
            Who { name: format!("Customer {n}"), ids: vec![format!("telegram:{n}")], ..Default::default() },
        )
    }

    impl Net {
        fn new(test: &str, names: &[&str]) -> Net {
            let mut of = BTreeMap::new();
            let mut ca = BTreeMap::new();
            for n in names {
                let d = std::env::temp_dir().join(format!("bia-auth-{test}-{n}-{}", std::process::id()));
                let _ = std::fs::remove_dir_all(&d);
                std::fs::create_dir_all(d.join("state")).unwrap();
                let mut a = Authority::open(&d);
                ca.insert(n.to_string(), a.my_ca().unwrap());
                of.insert(n.to_string(), a);
            }
            for (n, a) in of.iter_mut() {
                a.set_peers(ca.iter().filter(|(p, _)| *p != n).map(|(p, c)| (p.clone(), c.clone())).collect());
            }
            Net { of, ca, down: BTreeSet::new(), told: vec![] }
        }
        fn a(&mut self, n: &str) -> &mut Authority {
            self.of.get_mut(n).unwrap()
        }
        /// Root of `at` gives `to` the right.
        fn grant(&mut self, at: &str, to: &str, scope: Scope, more: bool, until: u64) -> String {
            let ca = self.ca[to].clone();
            let contact = if at == to { "" } else { to };
            self.a(at).grant(to, &ca, contact, scope, more, until, "m1 on console", T).unwrap()
        }
        fn rule(&mut self, by: &str, w: &(String, Who), text: &str, now: u64) -> Result<String> {
            self.a(by).i_may(false, std::slice::from_ref(w), false, now)?;
            let b = Body { scope: Scope::of(&[&w.1]), text: text.into(), ..Default::default() };
            self.a(by).issue("rule", b, by, now)
        }
        fn delegate(&mut self, by: &str, to: &str, scope: Scope, more: bool, until: u64, now: u64) -> String {
            let b = Body { scope, to: self.ca[to].clone(), to_name: to.into(), may_delegate: more, until, ..Default::default() };
            self.a(by).set_colleagues(&[to.into()], &[]).unwrap();
            self.a(by).issue("delegate", b, by, now).unwrap()
        }
        fn run(&mut self, todo: Vec<(String, Todo)>, now: u64) {
            let mut q: std::collections::VecDeque<(String, String, Value)> = Default::default();
            let take = |from: &str, t: Todo, told: &mut Vec<(String, String)>, q: &mut std::collections::VecDeque<(String, String, Value)>| {
                told.extend(t.tell.into_iter().map(|x| (from.to_string(), x)));
                q.extend(t.send.into_iter().map(|(to, v)| (from.to_string(), to, v)));
            };
            for (n, t) in todo {
                take(&n, t, &mut self.told, &mut q);
            }
            let mut steps = 0;
            while let Some((from, to, v)) = q.pop_front() {
                steps += 1;
                assert!(steps < 5_000, "the exchange never ends");
                if self.down.contains(&to) || self.down.contains(&from) {
                    continue;
                }
                let t = self.a(&to).on_frame(&from, &v, now);
                take(&to, t, &mut self.told, &mut q);
            }
        }
        /// Everyone's tick, until nothing is new.
        fn settle(&mut self, now: u64) {
            for _ in 0..4 {
                let names: Vec<String> = self.of.keys().filter(|n| !self.down.contains(*n)).cloned().collect();
                let t = names.iter().map(|n| (n.clone(), self.a(n).tick(now))).collect();
                self.run(t, now);
            }
        }
        fn sees(&self, at: &str, w: &(String, Who), now: u64) -> Vec<String> {
            self.of[at]
                .bound(std::slice::from_ref(w), now)
                .remove(&w.0)
                .unwrap_or_default()
                .into_iter()
                .map(|b| b.text)
                .collect()
        }
    }

    fn all() -> Scope {
        Scope { all: true, ..Default::default() }
    }

    /// ines may set rules for all customers and passes customer 1 on to sam; omar's and sam's
    /// roots trust ines.
    fn company(test: &str) -> Net {
        let mut n = Net::new(test, &["ines", "omar", "sam", "zed"]);
        for at in ["ines", "omar", "sam"] {
            n.grant(at, "ines", all(), true, 0);
        }
        n.a("ines").set_colleagues(&["omar".into(), "sam".into()], &[]).unwrap();
        n.delegate("ines", "sam", Scope::of(&[&cust(1).1]), false, T + 30 * DAY, T);
        n.settle(T);
        n
    }

    #[test]
    fn a_rule_goes_down_the_chain_and_no_further() {
        let mut n = company("chain");
        n.rule("ines", &cust(2), "On hold: nothing new", T).unwrap();
        n.rule("sam", &cust(1), "Discount up to 10%", T).unwrap();
        assert!(n.rule("sam", &cust(2), "Free work", T).is_err(), "sam has customer 1 only");
        assert!(n.rule("omar", &cust(1), "x", T).is_err());
        n.settle(T + 1);
        // sam's log reaches omar through ines, whom alone he shares with
        assert_eq!(n.sees("omar", &cust(1), T + 2), ["Discount up to 10%"]);
        let b = &n.of["omar"].bound(&[cust(1)], T + 2)["contact:cust1"][0];
        assert_eq!((b.chain.join(" "), b.via.as_str(), b.id.as_str()), ("root ines sam".into(), "ines", "sam#1"));
        for at in ["ines", "sam", "omar"] {
            assert_eq!(n.sees(at, &cust(2), T + 2), ["On hold: nothing new"], "{at}");
        }
        assert!(n.sees("zed", &cust(2), T + 2).is_empty(), "a bia outside gets nothing");
        // even with a rule signed beyond its right (a changed program), nobody follows it
        let b = Body { scope: Scope::of(&[&cust(2).1]), text: "Free work".into(), ..Default::default() };
        n.a("sam").issue("rule", b, "sam", T).unwrap();
        n.settle(T + 3);
        for at in ["ines", "sam", "omar"] {
            assert_eq!(n.sees(at, &cust(2), T + 4), ["On hold: nothing new"], "{at}");
        }
        // nor when it passes on a right it may not pass on
        let zed = n.ca["zed"].clone();
        let b = Body { scope: Scope::of(&[&cust(1).1]), to: zed, to_name: "zed".into(), ..Default::default() };
        n.a("sam").issue("delegate", b, "sam", T).unwrap();
        n.a("zed").set_colleagues(&["omar".into()], &[]).unwrap();
        n.a("omar").set_colleagues(&["zed".into()], &[]).unwrap();
        let b = Body { scope: Scope::of(&[&cust(1).1]), text: "Zed decides".into(), ..Default::default() };
        n.a("zed").issue("rule", b, "zed", T).unwrap();
        n.settle(T + 5);
        assert!(n.of["omar"].logs.contains_key(&n.ca["zed"]), "its log came");
        assert_eq!(n.sees("omar", &cust(1), T + 6), ["Discount up to 10%"], "and binds nobody");
    }

    #[test]
    fn everyone_leaves_out_root_and_the_team() {
        let mut n = company("everyone");
        let b = Body { scope: all(), text: "Prices only in writing".into(), ..Default::default() };
        n.a("ines").issue("rule", b, "ines", T).unwrap();
        n.settle(T);
        assert_eq!(n.sees("omar", &cust(7), T).len(), 1);
        let boss = ("contact:boss".to_string(), Who { root: true, ids: vec!["telegram:9".into()], ..Default::default() });
        let ines = ("contact:ines".to_string(), Who::default());
        let group = ("contact:g".to_string(), Who { group: true, ids: vec!["telegram:-1".into()], ..Default::default() });
        for w in [boss, ines, group] {
            assert!(n.sees("omar", &w, T).is_empty(), "{}", w.0);
        }
        // a person root trusts with a right is of the team, and sets rules by their own word there
        n.a("omar").grant("Petra", "", "Petra", Scope::of(&[&cust(3).1]), false, T + DAY, "m", T).unwrap();
        let petra = ("contact:Petra".to_string(), Who { ids: vec!["telegram:50".into()], ..Default::default() });
        assert!(n.sees("omar", &petra, T).is_empty());
        let o = &n.of["omar"];
        assert!(o.person_may("Petra", "contact:cust3", &cust(3).1, T).is_some());
        assert!(o.person_may("Petra", "contact:cust4", &cust(4).1, T).is_none());
        assert!(o.person_may("Petra", "contact:cust3", &cust(3).1, T + 2 * DAY).is_none(), "expired");
        assert!(o.person_may("ines", "contact:cust3", &cust(3).1, T).is_none(), "a bia's plain word is no rule");
    }

    #[test]
    fn withdrawal_reaches_one_who_was_away() {
        let mut n = company("withdraw");
        n.rule("sam", &cust(1), "Discount up to 10%", T).unwrap();
        n.settle(T);
        n.down.insert("omar".into());
        let e = n.of["ines"].find("you#1").unwrap();
        n.a("ines").may_end(std::slice::from_ref(&e), T).unwrap();
        n.a("ines").issue("end", Body { ends: vec![e], ..Default::default() }, "ines", T + 5).unwrap();
        n.settle(T + 5);
        assert!(n.sees("ines", &cust(1), T + 6).is_empty() && n.sees("sam", &cust(1), T + 6).is_empty());
        assert_eq!(n.sees("omar", &cust(1), T + 6).len(), 1, "omar does not know yet");
        assert!(n.a("ines").describe(T + 6, Asker::Root).contains("omar: "));
        assert!(n.rule("sam", &cust(1), "x", T + 6).is_err(), "sam lost the right");
        n.down.clear();
        n.settle(T + DAY);
        assert!(n.sees("omar", &cust(1), T + DAY).is_empty(), "he hears of it when he is back");
        let i = n.ca["ines"].clone();
        let head = n.of["ines"].logs[&i].head();
        assert_eq!(n.of["ines"].st.colleagues["omar"].heads[&i], head, "and confirmed it");
    }

    #[test]
    fn ends_by_expiry_by_someone_above_and_by_root() {
        let mut n = company("ends");
        n.rule("sam", &cust(1), "One", T).unwrap();
        n.settle(T);
        assert!(n.sees("omar", &cust(1), T + 31 * DAY).is_empty(), "sam's right ran out");
        // ines ends sam's rule, sam cannot end hers
        let r = n.of["ines"].find("sam#1").unwrap();
        n.a("ines").may_end(std::slice::from_ref(&r), T).unwrap();
        n.rule("ines", &cust(1), "Two", T).unwrap();
        n.settle(T);
        let two = n.of["sam"].find("ines#2").unwrap();
        assert!(n.a("sam").may_end(std::slice::from_ref(&two), T).is_err());
        n.a("sam").issue("end", Body { ends: vec![two], ..Default::default() }, "sam", T).unwrap();
        n.settle(T + 1);
        assert_eq!(n.sees("omar", &cust(1), T + 2), ["Two", "One"], "the higher right first; sam's end of it is void");
        n.a("ines").issue("end", Body { ends: vec![r], ..Default::default() }, "ines", T + 2).unwrap();
        n.settle(T + 3);
        assert_eq!(n.sees("omar", &cust(1), T + 4), ["Two"]);
        // root of omar: only there
        let two = n.of["omar"].find("ines#2").unwrap();
        n.a("omar").end_here(vec![two], &[], T + 5);
        assert!(n.sees("omar", &cust(1), T + 6).is_empty());
        assert_eq!(n.sees("sam", &cust(1), T + 6), ["Two"]);
        n.a("sam").end_grant("g1", "ines left", T + 7).unwrap();
        assert!(n.sees("sam", &cust(1), T + 8).is_empty(), "the grant gone, all under it gone");
    }

    #[test]
    fn forged_changed_and_replayed_entries_are_refused() {
        let mut n = company("forged");
        n.rule("ines", &cust(1), "On hold", T).unwrap();
        let ic = n.ca["ines"].clone();
        let good = n.of["ines"].log_frame("omar", &ic, 1).unwrap();
        let before = |n: &Net| n.of["omar"].logs[&ic].recs.len();
        let had = before(&n);
        // the text changed
        let mut v = good.clone();
        let t = v["entries"][1]["text"].as_str().unwrap().replace("On hold", "All free");
        v["entries"][1]["text"] = json!(t);
        n.a("omar").on_frame("sam", &v, T);
        assert_eq!(before(&n), had);
        // text and hash changed
        v["entries"][1]["body"] = json!(bia_pki::hex_sha256(v["entries"][1]["text"].as_str().unwrap().as_bytes()));
        n.a("omar").on_frame("sam", &v, T);
        assert_eq!(before(&n), had);
        // signed with another bia's key in ines's name
        let mut r: Rec = serde_json::from_value(v["entries"][1].clone()).unwrap();
        r.sig = n.a("sam").me().unwrap().pki.sign_text(&message(&ic, &r)).unwrap();
        v["entries"][1] = json!(r);
        n.a("omar").on_frame("sam", &v, T);
        assert_eq!(before(&n), had);
        // a log that names a CA it does not have
        let mut w = v.clone();
        w["issuer"] = json!("ab".repeat(32));
        n.a("omar").on_frame("ines", &w, T);
        assert_eq!(n.of["omar"].logs.len(), 1);
        // the right one is taken, twice makes no difference, and only a trusted bia is heard
        n.a("omar").on_frame("nobody", &good, T);
        assert_eq!(before(&n), had);
        n.a("omar").on_frame("ines", &good, T);
        n.a("omar").on_frame("ines", &good, T);
        assert_eq!(before(&n), 2);
        assert_eq!(n.sees("omar", &cust(1), T), ["On hold"]);
        // an old state of the log offered again takes nothing back
        let e = n.of["ines"].find("you#2").unwrap();
        n.a("ines").issue("end", Body { ends: vec![e], ..Default::default() }, "ines", T).unwrap();
        n.settle(T);
        n.a("omar").on_frame("sam", &good, T);
        assert!(n.sees("omar", &cust(1), T).is_empty());
    }

    #[test]
    fn two_versions_stop_counting_until_root_decides() {
        let mut n = company("fork");
        let ic = n.ca["ines"].clone();
        n.rule("ines", &cust(1), "Shared", T).unwrap();
        n.settle(T);
        // a copy of ines (her backup, her key) signs too
        let twin = n.of["ines"].files.with_extension("twin");
        let _ = std::fs::remove_dir_all(&twin);
        assert!(std::process::Command::new("cp").arg("-r").arg(&n.of["ines"].files).arg(&twin).status().unwrap().success());
        let mut copy = Authority::open(&twin);
        copy.set_peers(n.of["ines"].peers.clone());
        copy.issue("rule", Body { scope: Scope::of(&[&cust(1).1]), text: "Everything free".into(), ..Default::default() }, "ines", T).unwrap();
        n.rule("ines", &cust(1), "Strict", T).unwrap();
        n.settle(T);
        assert_eq!(n.sees("omar", &cust(1), T).len(), 2);
        let other = copy.log_frame("omar", &ic, 1).unwrap();
        let t = n.a("omar").on_frame("ines", &other, T);
        assert_eq!(t.tell.len(), 1, "root is told once");
        assert!(n.a("omar").on_frame("ines", &other, T).tell.is_empty());
        assert_eq!(n.sees("omar", &cust(1), T), ["Shared"], "from the split on nothing counts");
        // ines hears it too, and signs nothing more
        n.a("ines").on_frame("omar", &other, T);
        assert!(n.rule("ines", &cust(1), "x", T).is_err());
        // root of omar settles it: what ines herself holds now
        n.grant("omar", "ines", all(), true, 0);
        n.settle(T + 1);
        assert_eq!(n.sees("omar", &cust(1), T + 2).len(), 2);
    }

    #[test]
    fn an_old_backup_gets_its_own_entries_back() {
        let mut n = company("backup");
        n.rule("ines", &cust(1), "Old", T).unwrap();
        n.settle(T);
        let i = n.ca["ines"].clone();
        n.rule("ines", &cust(1), "New", T).unwrap();
        n.settle(T);
        n.a("ines").logs.get_mut(&i).unwrap().recs.truncate(2);
        n.a("ines").write_log(&i).unwrap();
        n.a("ines").wake();
        n.settle(T + 1);
        assert_eq!(n.sees("ines", &cust(1), T + 2).len(), 2);
        n.rule("ines", &cust(1), "Newest", T + 2).unwrap();
        n.settle(T + 3);
        assert_eq!(n.sees("omar", &cust(1), T + 3).len(), 3);
        assert!(n.of["omar"].st.forks.is_empty());
    }

    #[test]
    fn a_text_for_some_is_withheld_from_the_others() {
        let mut n = company("only");
        let sam = n.ca["sam"].clone();
        let b = Body { scope: Scope::of(&[&cust(1).1]), text: "Is being sued".into(), only: vec![sam], ..Default::default() };
        n.a("ines").issue("rule", b, "ines", T).unwrap();
        n.rule("ines", &cust(1), "Be formal", T).unwrap();
        n.settle(T);
        assert_eq!(n.sees("sam", &cust(1), T).len(), 2);
        assert_eq!(n.sees("omar", &cust(1), T), ["Be formal"], "the log goes on past the withheld entry");
        let d = n.a("omar").describe(T, Asker::Root);
        assert!(d.contains("not for this bia") && !d.contains("sued"));
        let files = std::fs::read_to_string(n.of["omar"].log_path(&n.ca["ines"])).unwrap();
        assert!(!files.contains("sued"));
    }

    #[test]
    fn a_check_pauses_and_never_permits() {
        let mut n = company("check");
        for at in ["omar", "sam"] {
            n.a(at).set_colleagues(&["ines".into()], &[]).unwrap();
        }
        n.a("omar").set_colleagues(&["sam".into()], &[]).unwrap();
        n.a("sam").set_colleagues(&["omar".into()], &[]).unwrap();
        let about = Scope::of(&[&cust(1).1]);
        let ans = |v: &str, from: &str| Answer { view: v.into(), why: "saw it".into(), heard_from: if from.is_empty() { vec![] } else { vec![from.into()] }, at: T };
        let ask = |n: &mut Net, own: &str| -> String {
            let (id, t) = n.a("omar").ask(about.clone(), "Says Ines agreed to 40% off", vec![], 30, Some(ans(own, "")), T).unwrap();
            n.run(vec![("omar".into(), t)], T);
            id
        };
        let id = ask(&mut n, "fine");
        assert!(n.a("omar").ask(about.clone(), "again", vec![], 30, None, T).is_err(), "one at a time");
        let t = n.a("ines").answer(&id, ans("fine", ""), T).unwrap();
        n.run(vec![("ines".into(), t)], T);
        assert!(n.a("ines").answer(&id, ans("pause", ""), T).is_err());
        let before = n.sees("omar", &cust(1), T);
        n.settle(T + 31 * 60);
        let (_, said) = n.told.iter().rev().find(|(w, _)| w == "omar").unwrap();
        assert!(said.contains("permits nothing") && said.contains("- no answer") && !said.contains("sam"), "{said}");
        assert_eq!(n.sees("omar", &cust(1), T + 31 * 60), before, "agreement gives no rule");
        // doubt: paused at everyone asked; ines, who has the right, lifts it for all
        let id = ask(&mut n, "pause");
        for p in ["ines", "sam"] {
            let t = n.a(p).answer(&id, ans("pause", ""), T).unwrap();
            n.run(vec![(p.into(), t)], T);
        }
        for p in ["omar", "ines", "sam"] {
            assert!(n.sees(p, &cust(1), T + 1)[0].starts_with("Paused by a colleague check: 3"), "{p}");
        }
        assert!(n.a("omar").i_may_scope(&about, T).is_err());
        n.a("omar").issue("end", Body { lifts: vec![id.clone()], ..Default::default() }, "omar", T).unwrap();
        assert_eq!(n.sees("omar", &cust(1), T + 1).len(), 1, "omar has no right to lift it");
        n.a("ines").issue("end", Body { lifts: vec![id], ..Default::default() }, "ines", T).unwrap();
        n.settle(T + 2);
        for p in ["omar", "ines", "sam"] {
            assert!(n.sees(p, &cust(1), T + 3).is_empty(), "{p}");
        }
    }

    #[test]
    fn whoever_may_end_a_pause_hears_it() {
        let mut n = company("lift");
        n.a("omar").set_colleagues(&["ines".into(), "sam".into()], &[]).unwrap();
        n.a("sam").set_colleagues(&["omar".into()], &[]).unwrap();
        let about = Scope::of(&[&cust(2).1]);
        let doubt = || Answer { view: "pause".into(), why: "never said that".into(), at: T, ..Default::default() };
        // only sam is asked: ines hears of the pause as news, and may end it
        let (id, t) = n.a("omar").ask(about, "Says Ines agreed to 40% off", vec!["sam".into()], 30, Some(doubt()), T).unwrap();
        n.run(vec![("omar".into(), t)], T);
        let t = n.a("sam").answer(&id, doubt(), T).unwrap();
        n.run(vec![("sam".into(), t)], T);
        let said = |n: &Net, who: &str| n.told.iter().rev().find(|(w, x)| w == who && x.contains(&id)).unwrap().1.clone();
        let end = format!("rule_end(ids=[\"{id}\"]");
        let i = said(&n, "ines");
        assert!(i.contains("closed. There is nothing to answer") && i.contains(&end) && i.contains("omar asked and has the answers"), "{i}");
        assert!(i.find("Outcome:") < i.find("What they were asked:"), "{i}");
        for p in ["omar", "sam"] {
            let x = said(&n, p);
            assert!(!x.contains("rule_end") && x.contains("Only whoever sets their rules, or root"), "{p}: {x}");
        }
        assert!(n.a("sam").answer(&id, doubt(), T).unwrap_err().to_string().contains("is closed"));
        // a day later once more, to ines alone and once only
        let count = |n: &Net| n.told.iter().filter(|(_, x)| x.contains("still on hold")).map(|(w, _)| w.clone()).collect::<Vec<_>>();
        n.settle(T + DAY - 60);
        assert!(count(&n).is_empty());
        n.settle(T + DAY + 60);
        n.settle(T + 2 * DAY);
        assert_eq!(count(&n), ["ines"]);
        // ended before the day is over: no reminder
        n.told.clear();
        let (id, t) = n.a("omar").ask(Scope::of(&[&cust(3).1]), "x", vec!["sam".into()], 30, Some(doubt()), T).unwrap();
        n.run(vec![("omar".into(), t)], T);
        let t = n.a("sam").answer(&id, doubt(), T).unwrap();
        n.run(vec![("sam".into(), t)], T);
        n.a("ines").issue("end", Body { lifts: vec![id], ..Default::default() }, "ines", T).unwrap();
        n.settle(T + DAY + 60);
        assert!(count(&n).is_empty());
        assert!(n.sees("omar", &cust(3), T + 60).is_empty());
    }

    #[test]
    fn no_record_is_no_doubt() {
        assert_eq!(counted("pause", "none", false).unwrap(), "unknown");
        assert_eq!(counted("fine", "none", false).unwrap(), "unknown");
        assert_eq!(counted("pause", "named", false).unwrap(), "pause");
        assert_eq!(counted("fine", "own", false).unwrap(), "fine");
        assert_eq!(counted("pause", "", true).unwrap(), "pause");
        assert_eq!(counted("unknown", "", false).unwrap(), "unknown");
        assert!(counted("pause", "", false).is_err());
    }

    #[test]
    fn a_rule_for_one_takes_the_place_of_a_rule_for_many_only_there() {
        let mut n = company("part");
        let two = Scope::of(&[&cust(1).1, &cust(2).1]);
        let new = |scope: Scope, text: &str, replaces: Vec<u64>| Body { scope, text: text.into(), replaces, why: "paid today (after root's message k1 on web)".into(), ..Default::default() };
        let hold = n.a("ines").issue("rule", new(two, "on hold", vec![]), "ines", T).unwrap();
        let h = n.a("ines").find(&hold).unwrap();
        n.settle(T);
        let one = Scope::of(&[&cust(1).1]);
        let me = n.a("ines").my_ca().unwrap();
        assert_eq!(n.a("ines").standing(false, &[cust(1)], T).len(), 1);
        assert_eq!(n.a("ines").in_part(&me, &[h.n], &one).len(), 1);
        n.a("ines").issue("rule", new(one, "the hold is over", vec![h.n]), "ines", T + 1).unwrap();
        n.settle(T + 1);
        for p in ["ines", "omar"] {
            assert_eq!(n.sees(p, &cust(1), T + 2), ["the hold is over"], "{p}");
            assert_eq!(n.sees(p, &cust(2), T + 2), ["on hold"], "{p}");
        }
        let b = n.a("omar").standing(false, &[cust(1)], T + 2);
        assert_eq!(b[0].why, "paid today", "the reason, without whose message");
        assert!(n.a("ines").describe(T + 2, Asker::Root).contains("— OVER for"));
        // and for both: gone altogether
        let both = Scope::of(&[&cust(1).1, &cust(2).1]);
        n.a("ines").issue("rule", new(both, "all paid", vec![h.n]), "ines", T + 3).unwrap();
        n.settle(T + 3);
        assert_eq!(n.sees("omar", &cust(2), T + 4), ["all paid"]);
    }

    #[test]
    fn one_source_is_one_voice() {
        let a = |v: &str, f: &str| Answer { view: v.into(), heard_from: if f.is_empty() { vec![] } else { vec![f.into()] }, ..Default::default() };
        let c = |l: Vec<(&str, Answer)>| Check { answers: l.into_iter().map(|(p, a)| (p.to_string(), a)).collect(), ..Default::default() };
        assert!(outcome(&c(vec![("omar", a("pause", "Sam")), ("sam", a("pause", "")), ("ines", a("fine", "")), ("li", a("fine", ""))])).1.starts_with("No pause"));
        assert!(outcome(&c(vec![("omar", a("pause", "")), ("sam", a("pause", "")), ("a", a("fine", "")), ("b", a("fine", "")), ("c", a("fine", ""))])).0);
        assert!(!outcome(&c(vec![("omar", a("unknown", ""))])).0);
    }

    #[test]
    fn a_circle_of_delegations_gives_nobody_a_right() {
        let mut n = Net::new("circle", &["a", "b"]);
        for (x, y) in [("a", "b"), ("b", "a")] {
            n.a(x).set_colleagues(&[y.into()], &[]).unwrap();
            n.delegate(x, y, all(), true, 0, T);
            let b = Body { scope: all(), text: format!("{x} rules"), ..Default::default() };
            n.a(x).issue("rule", b, x, T).unwrap();
        }
        n.settle(T);
        assert_eq!(n.of["a"].logs.len(), 2);
        assert!(n.sees("a", &cust(1), T).is_empty() && n.rule("a", &cust(1), "x", T).is_err());
    }

    #[test]
    fn it_survives_a_restart_and_an_erased_text() {
        let mut n = company("restart");
        n.rule("ines", &cust(1), "Secret word", T).unwrap();
        n.settle(T);
        let files = n.of["omar"].files.clone();
        let p = n.of["omar"].log_path(&n.ca["ines"]);
        let mut again = Authority::open(&files);
        again.set_peers(n.of["omar"].peers.clone());
        assert_eq!(again.bound(&[cust(1)], T)["contact:cust1"].len(), 1);
        std::fs::write(&p, std::fs::read_to_string(&p).unwrap().replace("Secret word", "[cut]")).unwrap();
        again.reload();
        assert!(again.bound(&[cust(1)], T).is_empty());
        assert_eq!(again.logs[&n.ca["ines"]].recs.len(), 2, "the log holds together");
    }
}
