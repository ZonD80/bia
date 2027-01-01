//! Rooms: several bias talk one thing over together, for a short while.
//!
//! One of them hosts. It sends a signed invitation (topic, whom it is about, who is invited,
//! until when). Each invited bia signs that it joins exactly this room, or refuses. Only then
//! the host opens it, for those who confirmed, and gives everyone all confirmations, so each
//! can check who is there. Nobody joins later.
//!
//! The talk goes in rounds: everyone answers once or passes, the host reads all answers, and
//! its next words go out together with them. So each bia is woken once a round, however many
//! they are. Every word is signed by whoever said it, for this roster and this round: the host
//! passes it on and cannot change it, and it is worth nothing in another room.
//!
//! Nobody can hold a room up: when somebody does not answer, the host's model is told, as with
//! its own unanswered messages, and goes on without them, asks again or closes the room.
//!
//! Between two rounds the host may ask somebody outside for their opinion, a bia or a person:
//! they get a summary and a question, answer once, and see nothing else. With the signed yes of
//! everybody in the room, somebody can also join for good. A person takes part on a web page
//! with a link that works once (bia-mcp-web, roompage.rs); a person has no key of their own, so
//! what they say is the host's word, and shown as that.
//!
//! The host proposes a result. When all agree the room closes by itself, and the result becomes
//! a shared entry (authority.rs). The program reads no meaning: what was said, and whether to
//! agree, is the models' business.
//!
//! Frames go over the links between bias as `data` (ops `room_*`) and repeat until answered.
//! state/rooms.json.

use crate::authority::{Scope, Todo};
use anyhow::{anyhow, bail, Result};
use bia_pki::Pki;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const CH_ROOMS: &str = "rooms";
pub const FUNCTIONS: &[&str] = &["room_open", "room_join", "room_say", "room_next", "room_wait", "room_invite", "room_close", "rooms"];
/// First line of everything signed here.
const KIND: &str = "bia-room-v1\n";
/// After this without a confirmation, or without an answer in a round, the host's model is told
/// who is silent and decides; again after twice as long, and so on.
const WAIT: u64 = 180;
/// The same for a person, who has to find the link first; the room stays open this long for them.
const WAIT_PERSON: u64 = 900;
const PERSON: u64 = 3600;
/// Someone who takes part on a web page, in place of a CA key: `link:<8 hex>`.
pub const LINK: &str = "link:";
const MAX_GUESTS: usize = 12;
const MINUTES: u64 = 60;
const MAX_MINUTES: u64 = 24 * 60;
/// After these the host is told to ask whoever has the last word; then no more.
const ROUNDS: u32 = 3;
const MAX_ROUNDS: u32 = 6;
const MAX_SEATS: usize = 12;
const MAX_TEXT: usize = 1500;
const MAX_ROOMS: usize = 50;
/// An unanswered frame goes out again after this, so often.
const AGAIN: u64 = 60;
const TRIES: u32 = 5;

pub fn is_function(name: &str) -> bool {
    FUNCTIONS.contains(&name)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Seat {
    pub ca: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Signed {
    ca: String,
    pem: String,
    text: String,
    sig: String,
}

impl Signed {
    fn of(pki: &Pki, v: &Value) -> Result<Signed> {
        let text = format!("{KIND}{v}");
        Ok(Signed { ca: pki.ca_sha256()?, pem: pki.ca_pem()?, sig: pki.sign_text(&text)?, text })
    }
    fn hash(&self) -> String {
        bia_pki::hex_sha256(self.text.as_bytes())
    }
    /// What it says, when this key signed it and it is of this kind.
    fn read(&self, kind: &str) -> Option<Value> {
        bia_pki::signin::verify_text(&self.pem, &self.ca, &self.text, &self.sig).ok()?;
        let v: Value = serde_json::from_str(self.text.strip_prefix(KIND)?).ok()?;
        (v["kind"] == kind).then_some(v)
    }
}

/// Somebody asked from outside, or invited to join (host).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Guest {
    /// a CA key, or `link:…` for a person
    id: String,
    name: String,
    /// to join for good; else for one opinion
    member: bool,
    summary: String,
    question: String,
    state: Ask1,
    /// what was sent, signed: the question, or the invitation
    ask: Option<Signed>,
    /// their opinion, signed (a bia)
    opinion: Option<Signed>,
    text: String,
    /// the room heard the opinion
    shared: bool,
    opened: bool,
    /// who they are signed in as on the host's web server
    by: String,
    frame: Value,
    /// a person who joined sees the talk from this line on
    from: usize,
    /// the page as it was last put up
    page: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
enum Ask1 {
    /// the room has not agreed yet that they join
    #[default]
    Vote,
    Pending,
    Done,
    Passed,
}

impl Guest {
    fn person(&self) -> bool {
        self.id.starts_with(LINK)
    }
}

/// How the roster grew: everybody's yes and the newcomer's own.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Grown {
    roster: Option<Signed>,
    consents: Vec<Signed>,
    join: Option<Signed>,
}

/// Something said in a room.
struct Said {
    who: String,
    text: String,
    yes: Option<bool>,
    join: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub enum Stage {
    /// invited, this bia has not answered
    #[default]
    Asked,
    /// confirmations are coming in
    Waiting,
    Open,
    Closed,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Line {
    round: u32,
    who: String,
    text: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Room {
    pub id: String,
    pub hosting: bool,
    pub host: Seat,
    pub topic: String,
    pub question: String,
    pub about: Scope,
    /// shared entries the result takes the place of (the host's business)
    #[serde(default)]
    pub entries: Vec<String>,
    /// only those in the room get the result
    #[serde(default)]
    pub private: bool,
    /// who is invited, without the host
    seats: Vec<Seat>,
    invite: Signed,
    #[serde(default)]
    joins: BTreeMap<String, Signed>,
    #[serde(default)]
    refused: BTreeMap<String, String>,
    /// the signed roster
    #[serde(default)]
    roster: Option<Signed>,
    /// who is in, the host too (CA fingerprints)
    #[serde(default)]
    members: Vec<String>,
    #[serde(default)]
    round: u32,
    /// the result proposed in this round
    #[serde(default)]
    pub result: String,
    /// the answers of this round (host)
    #[serde(default)]
    says: BTreeMap<String, Signed>,
    /// the model got all answers of this round (host)
    #[serde(default)]
    told: bool,
    /// those the host goes on without, in this round (or who did not confirm)
    #[serde(default)]
    passed: Vec<String>,
    /// how often the host's model was told of the silent ones in this round
    #[serde(default)]
    asked: u32,
    /// the host asked again this often in this round; at a member: the last it was told of
    #[serde(default)]
    nudge: u32,
    /// the frame the others must answer (host), or this bia's last answer (member)
    #[serde(default)]
    frame: Value,
    /// words given with the confirmation, for the first round
    #[serde(default)]
    held: String,
    /// the result this bia agreed to last
    #[serde(default)]
    pub agreed: Vec<String>,
    talk: Vec<Line>,
    pub stage: Stage,
    until: u64,
    due: u64,
    #[serde(default)]
    again: u64,
    #[serde(default)]
    tries: u32,
    #[serde(default)]
    pub outcome: String,
    /// somebody the host proposes to let in, in this round: their id, their name
    #[serde(default)]
    vote: String,
    #[serde(default)]
    vote_name: String,
    /// rounds that were only such votes
    #[serde(default)]
    votes: u32,
    #[serde(default)]
    guests: Vec<Guest>,
    /// invitations after the first one (host)
    #[serde(default)]
    invites: Vec<Signed>,
    #[serde(default)]
    grown: Vec<Grown>,
    /// hashes of all rosters this room had
    #[serde(default)]
    rosters: Vec<String>,
    /// this bia was asked for an opinion and is not in the room
    #[serde(default)]
    guest: bool,
}

/// A result everybody in the room agreed to: the host's program keeps it.
#[derive(Clone, Debug)]
pub struct Agreed {
    pub room: String,
    pub text: String,
    pub about: Scope,
    pub entries: Vec<String>,
    pub private: bool,
    /// CA fingerprints, the host too
    pub members: Vec<String>,
    pub names: Vec<String>,
}

/// What a room is opened for.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub topic: String,
    pub question: String,
    pub about: Scope,
    pub entries: Vec<String>,
    pub private: bool,
    /// 0 = the usual time
    pub minutes: u64,
}

#[derive(Default, Debug)]
pub struct Did {
    pub todo: Todo,
    pub agreed: Vec<Agreed>,
    /// persons who need their link now: (room, link id, name)
    pub links: Vec<(String, String, String)>,
}

pub struct Rooms {
    path: PathBuf,
    all: Vec<Room>,
}

/// Another's words on one line, and no longer than ours may be.
fn line(s: &str, max: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

impl Room {
    fn live(&self) -> bool {
        self.stage != Stage::Closed
    }
    fn name(&self, ca: &str) -> String {
        if ca == self.host.ca {
            return self.host.name.clone();
        }
        self.seats.iter().find(|s| s.ca == ca).map(|s| s.name.clone()).unwrap_or_else(|| "another bia".into())
    }
    fn others(&self) -> impl Iterator<Item = &Seat> {
        self.seats.iter().filter(|s| self.members.contains(&s.ca))
    }
    /// Who has neither confirmed nor refused, or not answered in this round (host).
    fn silent(&self) -> Vec<Seat> {
        let guests = self.guests.iter().filter(|g| self.live() && g.state == Ask1::Pending).map(|g| Seat { ca: g.id.clone(), name: g.name.clone() });
        self.seats
            .iter()
            .filter(|s| !self.passed.contains(&s.ca))
            .filter(|s| match self.stage {
                Stage::Waiting => !self.joins.contains_key(&s.ca) && !self.refused.contains_key(&s.ca),
                Stage::Open => !self.told && self.members.contains(&s.ca) && !self.says.contains_key(&s.ca),
                _ => false,
            })
            .cloned()
            .chain(guests)
            .collect()
    }
    /// What each said in this round (host).
    fn answers(&self) -> Vec<(String, String)> {
        self.others().filter_map(|s| Some((s.name.clone(), said(self, self.says.get(&s.ca)?, self.round)?.text))).collect()
    }
    /// The frame to send somebody silent again.
    fn frame_for(&self, id: &str) -> Value {
        self.guests.iter().find(|g| g.id == id && g.state == Ask1::Pending).map(|g| g.frame.clone()).unwrap_or_else(|| self.frame.clone())
    }
    /// Somebody of the room as the page of a person shows them.
    fn shown<'a>(&'a self, who: &'a str) -> &'a str {
        if who == "you" { &self.host.name } else { who }
    }
    /// What the page of a person shows now.
    fn page(&self, g: &Guest) -> Value {
        let inside = g.member && self.members.contains(&g.id);
        let closed = !self.live() || matches!(g.state, Ask1::Vote | Ask1::Passed if !inside);
        let mut v = json!({
            "host": self.host.name, "topic": self.topic, "summary": g.summary, "question": g.question, "name": g.name,
            "member": g.member, "until": self.until, "closed": closed,
        });
        if inside {
            v["members"] = json!(self.members.iter().map(|m| self.name(m)).collect::<Vec<_>>());
            v["talk"] = json!(self.talk[g.from.min(self.talk.len())..].iter().map(|l| json!({"round": l.round, "who": self.shown(&l.who), "me": l.who == g.name, "text": l.text})).collect::<Vec<_>>());
            v["outcome"] = json!(if self.live() { "" } else { &self.outcome });
            if self.live() && !self.told && self.round > 0 && !self.says.contains_key(&g.id) && !self.passed.contains(&g.id) {
                v["ask"] = json!({"n": self.round, "result": self.result, "join": self.vote_name});
            }
        } else if !closed && g.state == Ask1::Pending {
            v["ask"] = if g.member { json!({"n": 0, "enter": true}) } else { json!({"n": 1}) };
        }
        v
    }
    fn names_in(&self) -> Vec<String> {
        self.members.iter().map(|m| self.name(m)).collect()
    }
    fn about_line(&self) -> String {
        if self.about.names.is_empty() { String::new() } else { format!(" about {}", self.about.names.join(", ")) }
    }
    fn close(&mut self, outcome: String) {
        self.stage = Stage::Closed;
        self.outcome = outcome;
        self.frame = Value::Null;
        self.says.clear();
    }
    pub fn show(&self) -> String {
        let mut s = format!("{}: {}{}. Host: {}{}. ", self.id, self.topic, self.about_line(), self.host.name, if self.hosting { " (you)" } else { "" });
        s.push_str(&match self.stage {
            Stage::Asked => "You are invited and have not answered.".to_string(),
            Stage::Waiting => {
                let open: Vec<&str> = self.seats.iter().filter(|x| !self.joins.contains_key(&x.ca) && !self.refused.contains_key(&x.ca)).map(|x| x.name.as_str()).collect();
                if self.hosting { format!("Waiting for confirmations of {}.", open.join(", ")) } else { "You confirmed; it is not open yet.".into() }
            }
            Stage::Open => format!("Open, round {}. In it: {}.", self.round, self.names_in().join(", ")),
            Stage::Closed => format!("Closed: {}.", self.outcome),
        });
        for (ca, why) in &self.refused {
            s.push_str(&format!("\n{} did not join{}", self.name(ca), if why.is_empty() { String::new() } else { format!(": {why}") }));
        }
        s.push_str(&format!("\nquestion: {}", self.question));
        for l in &self.talk {
            s.push_str(&format!("\n{}. {}: {}", l.round, l.who, l.text));
        }
        for g in self.guests.iter().filter(|g| g.state != Ask1::Done) {
            s.push_str(&format!("\n{} {}: {}", g.name, if g.member { "(to join)" } else { "(asked for an opinion)" }, match g.state {
                Ask1::Vote => "the others have not agreed",
                Ask1::Passed => "you went on without them",
                _ if g.opened => "has opened the link, no answer yet",
                _ => "no answer yet",
            }));
        }
        if !self.result.is_empty() && self.live() {
            s.push_str(&format!("\nproposed result: {}", self.result));
        }
        s
    }
}

impl Rooms {
    pub fn load(files: &Path) -> Rooms {
        let path = files.join("state").join("rooms.json");
        Rooms { all: bia_mcp::statefile::read_or_default(&path), path }
    }

    fn save(&mut self) {
        while self.all.len() > MAX_ROOMS {
            let i = self.all.iter().position(|r| !r.live()).unwrap_or(0);
            self.all.remove(i);
        }
        let _ = bia_mcp::statefile::write_json(&self.path, &self.all);
    }

    fn at(&self, id: &str) -> Result<usize> {
        self.all.iter().position(|r| r.id.eq_ignore_ascii_case(id.trim())).ok_or_else(|| anyhow!("no room {id} here: rooms() lists them"))
    }

    fn live_at(&self, id: &str, hosting: bool) -> Result<usize> {
        let i = self.at(id)?;
        let r = &self.all[i];
        if !r.live() {
            bail!("{} is closed: {}", r.id, r.outcome);
        }
        if r.hosting != hosting {
            bail!(if hosting { "only the host does that: say it in the room (room_say)" } else { "you host this room: room_next says something to all" });
        }
        Ok(i)
    }

    /// Results all agreed to in rooms of others: (the host's CA key, text).
    pub fn agreed(&self) -> Vec<(String, String)> {
        self.all.iter().filter(|r| !r.live() && !r.hosting).flat_map(|r| r.agreed.iter().map(|t| (r.host.ca.clone(), t.clone()))).collect()
    }

    /// The shared entries a room is about.
    pub fn entries(&self, id: &str) -> Vec<String> {
        self.at(id).map(|i| self.all[i].entries.clone()).unwrap_or_default()
    }

    /// For the model: the live rooms about one of these ids, and which one stays when two are
    /// about the same (every side can tell it from the ids alone). Empty when there is none.
    pub fn open_about(&self, ids: &[String]) -> String {
        let v: Vec<String> = self.about(ids).iter().map(|r| format!("{} (\"{}\", host {})", r.id, r.topic, if r.hosting { "you" } else { &r.host.name })).collect();
        if v.is_empty() {
            return String::new();
        }
        format!("Already open about them: {}. If it is the same question, one room is enough: the one whose id comes first in the alphabet stays, the host of the other closes it, and what you have to say you say there.", v.join("; "))
    }

    /// Live rooms about one of these ids.
    pub fn about(&self, ids: &[String]) -> Vec<&Room> {
        self.all.iter().filter(|r| r.live() && r.about.ids.iter().any(|i| ids.contains(i))).collect()
    }

    pub fn list(&self, id: &str) -> Result<String> {
        if !id.is_empty() {
            return Ok(self.all[self.at(id)?].show());
        }
        if self.all.is_empty() {
            return Ok("no rooms".into());
        }
        Ok(self
            .all
            .iter()
            .rev()
            .take(20)
            .map(|r| format!("- {}: {}{}, host {}: {}", r.id, r.topic, r.about_line(), r.host.name, match r.stage {
                Stage::Asked => "you are invited".into(),
                Stage::Waiting => "waiting for confirmations".into(),
                Stage::Open => format!("open, round {}", r.round),
                Stage::Closed => format!("closed: {}", r.outcome),
            }))
            .collect::<Vec<_>>()
            .join("\n"))
    }

    // ---------------------------------------------------------------- what the model does

    pub fn open(&mut self, pki: &Pki, ask: Ask, seats: Vec<Seat>, now: u64) -> Result<(String, Did)> {
        let Ask { topic, question, about, entries, private, minutes } = ask;
        let (topic, question) = (line(&topic, 200), line(&question, MAX_TEXT));
        if topic.is_empty() || question.is_empty() {
            bail!("topic and message are required: what the room is for, and what you ask them, with what they need to know");
        }
        if seats.is_empty() || seats.len() > MAX_SEATS {
            bail!("with names the colleagues to invite, 1 to {MAX_SEATS}");
        }
        let id = format!("R-{}", &bia_pki::hex_sha256(bia_pki::signin::nonce().as_bytes())[..8]);
        let minutes = if minutes == 0 { MINUTES } else { minutes.clamp(5, MAX_MINUTES) };
        let host = Seat { ca: pki.ca_sha256()?, name: pki.agent_name() };
        let until = now + minutes * 60;
        let invite = Signed::of(
            pki,
            &json!({"kind": "invite", "room": id, "host": host, "topic": topic, "question": question, "about": about, "invited": seats, "until": until}),
        )?;
        let r = Room {
            id: id.clone(),
            hosting: true,
            host,
            topic,
            question,
            about,
            entries,
            private,
            seats,
            frame: json!({"op": "room_invite", "invite": invite}),
            invite,
            stage: Stage::Waiting,
            until,
            due: (now + WAIT).min(until),
            again: now + AGAIN,
            ..Default::default()
        };
        let mut d = Did::default();
        for s in &r.seats {
            d.todo.send.push((s.name.clone(), r.frame.clone()));
        }
        self.all.push(r);
        self.save();
        Ok((id, d))
    }

    /// Confirm or refuse an invitation.
    pub fn join(&mut self, pki: &Pki, id: &str, refuse: &str, words: &str) -> Result<(String, Did)> {
        let i = self.live_at(id, false)?;
        let r = &mut self.all[i];
        if r.stage != Stage::Asked {
            bail!("you answered this invitation already");
        }
        let refuse = line(refuse, 300);
        let j = Signed::of(pki, &json!({"kind": "join", "room": r.id, "invite": r.invite.hash(), "in": refuse.is_empty(), "why": refuse}))?;
        r.frame = json!({"op": "room_join", "room": r.id, "join": j});
        let mut d = Did::default();
        d.todo.send.push((r.host.name.clone(), r.frame.clone()));
        let out = if refuse.is_empty() {
            r.stage = Stage::Waiting;
            r.held = line(words, MAX_TEXT);
            format!("confirmed: you join {} and no other room. {}", r.id, if r.held.is_empty() { "You are told when it opens." } else { "Your words go out when it opens; you are told when the host goes on." })
        } else {
            r.close(format!("you did not join: {refuse}"));
            format!("refused: {} goes on without you", r.id)
        };
        self.save();
        Ok((out, d))
    }

    /// A member's one answer of this round.
    pub fn say(&mut self, pki: &Pki, id: &str, text: &str, agree: Option<bool>) -> Result<(String, Did)> {
        let i = self.live_at(id, false)?;
        let r = &mut self.all[i];
        if r.stage != Stage::Open {
            bail!("{} is not open yet: join it with room_join", r.id);
        }
        if r.guest {
            let text = line(text, MAX_TEXT);
            if text.is_empty() {
                bail!("message is required: what you think, or that you do not know");
            }
            let s = Signed::of(pki, &json!({"kind": "opinion", "room": r.id, "ask": r.invite.hash(), "text": text}))?;
            r.frame = json!({"op": "room_opinion", "room": r.id, "opinion": s});
            r.talk.push(Line { round: 0, who: "you".into(), text });
            let mut d = Did::default();
            d.todo.send.push((r.host.name.clone(), r.frame.clone()));
            let (f, out) = (r.frame.clone(), format!("your opinion is with {}", r.host.name));
            r.close(out.clone());
            // kept: the host asks again when it got lost
            r.frame = f;
            self.save();
            return Ok((out, d));
        }
        if r.frame["round"] == r.round {
            bail!("you answered in this round already: you are told when the host goes on");
        }
        let text = line(text, MAX_TEXT);
        let asked = !r.result.is_empty() || !r.vote.is_empty();
        if asked && agree.is_none() {
            bail!("{} is proposed: agree=true, or agree=false with what is wrong in message", if r.vote.is_empty() { "a result".into() } else { format!("that {} joins", r.vote_name) });
        }
        if agree == Some(false) && text.is_empty() {
            bail!("say in message why you do not agree");
        }
        let agree = agree.filter(|_| asked);
        let d = speak(r, pki, &text, agree)?;
        self.save();
        Ok(("said. You are told when the host goes on.".into(), d))
    }

    /// The host's next words, with all answers so far; `result` proposes how it ends, `pass`
    /// names those it no longer waits for.
    pub fn next(&mut self, pki: &Pki, id: &str, text: &str, result: &str, pass: &[String], now: u64) -> Result<(String, Did)> {
        let i = self.live_at(id, true)?;
        let r = &mut self.all[i];
        let silent = r.silent();
        for p in pass {
            match silent.iter().find(|s| s.name.eq_ignore_ascii_case(p.trim())) {
                Some(s) => match r.guests.iter_mut().find(|g| g.id == s.ca && g.state == Ask1::Pending) {
                    Some(g) => g.state = Ask1::Passed,
                    None => r.passed.push(s.ca.clone()),
                },
                None if r.seats.iter().any(|s| s.name.eq_ignore_ascii_case(p.trim())) || r.guests.iter().any(|g| g.name.eq_ignore_ascii_case(p.trim())) => {}
                None => bail!("{p} is not invited to {}", r.id),
            }
        }
        let silent = r.silent();
        if !silent.is_empty() {
            let names: Vec<&str> = silent.iter().map(|s| s.name.as_str()).collect();
            self.save();
            bail!("no answer yet from {}: you are told when it is there or takes long. pass=[names] goes on without them", names.join(", "));
        }
        if r.stage == Stage::Waiting {
            let d = start(r, pki, now)?;
            let out = if r.live() { format!("{} is open: {}. Your question is out; you are told what they say.", r.id, r.names_in().join(", ")) } else { format!("{} is closed: {}", r.id, r.outcome) };
            self.save();
            return Ok((out, d));
        }
        if !r.told {
            // the last ones it waited for were passed just now
            let d = collect(r, pki, now)?;
            if !r.live() {
                let out = format!("{} is closed: {}", r.id, r.outcome);
                self.save();
                return Ok((out, d));
            }
            if text.trim().is_empty() && result.trim().is_empty() {
                self.save();
                return Ok(("you go on without them".into(), d));
            }
        }
        let (text, result) = (line(text, MAX_TEXT), line(result, crate::profiles::MAX_TEXT));
        if text.is_empty() && result.is_empty() {
            self.save();
            if !pass.is_empty() {
                return Ok(("you go on without them".into(), Did::default()));
            }
            bail!("message or result is required");
        }
        if r.round - r.votes >= MAX_ROUNDS {
            bail!("{} had {MAX_ROUNDS} rounds: close it (room_close) and ask whoever has the last word", r.id);
        }
        r.vote.clear();
        r.vote_name.clear();
        let d = turn(r, pki, &text, &result, now)?;
        let out = format!(
            "round {} of {} is out{}",
            r.round,
            r.id,
            if r.round - r.votes >= ROUNDS { ". If this does not settle it, close the room and ask whoever has the last word" } else { "" }
        );
        self.save();
        Ok((out, d))
    }

    /// Between two rounds: ask somebody outside for an opinion, or propose that they join.
    /// `who` is a bia (its key, its name), or a person (no key).
    #[allow(clippy::too_many_arguments)]
    pub fn invite(&mut self, pki: &Pki, id: &str, ca: &str, name: &str, member: bool, summary: &str, question: &str, now: u64) -> Result<(String, Did)> {
        let i = self.live_at(id, true)?;
        let r = &mut self.all[i];
        let (name, summary, question) = (line(name, 60), line(summary, MAX_TEXT), line(question, MAX_TEXT));
        if name.is_empty() {
            bail!("who is required: the name of a bia or a person");
        }
        let person = ca.is_empty();
        // a person whose link got lost: the same again with a new one
        if let Some(g) = r.guests.iter_mut().find(|g| person && g.person() && g.name.eq_ignore_ascii_case(&name) && (g.state == Ask1::Pending || (g.state == Ask1::Done && g.member))) {
            g.page.clear();
            g.by.clear();
            g.opened = false;
            let d = Did { links: vec![(r.id.clone(), g.id.clone(), g.name.clone())], ..Default::default() };
            self.save();
            return Ok((format!("{name} gets a new link, the old one stopped working."), d));
        }
        if r.stage != Stage::Open || !r.told {
            bail!("only between two rounds: you are told when the answers of this one are in (or go on without the silent ones: room_next, pass)");
        }
        if !r.silent().is_empty() {
            bail!("first wait for {}, or go on without them (room_next, pass)", r.silent().iter().map(|s| s.name.clone()).collect::<Vec<_>>().join(", "));
        }
        if summary.is_empty() || question.is_empty() {
            bail!("summary and question are required: they know nothing of the talk but what you write there");
        }
        if r.guests.len() >= MAX_GUESTS || (member && r.seats.len() >= MAX_SEATS) {
            bail!("{} has had as many as it can take", r.id);
        }
        if r.members.iter().any(|m| m == ca) || r.seats.iter().any(|s| s.name.eq_ignore_ascii_case(&name) && r.members.contains(&s.ca)) {
            bail!("{name} is in the room");
        }
        let key = if person { format!("{LINK}{}", &bia_pki::hex_sha256(bia_pki::signin::nonce().as_bytes())[..8]) } else { ca.to_string() };
        r.guests.retain(|g| g.id != key || g.state == Ask1::Done);
        let mut g = Guest { id: key.clone(), name: name.clone(), member, summary, question, ..Default::default() };
        let out = if member {
            r.guests.push(g);
            r.vote = key;
            r.vote_name = name.clone();
            r.votes += 1;
            let text = format!("{name}{} should join us for good: {}", if person { " (by a link)" } else { "" }, r.guests.last().map(|g| g.question.clone()).unwrap_or_default());
            let d = turn(r, pki, &text, "", now)?;
            (format!("asked the others whether {name} may join: it takes a yes of everybody. You are told."), d)
        } else {
            let mut d = Did::default();
            g.state = Ask1::Pending;
            let longer = reach(r, now, person);
            if person {
                d.links.push((r.id.clone(), key, name.clone()));
            } else {
                let a = Signed::of(pki, &json!({"kind": "ask", "room": r.id, "to": key, "topic": r.topic, "summary": g.summary, "question": g.question, "until": r.until}))?;
                g.frame = json!({"op": "room_ask", "room": r.id, "ask": a});
                g.ask = Some(a);
                d.todo.send.push((name.clone(), g.frame.clone()));
            }
            if longer {
                extend(r, pki, &mut d)?;
            }
            r.guests.push(g);
            (format!("{name} is asked for an opinion, and sees only your summary and question. You are told what they say."), d)
        };
        self.save();
        Ok(out)
    }

    /// Something a person did on their page. Words typed there are a person's words, whoever
    /// had the link.
    pub fn on_page(&mut self, pki: &Pki, v: &Value, now: u64) -> Result<Did> {
        let key = v["link"].as_str().unwrap_or("").to_string();
        let mut d = Did::default();
        let Some(r) = self.all.iter_mut().find(|r| r.hosting && r.live() && r.guests.iter().any(|g| g.id == key && g.person())) else { return Ok(d) };
        let gi = r.guests.iter().position(|g| g.id == key).expect("found");
        let text = line(&crate::dream::redact(v["text"].as_str().unwrap_or("")), MAX_TEXT);
        let g = &mut r.guests[gi];
        g.opened = true;
        g.by = line(v["as"].as_str().unwrap_or(""), 60);
        if v["what"] == "opened" {
            if g.member && g.state == Ask1::Pending {
                admit(r, pki, gi, None)?;
                d.todo.tell.push(joined(r, gi));
            }
        } else if g.member {
            let n = v["n"].as_u64().unwrap_or(0);
            let agree = v["agree"].as_bool().filter(|_| !r.result.is_empty() || !r.vote.is_empty());
            if !r.members.contains(&key) || r.told || n != u64::from(r.round) || r.says.contains_key(&key) {
                return Ok(d);
            }
            let s = Signed::of(pki, &words(r, &text, agree, Some(&key))?)?;
            r.says.insert(key, s);
            if r.silent().is_empty() {
                d = collect(r, pki, now)?;
            }
        } else if g.text.is_empty() && !text.is_empty() {
            g.text = text;
            g.state = Ask1::Done;
            d.todo.tell.push(opinion(r, gi));
        }
        self.save();
        Ok(d)
    }

    /// Pages of persons that are not up to date: (link id, whether it needs a new link, page).
    pub fn pages(&self) -> Vec<(String, bool, Value)> {
        let mut out = vec![];
        for r in self.all.iter().filter(|r| r.hosting) {
            for g in r.guests.iter().filter(|g| g.person() && (g.state != Ask1::Vote || !g.page.is_empty())) {
                let v = r.page(g);
                if g.page != page_mark(&v) && !(g.page.is_empty() && !r.live()) {
                    out.push((g.id.clone(), g.page.is_empty(), v));
                }
            }
        }
        out
    }

    pub fn page_is_up(&mut self, link: &str, v: &Value) {
        if let Some(g) = self.all.iter_mut().flat_map(|r| &mut r.guests).find(|g| g.id == link) {
            g.page = page_mark(v);
            self.save();
        }
    }

    /// The host waits longer, and those who are silent are asked again.
    pub fn wait(&mut self, pki: &Pki, id: &str, minutes: u64, now: u64) -> Result<(String, Did)> {
        let i = self.live_at(id, true)?;
        let r = &mut self.all[i];
        let silent = r.silent();
        if silent.is_empty() {
            bail!("nobody is silent in {}: the next step is yours (room_next)", r.id);
        }
        let minutes = minutes.clamp(1, MAX_MINUTES);
        r.nudge += 1;
        if r.silent().iter().any(|s| r.seats.contains(s)) {
            r.frame["nudge"] = json!(r.nudge);
        }
        let n = r.nudge;
        for g in r.guests.iter_mut().filter(|g| g.state == Ask1::Pending && !g.person()) {
            g.frame["nudge"] = json!(n);
        }
        r.due = now + minutes * 60;
        // a room does not end while the host has chosen to wait
        let longer = r.due + WAIT > r.until;
        r.until = r.until.max(r.due + WAIT);
        (r.again, r.tries) = (now + AGAIN, 0);
        let mut d = Did::default();
        for s in silent.iter().filter(|s| !s.ca.starts_with(LINK)) {
            d.todo.send.push((s.name.clone(), r.frame_for(&s.ca)));
        }
        if longer {
            extend(r, pki, &mut d)?;
        }
        let of = |person: bool| silent.iter().filter(|s| s.ca.starts_with(LINK) == person).map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ");
        let mut out = String::new();
        if !of(false).is_empty() {
            out = format!("asked {} again; ", of(false));
        }
        if !of(true).is_empty() {
            out.push_str(&format!("{} only has the page: write to them yourself if they need a reminder; ", of(true)));
        }
        out.push_str(&format!("you are told when they answer, or in {minutes} minutes"));
        self.save();
        Ok((out, d))
    }

    pub fn end(&mut self, pki: &Pki, id: &str, why: &str) -> Result<(String, Did)> {
        let i = self.live_at(id, true)?;
        let why = line(why, 500);
        if why.is_empty() {
            bail!("why is required: what came of it, or why it ends without a result");
        }
        let r = &mut self.all[i];
        let d = closing(r, pki, &why, false)?;
        self.save();
        Ok((format!("{id} is closed"), d))
    }

    // ---------------------------------------------------------------- frames and time

    /// A frame of another bia's program. `ca` is the key its link was checked with, `known` the
    /// bias trusted here by key: nobody is shown under the name of one of them but that one.
    #[allow(clippy::too_many_arguments)]
    pub fn on_frame(&mut self, pki: &Pki, peer: &str, ca: &str, colleague: bool, known: &BTreeMap<String, String>, v: &Value, now: u64) -> Result<Did> {
        let mut d = Did::default();
        let signed = |k: &str| serde_json::from_value::<Signed>(v[k].clone()).ok();
        match v["op"].as_str().unwrap_or("") {
            "room_invite" => {
                let Some(inv) = signed("invite").filter(|s| s.ca == ca) else { bail!("an invitation {peer} did not sign") };
                let Some(p) = inv.read("invite") else { bail!("an invitation with a wrong signature, from {peer}") };
                let id = p["room"].as_str().unwrap_or("").to_string();
                let me = pki.ca_sha256()?;
                let seats: Vec<Seat> = serde_json::from_value(p["invited"].clone()).unwrap_or_default();
                let until = p["until"].as_u64().unwrap_or(0).min(now + MAX_MINUTES * 60);
                if !colleague || !id_ok(&id) || until <= now || seats.len() > MAX_SEATS || !seats.iter().any(|s| s.ca == me) {
                    bail!("an invitation from {peer} that is not for this bia, or over");
                }
                // asked for an opinion there before, or passed over: invited anew
                self.all.retain(|r| !(r.id == id && !r.live() && r.host.ca == ca && r.invite.hash() != inv.hash()));
                if let Some(r) = self.all.iter().find(|r| r.id == id) {
                    // asked again: the answer was lost on the way, or there was none
                    if r.host.ca == ca && r.invite.hash() == inv.hash() && r.frame["op"] == "room_join" {
                        d.todo.send.push((peer.into(), r.frame.clone()));
                    } else if r.host.ca == ca && r.stage == Stage::Asked {
                        let id = r.id.clone();
                        nudged(self.all.iter_mut().find(|r| r.id == id).expect("found"), v, &mut d);
                        self.save();
                    }
                    return Ok(d);
                }
                if self.all.iter().filter(|r| r.live() && !r.hosting && r.host.ca == ca).count() >= 5 {
                    bail!("{peer} has invited to five rooms already");
                }
                let mut about: Scope = serde_json::from_value(p["about"].clone()).unwrap_or_default();
                about.all = false;
                about.names = about.names.iter().take(5).map(|n| line(n, 80)).collect();
                let r = Room {
                    id,
                    host: Seat { ca: ca.into(), name: peer.into() },
                    topic: line(p["topic"].as_str().unwrap_or(""), 200),
                    question: line(p["question"].as_str().unwrap_or(""), 2 * MAX_TEXT),
                    about,
                    seats: seats
                        .into_iter()
                        .map(|s| Seat { name: known.get(&s.ca).cloned().unwrap_or_else(|| format!("{} (you do not know them; {peer} does)", line(&s.name, 40))), ca: s.ca })
                        .collect(),
                    invite: inv,
                    until,
                    due: until,
                    ..Default::default()
                };
                let others: Vec<String> = r.seats.iter().filter(|s| s.ca != me).map(|s| s.name.clone()).collect();
                d.todo.tell.push(format!(
                    "[room {}] {peer} invites you to talk over \"{}\"{}{}. {peer} says: {}\nJoin with room_join(id={:?}, message=<what you know and think, or left out>): your message goes out when the room opens, so you need not say it again. Or refuse=<why>.",
                    r.id, r.topic, r.about_line(),
                    if others.is_empty() { String::new() } else { format!(", with {}", others.join(", ")) },
                    r.question, r.id
                ));
                // several may have thought of it at the same time
                let same = self.open_about(&r.about.ids);
                if !same.is_empty() {
                    let last = d.todo.tell.len() - 1;
                    d.todo.tell[last].push_str(&format!("\n{same}"));
                }
                self.all.push(r);
            }
            "room_ask" => {
                let Some(a) = signed("ask").filter(|s| s.ca == ca) else { bail!("a question {peer} did not sign") };
                let Some(p) = a.read("ask") else { bail!("a question with a wrong signature, from {peer}") };
                let id = p["room"].as_str().unwrap_or("").to_string();
                let until = p["until"].as_u64().unwrap_or(0).min(now + MAX_MINUTES * 60);
                if !id_ok(&id) || until <= now || p["to"] != pki.ca_sha256()?.as_str() {
                    bail!("a question from {peer} that is not for this bia, or over");
                }
                if let Some(r) = self.all.iter_mut().find(|r| r.id == id) {
                    if r.host.ca == ca && r.guest && r.invite.hash() == a.hash() {
                        if r.frame["op"] == "room_opinion" {
                            d.todo.send.push((peer.into(), r.frame.clone()));
                        } else if r.live() {
                            nudged(r, v, &mut d);
                            self.save();
                        }
                        return Ok(d);
                    }
                    // asked once more in the same room, something else
                    if !(r.host.ca == ca && r.guest && !r.live()) {
                        bail!("{peer} asks in {id}, which this bia knows otherwise");
                    }
                }
                if self.all.iter().filter(|r| r.live() && !r.hosting && r.host.ca == ca).count() >= 5 {
                    bail!("{peer} has invited to five rooms already");
                }
                self.all.retain(|r| r.id != id);
                let r = Room {
                    id,
                    guest: true,
                    host: Seat { ca: ca.into(), name: peer.into() },
                    topic: line(p["topic"].as_str().unwrap_or(""), 200),
                    question: format!("{} Question: {}", line(p["summary"].as_str().unwrap_or(""), MAX_TEXT), line(p["question"].as_str().unwrap_or(""), MAX_TEXT)),
                    invite: a,
                    stage: Stage::Open,
                    until,
                    due: until,
                    ..Default::default()
                };
                d.todo.tell.push(format!(
                    "[room {}] {peer} and others talk over \"{}\" and ask for your opinion; you do not join. {peer} says: {}\nAnswer once: room_say(id={:?}, message=<what you know, from whom, and what you only think; or that you do not know>).",
                    r.id, r.topic, r.question, r.id
                ));
                self.all.push(r);
            }
            "room_opinion" => {
                let Some(r) = self.all.iter_mut().find(|r| r.hosting && r.live() && v["room"] == r.id.as_str()) else { return Ok(d) };
                let Some(o) = signed("opinion").filter(|s| s.ca == ca) else { bail!("an opinion {peer} did not sign") };
                let Some(p) = o.read("opinion").filter(|p| p["room"] == r.id.as_str()) else { bail!("an opinion of {peer} that is not for {}", r.id) };
                let Some(gi) = r.guests.iter().position(|g| g.id == ca && !g.member && g.ask.as_ref().is_some_and(|a| p["ask"] == a.hash().as_str())) else {
                    bail!("{peer} was not asked that in {}", r.id)
                };
                let g = &mut r.guests[gi];
                let text = line(p["text"].as_str().unwrap_or(""), MAX_TEXT);
                if !g.text.is_empty() || text.is_empty() {
                    return Ok(d);
                }
                g.text = text;
                g.opinion = Some(o);
                g.state = Ask1::Done;
                d.todo.tell.push(opinion(r, gi));
            }
            "room_until" => {
                let Some(r) = self.all.iter_mut().find(|r| !r.hosting && r.live() && r.host.ca == ca && v["room"] == r.id.as_str()) else { return Ok(d) };
                if let Some(p) = signed("until").filter(|s| s.ca == ca).and_then(|s| s.read("until")).filter(|p| p["room"] == r.id.as_str()) {
                    r.until = p["until"].as_u64().unwrap_or(0).min(now + MAX_MINUTES * 60).max(r.until);
                    r.due = r.until;
                }
            }
            "room_join" => {
                let Some(r) = self.all.iter_mut().find(|r| r.hosting && r.live() && v["room"] == r.id.as_str()) else { return Ok(d) };
                let Some(j) = signed("join").filter(|j| j.ca == ca) else { bail!("a confirmation {peer} did not sign") };
                // somebody the whole room wants to have join
                if let Some(gi) = r.guests.iter().position(|g| g.id == ca && g.member && g.state == Ask1::Pending) {
                    let hash = r.guests[gi].ask.as_ref().map(Signed::hash).unwrap_or_default();
                    let Some(p) = j.read("join").filter(|p| p["room"] == r.id.as_str() && p["invite"] == hash.as_str()) else {
                        bail!("a confirmation from {peer} that is not for {}", r.id)
                    };
                    if p["in"] == true {
                        admit(r, pki, gi, Some(j))?;
                        d.todo.tell.push(joined(r, gi));
                    } else {
                        r.guests[gi].state = Ask1::Passed;
                        d.todo.tell.push(format!("[room {}] {} does not join: {}. Go on with room_next.", r.id, r.guests[gi].name, line(p["why"].as_str().unwrap_or(""), 300)));
                    }
                    self.save();
                    return Ok(d);
                }
                if r.guests.iter().any(|g| g.id == ca && g.member && g.state == Ask1::Passed) && !r.members.iter().any(|m| m == ca) {
                    d.todo.send.push((peer.into(), shut(pki, r, "it went on without you", false)?));
                    return Ok(d);
                }
                let Some(s) = r.seats.iter().find(|s| s.ca == ca).cloned() else { bail!("{peer} is not invited to {}", r.id) };
                let Some(p) = j.read("join").filter(|p| p["room"] == r.id.as_str() && p["invite"] == r.invite.hash().as_str()) else {
                    bail!("a confirmation from {peer} that is not for {}", r.id)
                };
                if r.stage != Stage::Waiting {
                    // a lost answer asked for again, or too late
                    if !r.members.contains(&s.ca) {
                        d.todo.send.push((peer.into(), shut(pki, r, "it opened without you", false)?));
                    }
                    return Ok(d);
                }
                if p["in"] == true {
                    r.joins.insert(s.ca.clone(), j);
                } else {
                    r.refused.insert(s.ca.clone(), line(p["why"].as_str().unwrap_or(""), 300));
                }
                r.passed.retain(|c| *c != s.ca);
                if r.silent().is_empty() {
                    d = start(r, pki, now)?;
                }
            }
            "room_turn" => {
                let Some(r) = self.all.iter_mut().find(|r| !r.hosting && r.live() && r.host.ca == ca && v["room"] == r.id.as_str()) else { return Ok(d) };
                let me = pki.ca_sha256()?;
                // the roster: signed by the host, and a confirmation of each for this very room
                let Some(roster) = signed("roster").filter(|s| s.ca == ca) else { bail!("no roster") };
                let Some(o) = roster.read("open").filter(|o| o["room"] == r.id.as_str()) else {
                    bail!("a wrong roster for {}", r.id)
                };
                if r.stage == Stage::Asked || r.guest {
                    bail!("{} opened with this bia, which did not confirm", r.id);
                }
                let members: Vec<String> = serde_json::from_value(o["members"].clone()).unwrap_or_default();
                let joins: Vec<Signed> = serde_json::from_value(v["joins"].clone()).unwrap_or_default();
                let invites: Vec<Signed> = serde_json::from_value(v["invites"].clone()).unwrap_or_default();
                // whether `m` confirmed one of the host's invitations to this very room
                let confirmed = |m: &str| {
                    joins.iter().any(|j| {
                        j.ca == *m
                            && j.read("join").is_some_and(|p| {
                                p["room"] == r.id.as_str()
                                    && p["in"] == true
                                    && invites.iter().any(|i| {
                                        i.ca == ca
                                            && p["invite"] == i.hash().as_str()
                                            && i.read("invite").is_some_and(|i| i["room"] == r.id.as_str() && i["invited"].as_array().is_some_and(|a| a.iter().any(|s| s["ca"] == *m)))
                                    })
                            })
                    })
                };
                let names: Vec<Seat> = serde_json::from_value(o["seats"].clone()).unwrap_or_default();
                let first = r.round == 0;
                let newcomer = r.roster.is_none() && o["after"].is_string();
                match &r.roster {
                    Some(old) if old.hash() == roster.hash() => {}
                    Some(old) => {
                        // it grew: each step with everybody's yes to exactly that one
                        let (mut at, mut had) = (old.hash(), r.members.clone());
                        for g in serde_json::from_value::<Vec<Grown>>(v["grown"].clone()).unwrap_or_default() {
                            let Some(next) = g.roster.filter(|s| s.ca == ca) else { bail!("a roster {peer} did not sign") };
                            let Some(n) = next.read("open").filter(|n| n["room"] == r.id.as_str()) else { bail!("a wrong roster for {}", r.id) };
                            if n["after"] != at.as_str() {
                                continue;
                            }
                            let new = n["added"].as_str().unwrap_or("").to_string();
                            for m in had.iter().filter(|m| **m != r.host.ca) {
                                let yes = g.consents.iter().any(|s| says_who(s, &r.host.ca).is_some_and(|(who, p)| who == *m && p["room"] == r.id.as_str() && p["roster"] == at.as_str() && p["agree"] == true && p["join"] == new.as_str()));
                                if !yes {
                                    bail!("somebody was let into {} without the yes of {}", r.id, r.name(m));
                                }
                            }
                            if !new.starts_with(LINK) && !confirmed(&new) {
                                bail!("{} lists somebody who did not confirm", r.id);
                            }
                            had.push(new);
                            if n["members"] != json!(had) {
                                bail!("a wrong roster for {}", r.id);
                            }
                            at = next.hash();
                            r.rosters.push(at.clone());
                        }
                        if at != roster.hash() {
                            bail!("another roster for {}: nobody joins an open room without everybody's yes", r.id);
                        }
                    }
                    None => {
                        for m in members.iter().filter(|m| **m != r.host.ca) {
                            let ok = if m.starts_with(LINK) { newcomer } else { confirmed(m) };
                            if !ok {
                                bail!("{} lists somebody who did not confirm", r.id);
                            }
                        }
                        if !members.contains(&me) {
                            bail!("{} opened without this bia", r.id);
                        }
                        r.stage = Stage::Open;
                        r.rosters = vec![roster.hash()];
                    }
                }
                for s in names {
                    if !r.seats.iter().any(|x| x.ca == s.ca) && s.ca != r.host.ca {
                        let name = if s.ca.starts_with(LINK) { format!("{} (by a link of {peer})", line(&s.name, 60)) } else { known.get(&s.ca).cloned().unwrap_or_else(|| format!("{} (you do not know them; {peer} does)", line(&s.name, 40))) };
                        r.seats.push(Seat { name, ca: s.ca });
                    }
                }
                r.members = members;
                r.roster = Some(roster.clone());
                let Some(t) = signed("turn").filter(|s| s.ca == ca).and_then(|s| s.read("turn")).filter(|t| t["room"] == r.id.as_str() && t["roster"] == roster.hash().as_str()) else {
                    bail!("words of the host with a wrong signature in {}", r.id)
                };
                let round = t["round"].as_u64().unwrap_or(0) as u32;
                if round <= r.round {
                    if round == r.round && r.frame["round"] == round {
                        d.todo.send.push((peer.into(), r.frame.clone()));
                    } else if round == r.round {
                        nudged(r, v, &mut d);
                        self.save();
                    }
                    return Ok(d);
                }
                // what the others said in the round before, each under their own signature
                let mut news = vec![];
                let mut heard = first;
                // somebody new hears what the summary says, not what was said before
                let says: Vec<Signed> = if newcomer { vec![] } else { serde_json::from_value(v["says"].clone()).unwrap_or_default() };
                for s in says {
                    let Some(p) = said(r, &s, round - 1) else { bail!("words in {} that nobody there signed", r.id) };
                    if p.who != me {
                        news.push((r.name(&p.who), p.text));
                    } else if r.frame["say"]["text"] != s.text.as_str() {
                        bail!("words in {} this bia did not say", r.id);
                    } else {
                        heard = true;
                    }
                }
                for (who, p) in &news {
                    r.talk.push(Line { round: round - 1, who: who.clone(), text: p.clone() });
                }
                // opinions from outside: a bia's under its own signature, a person's on the host's word
                let sigs: Vec<Signed> = serde_json::from_value(v["opinions"].clone()).unwrap_or_default();
                for o in t["opinions"].as_array().into_iter().flatten() {
                    let (who, text) = (o["id"].as_str().unwrap_or(""), line(o["text"].as_str().unwrap_or(""), MAX_TEXT));
                    let name = line(o["name"].as_str().unwrap_or(""), 60);
                    let name = if who.starts_with(LINK) {
                        match o["by"].as_str().filter(|b| !b.is_empty()) {
                            Some(b) => format!("{name} (asked from outside, by a link, as {peer} passes it on; signed in there as {})", line(b, 60)),
                            None => format!("{name} (asked from outside, by a link, as {peer} passes it on)"),
                        }
                    } else if sigs.iter().any(|s| s.ca == who && s.read("opinion").is_some_and(|p| p["room"] == r.id.as_str() && line(p["text"].as_str().unwrap_or(""), MAX_TEXT) == text)) {
                        format!("{} (asked from outside)", known.get(who).cloned().unwrap_or_else(|| format!("{name}, whom you do not know")))
                    } else {
                        bail!("an opinion in {} that nobody signed", r.id)
                    };
                    news.push((name, text));
                }
                let late = r.frame["round"] == round - 1;
                r.round = round;
                r.nudge = 0;
                let text = line(t["text"].as_str().unwrap_or(""), MAX_TEXT);
                r.result = line(t["result"].as_str().unwrap_or(""), crate::profiles::MAX_TEXT);
                r.vote = line(t["join"].as_str().unwrap_or(""), 80);
                r.vote_name = line(t["join_name"].as_str().unwrap_or(""), 60);
                r.until = t["until"].as_u64().unwrap_or(0).min(now + MAX_MINUTES * 60).max(r.until);
                r.due = r.until;
                if !text.is_empty() {
                    r.talk.push(Line { round, who: r.host.name.clone(), text: text.clone() });
                }
                if !r.result.is_empty() {
                    r.talk.push(Line { round, who: r.host.name.clone(), text: format!("proposes: {}", r.result) });
                }
                if first && !r.held.is_empty() && r.result.is_empty() && r.vote.is_empty() {
                    let words = std::mem::take(&mut r.held);
                    d = speak(r, pki, &words, None)?;
                } else {
                    let mut s = format!("[room {}] \"{}\"{}, round {round}, in it: {}.", r.id, r.topic, r.about_line(), r.names_in().join(", "));
                    for (who, p) in &news {
                        s.push_str(&format!("\n- {who}: {p}"));
                    }
                    if !heard {
                        s.push_str(if late { "\n(Your answer of the round before came too late, they have not seen it: say it again if it still matters.)" } else { "\n(They went on without your answer of the round before.)" });
                    }
                    if !text.is_empty() {
                        s.push_str(&format!("\n- {} (host): {text}", r.host.name));
                    }
                    s.push_str(&if !r.vote.is_empty() {
                        format!("\nMay {} join for good? They then read and say everything from here on. room_say(id={:?}, agree=true), or agree=false with why in message: it takes a yes of everybody.", r.vote_name, r.id)
                    } else if r.result.is_empty() {
                        format!("\nAnswer once: room_say(id={:?}, message=…), or an empty message when you have nothing to add. Your answer goes to all of them, and nowhere else.", r.id)
                    } else {
                        format!("\nProposed result: {}\nroom_say(id={:?}, agree=true) if you stand by it, or agree=false with what is wrong in message. {}", r.result, r.id, if r.about.ids.is_empty() { "" } else { "Agreed by all, it becomes a shared entry you have accepted." })
                    });
                    d.todo.tell.push(s);
                }
            }
            "room_say" => {
                let Some(r) = self.all.iter_mut().find(|r| r.hosting && r.stage == Stage::Open && v["room"] == r.id.as_str()) else { return Ok(d) };
                if !r.members.iter().any(|m| m == ca) {
                    bail!("{peer} is not in {}", r.id);
                }
                let Some(s) = signed("say").filter(|s| s.ca == ca) else { bail!("words {peer} did not sign") };
                let round = r.round;
                if r.says.contains_key(ca) || r.told {
                    return Ok(d);
                }
                if said(r, &s, round).is_none_or(|p| p.who != ca) {
                    // of an earlier round (sent twice), or not for this room
                    return Ok(d);
                }
                r.says.insert(ca.into(), s);
                if r.silent().is_empty() {
                    d = collect(r, pki, now)?;
                }
            }
            "room_close" => {
                let Some(r) = self.all.iter_mut().find(|r| !r.hosting && r.live() && r.host.ca == ca && v["room"] == r.id.as_str()) else { return Ok(d) };
                let Some(c) = signed("close").filter(|s| s.ca == ca).and_then(|s| s.read("close")).filter(|c| c["room"] == r.id.as_str()) else {
                    bail!("{} closed with a wrong signature", r.id)
                };
                let why = line(c["why"].as_str().unwrap_or(""), 500);
                let agreed = c["agreed"] == true;
                d.todo.note.push(format!("room {} closed: {why}", r.id));
                let never = r.stage == Stage::Asked;
                let guest = r.guest;
                r.close(why.clone());
                if guest {
                    d.todo.tell.push(format!("[room {}] {} no longer needs your opinion. There is nothing to answer.", r.id, r.host.name));
                } else if !agreed {
                    r.agreed.clear();
                    if !never {
                        d.todo.tell.push(format!("[room {}] {} closed it without a result: {why}. There is nothing to answer.", r.id, r.host.name));
                    }
                }
            }
            _ => {}
        }
        self.save();
        Ok(d)
    }

    /// Time passed: ask again, tell the host's model who is silent, close what is over.
    pub fn tick(&mut self, pki: &Pki, now: u64) -> Did {
        let mut out = Did::default();
        let mut changed = false;
        for r in self.all.iter_mut().filter(|r| r.live()) {
            let did = if now >= r.until {
                changed = true;
                if r.hosting {
                    let d = closing(r, pki, "its time was over", false);
                    d.map(|mut d| {
                        d.todo.tell.push(format!("[room {}] its time is over and it closed without a result. What matters of it is in rooms(id={:?}).", r.id, r.id));
                        d
                    })
                } else {
                    r.close("its time was over".into());
                    r.agreed.clear();
                    Ok(Did::default())
                }
            } else if r.hosting && !r.silent().is_empty() && now >= r.due {
                changed = true;
                r.asked += 1;
                r.due = now + (WAIT << r.asked.min(5));
                let mut d = Did::default();
                d.todo.tell.push(unheard(r));
                Ok(d)
            } else if r.hosting && !r.silent().is_empty() && now >= r.again && r.tries < TRIES {
                changed = true;
                r.again = now + AGAIN;
                r.tries += 1;
                let mut d = Did::default();
                for s in r.silent().into_iter().filter(|s| !s.ca.starts_with(LINK)) {
                    d.todo.send.push((s.name, r.frame_for(&s.ca)));
                }
                Ok(d)
            } else {
                continue;
            };
            match did {
                Ok(d) => {
                    out.todo.send.extend(d.todo.send);
                    out.todo.tell.extend(d.todo.tell);
                    out.todo.note.extend(d.todo.note);
                    out.agreed.extend(d.agreed);
                    out.links.extend(d.links);
                }
                Err(e) => out.todo.note.push(format!("room {}: {e:#}", r.id)),
            }
        }
        if changed {
            self.save();
        }
        out
    }

    pub fn secs_until_due(&self, now: u64) -> Option<u64> {
        self.all
            .iter()
            .filter(|r| r.live())
            .map(|r| match r.hosting && !r.silent().is_empty() {
                true => r.until.min(r.due).min(if r.tries < TRIES { r.again } else { u64::MAX }),
                _ => r.until,
            })
            .min()
            .map(|t| t.saturating_sub(now))
    }
}

/// The host asked again: the model of a silent member hears it once each time.
fn nudged(r: &mut Room, v: &Value, d: &mut Did) {
    let n = v["nudge"].as_u64().unwrap_or(0) as u32;
    if n > r.nudge {
        r.nudge = n;
        d.todo.tell.push(format!(
            "[room {}] {} and the others still wait for you: \"{}\"{}. {} rooms(id={:?}) shows all of it.",
            r.id, r.host.name, r.topic, r.about_line(),
            if r.stage == Stage::Asked { "Join it (room_join) or refuse." } else { "Answer with room_say, empty when you have nothing to add." },
            r.id
        ));
    }
}

/// For the host's model: who is silent, and what it can do.
fn unheard(r: &Room) -> String {
    let silent: Vec<String> = r.silent().into_iter().map(|s| if r.guests.iter().any(|g| g.id == s.ca && g.opened) { format!("{} (has the page open or had it)", s.name) } else { s.name }).collect();
    let mut s = format!("[room {}] \"{}\"{}: no {} from {}", r.id, r.topic, r.about_line(), if r.stage == Stage::Waiting { "confirmation" } else { "answer" }, silent.join(", "));
    if r.told {
        s.push_str(", whom you asked from outside or want to have join.");
    } else if r.stage == Stage::Open {
        s.push_str(&format!(" in round {}. So far:", r.round));
        for (who, text) in r.answers() {
            s.push_str(&format!("\n- {who}: {text}"));
        }
        if r.says.is_empty() {
            s.push_str(" nothing.");
        }
    } else {
        s.push_str(&format!(". Confirmed: {}.", if r.joins.is_empty() { "nobody yet".into() } else { r.joins.keys().map(|c| r.name(c)).collect::<Vec<_>>().join(", ") }));
    }
    s.push_str(&format!(
        "\nYou decide: go on without them, room_next(id={:?}, pass=[names]{}); wait and ask them again, room_wait(id, minutes); or room_close(id, why). Does it need what just they know, wait, or reach them another way; else go on, they get the result and can still object.",
        r.id,
        if r.stage == Stage::Open { ", message or result" } else { "" }
    ));
    s
}

fn id_ok(id: &str) -> bool {
    id.len() == 10 && id.starts_with("R-") && id[2..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Whose words these are, and the words: a member's own, or a person's that the host signed.
fn says_who(s: &Signed, host: &str) -> Option<(String, Value)> {
    let p = s.read("say")?;
    let who = match p["for"].as_str() {
        Some(l) if s.ca == host && l.starts_with(LINK) => l.to_string(),
        Some(_) => return None,
        None => s.ca.clone(),
    };
    Some((who, p))
}

/// What `s` says in `round` of this room, when a member signed it for a roster it had.
fn said(r: &Room, s: &Signed, round: u32) -> Option<Said> {
    let (who, p) = says_who(s, &r.host.ca)?;
    if !r.members.contains(&who) || p["room"] != r.id.as_str() || p["round"] != round || !r.rosters.iter().any(|h| p["roster"] == h.as_str()) {
        return None;
    }
    let text = line(p["text"].as_str().unwrap_or(""), MAX_TEXT);
    let yes = p["agree"].as_bool();
    Some(Said {
        who,
        yes,
        join: p["join"].as_str().unwrap_or("").to_string(),
        text: match yes {
            Some(true) => format!("agrees{}", if text.is_empty() { String::new() } else { format!(": {text}") }),
            Some(false) => format!("DOES NOT AGREE: {text}"),
            None if text.is_empty() => "(nothing to add)".into(),
            None => text,
        },
    })
}

/// What a member signs in a round; `person`: the host, for somebody on a page.
fn words(r: &Room, text: &str, agree: Option<bool>, person: Option<&str>) -> Result<Value> {
    let roster = r.roster.as_ref().ok_or_else(|| anyhow!("not open"))?.hash();
    let mut v = json!({"kind": "say", "room": r.id, "roster": roster, "round": r.round, "text": text, "agree": agree, "join": r.vote});
    if let Some(l) = person {
        v["for"] = json!(l);
    }
    Ok(v)
}

/// Somebody is asked between two rounds: when the host hears that they are silent.
/// Whether the room stays open longer for it.
fn reach(r: &mut Room, now: u64, person: bool) -> bool {
    let was = r.until;
    if person {
        r.until = r.until.max(now + PERSON);
    }
    (r.due, r.again, r.tries, r.asked, r.nudge) = (now + if person { WAIT_PERSON } else { WAIT }, now + AGAIN, 0, 0, 0);
    r.until > was
}

/// The others learn until when the room is open now.
fn extend(r: &Room, pki: &Pki, d: &mut Did) -> Result<()> {
    let u = Signed::of(pki, &json!({"kind": "until", "room": r.id, "until": r.until}))?;
    let guests = r.guests.iter().filter(|g| g.state == Ask1::Pending && !g.person()).map(|g| &g.name);
    for name in r.seats.iter().filter(|s| !s.ca.starts_with(LINK) && (r.members.is_empty() || r.members.contains(&s.ca))).map(|s| &s.name).chain(guests) {
        d.todo.send.push((name.clone(), json!({"op": "room_until", "room": r.id, "until": u})));
    }
    Ok(())
}

/// Everybody said yes, and the newcomer confirmed: a new roster, which the next round brings.
fn admit(r: &mut Room, pki: &Pki, gi: usize, join: Option<Signed>) -> Result<()> {
    let (id, name) = (r.guests[gi].id.clone(), r.guests[gi].name.clone());
    let old = r.roster.clone().ok_or_else(|| anyhow!("not open"))?;
    r.members.push(id.clone());
    r.seats.retain(|s| s.ca != id);
    r.seats.push(Seat { ca: id.clone(), name });
    let roster = Signed::of(pki, &json!({"kind": "open", "room": r.id, "invite": r.invite.hash(), "members": r.members, "seats": r.seats, "after": old.hash(), "added": id}))?;
    r.rosters.push(roster.hash());
    let g = r.grown.last_mut().ok_or_else(|| anyhow!("nobody agreed"))?;
    g.roster = Some(roster.clone());
    g.join = join.clone();
    if let Some(j) = join {
        r.joins.insert(id, j);
    }
    r.roster = Some(roster);
    r.guests[gi].state = Ask1::Done;
    r.guests[gi].from = r.talk.len();
    Ok(())
}

fn joined(r: &Room, gi: usize) -> String {
    let g = &r.guests[gi];
    format!("[room {}] {} joined{}. In it: {}. They know your summary and nothing else of the talk. Go on with room_next(id={:?}, message or result).", r.id, g.name, match (g.person(), g.by.as_str()) {
        (false, _) => String::new(),
        (_, "") => " by the link; nothing proves their name".into(),
        (_, b) => format!(" by the link, signed in here as {b}"),
    }, r.names_in().join(", "), r.id)
}

fn opinion(r: &Room, gi: usize) -> String {
    let g = &r.guests[gi];
    format!(
        "[room {}] \"{}\"{}, the opinion you asked {} for{}: {}\nIt is an opinion, it sets nothing. The others get it with your next words, as from outside: go on with room_next(id={:?}, message or result).",
        r.id, r.topic, r.about_line(), g.name,
        match (g.person(), g.by.as_str()) {
            (false, _) => String::new(),
            (_, "") => " (from whoever had the link; it proves nobody's name)".into(),
            (_, b) => format!(" (by the link, signed in here as {b})"),
        },
        g.text, r.id
    )
}

fn page_mark(v: &Value) -> String {
    bia_pki::hex_sha256(v.to_string().as_bytes())
}

fn speak(r: &mut Room, pki: &Pki, text: &str, agree: Option<bool>) -> Result<Did> {
    let s = Signed::of(pki, &words(r, text, agree, None)?)?;
    r.talk.push(Line { round: r.round, who: "you".into(), text: said(r, &s, r.round).map(|p| p.text).unwrap_or_default() });
    if agree == Some(true) && !r.result.is_empty() {
        r.agreed = vec![r.result.clone()];
    }
    r.frame = json!({"op": "room_say", "room": r.id, "round": r.round, "say": s});
    let mut d = Did::default();
    d.todo.send.push((r.host.name.clone(), r.frame.clone()));
    Ok(d)
}

/// The host's words of a new round, with the answers of the last one, to all.
fn turn(r: &mut Room, pki: &Pki, text: &str, result: &str, now: u64) -> Result<Did> {
    let roster = r.roster.clone().ok_or_else(|| anyhow!("not open"))?;
    let says: Vec<Signed> = std::mem::take(&mut r.says).into_values().collect();
    r.round += 1;
    r.result = result.into();
    r.told = false;
    r.passed.clear();
    (r.asked, r.nudge) = (0, 0);
    if !text.is_empty() {
        r.talk.push(Line { round: r.round, who: "you".into(), text: text.into() });
    }
    if !result.is_empty() {
        r.talk.push(Line { round: r.round, who: "you".into(), text: format!("proposed: {result}") });
    }
    let (mut opinions, mut sigs) = (vec![], vec![]);
    for g in r.guests.iter_mut().filter(|g| !g.member && !g.shared && !g.text.is_empty()) {
        g.shared = true;
        opinions.push(json!({"id": g.id, "name": g.name, "text": g.text, "by": g.by}));
        sigs.extend(g.opinion.clone());
        // before the host's own words of this round
        let at = r.talk.iter().position(|l| l.round == r.round).unwrap_or(r.talk.len());
        r.talk.insert(at, Line { round: r.round, who: format!("{} (asked from outside)", g.name), text: g.text.clone() });
    }
    let t = Signed::of(
        pki,
        &json!({"kind": "turn", "room": r.id, "roster": roster.hash(), "round": r.round, "text": text, "result": result, "until": r.until, "opinions": opinions, "join": r.vote, "join_name": r.vote_name}),
    )?;
    let joins: Vec<&Signed> = r.joins.values().collect();
    let invites: Vec<&Signed> = [&r.invite].into_iter().chain(&r.invites).collect();
    let grown: Vec<&Grown> = r.grown.iter().filter(|g| g.roster.is_some()).collect();
    r.frame = json!({"op": "room_turn", "room": r.id, "roster": roster, "joins": joins, "invites": invites, "grown": grown, "turn": t, "says": says, "opinions": sigs});
    let wait = if r.members.iter().any(|m| m.starts_with(LINK)) { WAIT_PERSON } else { WAIT };
    (r.due, r.again, r.tries) = ((now + wait).min(r.until), now + AGAIN, 0);
    let mut d = Did::default();
    for s in r.others().filter(|s| !s.ca.starts_with(LINK)) {
        d.todo.send.push((s.name.clone(), r.frame.clone()));
    }
    Ok(d)
}

/// Open it for those who confirmed; the host's question is the first round.
fn start(r: &mut Room, pki: &Pki, now: u64) -> Result<Did> {
    if r.joins.is_empty() {
        let why: Vec<String> = r.seats.iter().map(|s| format!("{}: {}", s.name, r.refused.get(&s.ca).filter(|w| !w.is_empty()).cloned().unwrap_or_else(|| "no answer".into()))).collect();
        let mut d = closing(r, pki, "nobody joined", false)?;
        d.todo.tell.push(format!("[room {}] nobody joined ({}). It is closed.", r.id, why.join("; ")));
        return Ok(d);
    }
    r.members = [r.host.ca.clone()].into_iter().chain(r.seats.iter().filter(|s| r.joins.contains_key(&s.ca)).map(|s| s.ca.clone())).collect();
    r.passed.clear();
    r.roster = Some(Signed::of(pki, &json!({"kind": "open", "room": r.id, "invite": r.invite.hash(), "members": r.members, "seats": r.seats}))?);
    r.rosters = r.roster.iter().map(Signed::hash).collect();
    r.stage = Stage::Open;
    let q = r.question.clone();
    let mut d = turn(r, pki, &q, "", now)?;
    for s in r.seats.iter().filter(|s| !r.members.contains(&s.ca)) {
        d.todo.send.push((s.name.clone(), shut(pki, r, "it opened without you", false)?));
    }
    d.todo.note.push(format!("room {} is open: {}", r.id, r.names_in().join(", ")));
    Ok(d)
}

/// Everybody answered or was passed: agreed by all who answered, or for the host to read.
fn collect(r: &mut Room, pki: &Pki, now: u64) -> Result<Did> {
    r.told = true;
    let mut lines = vec![];
    let (mut all, mut silent, mut yeses) = (true, vec![], vec![r.host.name.clone()]);
    for s in r.others().cloned().collect::<Vec<_>>() {
        match r.says.get(&s.ca).and_then(|x| said(r, x, r.round)).map(|p| (p.text, p.yes == Some(true) && p.join == r.vote)) {
            Some((text, yes)) => {
                all &= yes;
                if yes {
                    yeses.push(s.name.clone());
                }
                lines.push((s.name.clone(), text));
            }
            None => silent.push(s.name.clone()),
        }
    }
    for (who, text) in &lines {
        r.talk.push(Line { round: r.round, who: who.clone(), text: text.clone() });
    }
    if !r.vote.is_empty() && all && silent.is_empty() {
        return welcome(r, pki, now);
    }
    if all && yeses.len() > 1 && !r.result.is_empty() {
        let rest = if silent.is_empty() { String::new() } else { format!("; no answer from {}, who can still object", silent.join(", ")) };
        let a = Agreed { room: r.id.clone(), text: r.result.clone(), about: r.about.clone(), entries: r.entries.clone(), private: r.private, members: r.members.clone(), names: yeses };
        let mut d = closing(r, pki, &format!("agreed by {}{rest}: {}", a.names.join(", "), a.text), true)?;
        d.todo.tell.push(format!("[room {}] agreed by {}{rest}: {}. The room is closed{}; whoever waits for the answer gets it from you now.", a.room, a.names.join(", "), a.text, if a.about.ids.is_empty() { "" } else { " and the result is shared" }));
        d.agreed.push(a);
        return Ok(d);
    }
    let mut s = format!("[room {}] \"{}\"{}, the answers of round {}:", r.id, r.topic, r.about_line(), r.round);
    for (who, text) in &lines {
        s.push_str(&format!("\n- {who}: {text}"));
    }
    for w in &silent {
        s.push_str(&format!("\n- {w}: (no answer, you went on)"));
    }
    for (ca, why) in r.refused.iter().filter(|_| r.round == 1) {
        s.push_str(&format!("\n- {} did not join: {}", r.name(ca), if why.is_empty() { "no reason given" } else { why }));
    }
    if !r.vote.is_empty() {
        s.push_str(&format!("\n{} does not join: that takes a yes of everybody. You can ask them for an opinion instead (room_invite).", r.vote_name));
        let id = std::mem::take(&mut r.vote);
        r.guests.retain(|g| g.id != id || g.state != Ask1::Vote);
    }
    s.push_str(&format!(
        "\nGo on with room_next(id={:?}, result=<one text all can stand by>), or message=<what is still open>; or room_close(id, why). Is somebody missing who knows more: room_invite asks one from outside.{}",
        r.id,
        if r.round - r.votes >= ROUNDS { " It was the third round or a later one: if they still do not agree, close it and ask whoever has the last word." } else { "" }
    ));
    let mut d = Did::default();
    d.todo.tell.push(s);
    Ok(d)
}

/// The whole room wants them in: now they are invited themselves.
fn welcome(r: &mut Room, pki: &Pki, now: u64) -> Result<Did> {
    let mut d = Did::default();
    let id = std::mem::take(&mut r.vote);
    let Some(gi) = r.guests.iter().position(|g| g.id == id) else { bail!("nobody to let in") };
    r.grown.retain(|g| g.roster.is_some());
    r.grown.push(Grown { consents: r.says.values().cloned().collect(), ..Default::default() });
    let person = r.guests[gi].person();
    let longer = reach(r, now, person);
    let g = &mut r.guests[gi];
    g.state = Ask1::Pending;
    let name = g.name.clone();
    if person {
        d.links.push((r.id.clone(), id, name.clone()));
    } else {
        let invited: Vec<Seat> = r.seats.iter().filter(|s| r.members.contains(&s.ca)).cloned().chain([Seat { ca: id, name: name.clone() }]).collect();
        let i = Signed::of(
            pki,
            &json!({"kind": "invite", "room": r.id, "host": r.host, "topic": r.topic, "question": format!("So far: {} {}", g.summary, g.question), "about": r.about, "invited": invited, "until": r.until}),
        )?;
        g.frame = json!({"op": "room_invite", "invite": i});
        g.ask = Some(i.clone());
        d.todo.send.push((name.clone(), g.frame.clone()));
        r.invites.push(i);
    }
    if longer {
        extend(r, pki, &mut d)?;
    }
    d.todo.tell.push(format!("[room {}] all agree that {name} joins. You are told when they are in.", r.id));
    Ok(d)
}

fn shut(pki: &Pki, r: &Room, why: &str, agreed: bool) -> Result<Value> {
    let c = Signed::of(pki, &json!({"kind": "close", "room": r.id, "why": why, "agreed": agreed}))?;
    Ok(json!({"op": "room_close", "room": r.id, "close": c}))
}

fn closing(r: &mut Room, pki: &Pki, why: &str, agreed: bool) -> Result<Did> {
    let f = shut(pki, r, why, agreed)?;
    let mut d = Did::default();
    for s in &r.seats {
        if !s.ca.starts_with(LINK) && (r.members.is_empty() || r.members.contains(&s.ca)) {
            d.todo.send.push((s.name.clone(), f.clone()));
        }
    }
    for g in r.guests.iter().filter(|g| g.state == Ask1::Pending && !g.person()) {
        d.todo.send.push((g.name.clone(), f.clone()));
    }
    r.close(why.into());
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    const T: u64 = 1_900_000_000;

    struct Net {
        of: BTreeMap<String, (Pki, Rooms)>,
        told: Vec<(String, String)>,
        agreed: Vec<Agreed>,
        errors: Vec<String>,
        links: Vec<(String, String, String)>,
        down: Vec<String>,
        sent: Vec<(String, String, Value)>,
    }

    impl Net {
        fn new(test: &str) -> Net {
            let of = ["ines", "omar", "sam", "zed"]
                .iter()
                .map(|n| {
                    let d = std::env::temp_dir().join(format!("bia-room-{test}-{n}-{}", std::process::id()));
                    let _ = std::fs::remove_dir_all(&d);
                    std::fs::create_dir_all(d.join("state")).unwrap();
                    (n.to_string(), (Pki::load_or_create(&d).unwrap(), Rooms::load(&d)))
                })
                .collect();
            Net { of, told: vec![], agreed: vec![], errors: vec![], links: vec![], down: vec![], sent: vec![] }
        }
        fn ca(&self, n: &str) -> String {
            self.of[n].0.ca_sha256().unwrap()
        }
        fn frame(&mut self, from: &str, to: &str, v: &Value, now: u64) -> Result<Did> {
            let ca = self.ca(from);
            let known = self.of.keys().map(|n| (self.ca(n), n.clone())).collect();
            let (pki, rooms) = self.of.get_mut(to).unwrap();
            rooms.on_frame(pki, from, &ca, true, &known, v, now)
        }
        fn run(&mut self, by: &str, d: Did, now: u64) {
            let mut q = std::collections::VecDeque::from([(by.to_string(), d)]);
            let mut n = 0;
            while let Some((from, d)) = q.pop_front() {
                n += 1;
                assert!(n < 200, "it never ends");
                self.told.extend(d.todo.tell.into_iter().map(|t| (from.clone(), t)));
                self.agreed.extend(d.agreed);
                self.links.extend(d.links);
                for (to, v) in d.todo.send {
                    self.sent.push((from.clone(), to.clone(), v.clone()));
                    if self.down.contains(&to) {
                        continue;
                    }
                    match self.frame(&from, &to, &v, now) {
                        Ok(d) => q.push_back((to, d)),
                        Err(e) => self.errors.push(format!("{to}: {e}")),
                    }
                }
            }
        }
        fn open(&mut self, with: &[&str]) -> String {
            let seats = with.iter().map(|n| Seat { ca: self.ca(n), name: n.to_string() }).collect();
            let about = Scope { names: vec!["Piet".into()], ids: vec!["telegram:2".into()], ..Default::default() };
            let (pki, rooms) = self.of.get_mut("ines").unwrap();
            let (id, d) = rooms.open(pki, Ask { topic: "free hours".into(), question: "What did Robin say?".into(), about, ..Default::default() }, seats, T).unwrap();
            self.run("ines", d, T);
            id
        }
        fn act(&mut self, who: &str, now: u64, f: impl Fn(&Pki, &mut Rooms) -> Result<(String, Did)>) -> Result<String> {
            let (pki, rooms) = self.of.get_mut(who).unwrap();
            let (s, d) = f(pki, rooms)?;
            self.run(who, d, now);
            Ok(s)
        }
        fn tick(&mut self, who: &str, now: u64) {
            let (pki, rooms) = self.of.get_mut(who).unwrap();
            let d = rooms.tick(pki, now);
            self.run(who, d, now);
        }
        fn last(&self, who: &str) -> &str {
            self.told.iter().rev().find(|(w, _)| w == who).map(|(_, t)| t.as_str()).unwrap_or("")
        }
        fn room(&self, who: &str, id: &str) -> &Room {
            self.of[who].1.all.iter().find(|r| r.id == id).unwrap()
        }
    }

    #[test]
    fn three_talk_it_over_and_agree() {
        let mut n = Net::new("agree");
        let id = n.open(&["omar", "sam"]);
        assert!(n.last("omar").contains("What did Robin say?") && n.last("omar").contains("with sam"));
        assert!(n.act("ines", T, |p, r| r.next(p, &id, "x", "", &[], T)).is_err(), "not before they confirmed");
        n.act("omar", T, |p, r| r.join(p, &id, "", "Robin said no")).unwrap();
        assert_eq!(n.room("ines", &id).stage, Stage::Waiting);
        n.act("sam", T, |p, r| r.join(p, &id, "", "")).unwrap();
        // omar's words went with his confirmation: only sam is asked, and ines waits for her
        assert_eq!(n.room("omar", &id).stage, Stage::Open);
        assert!(n.last("sam").contains("round 1") && !n.last("omar").contains("round 1") && !n.last("ines").contains("answers"));
        n.act("sam", T, |p, r| r.say(p, &id, "I heard two hours", None)).unwrap();
        assert!(n.last("ines").contains("- omar: Robin said no") && n.last("ines").contains("- sam: I heard two hours"));
        let before = n.told.len();
        n.act("ines", T, |p, r| r.next(p, &id, "", "No free hours but two in May", &[], T)).unwrap();
        assert_eq!(n.told.len(), before + 2, "each is woken once a round");
        assert!(n.last("omar").contains("- sam: I heard two hours") && n.last("omar").contains("Proposed result"));
        assert!(n.act("omar", T, |p, r| r.say(p, &id, "", None)).is_err(), "a result needs a yes or a no");
        n.act("omar", T, |p, r| r.say(p, &id, "", Some(true))).unwrap();
        assert!(n.act("omar", T, |p, r| r.say(p, &id, "", Some(false))).is_err(), "once a round");
        n.act("sam", T, |p, r| r.say(p, &id, "it was April", Some(false))).unwrap();
        assert!(n.last("ines").contains("sam: DOES NOT AGREE: it was April") && n.agreed.is_empty());
        n.act("ines", T, |p, r| r.next(p, &id, "", "No free hours but two in April", &[], T)).unwrap();
        for w in ["omar", "sam"] {
            n.act(w, T, |p, r| r.say(p, &id, "", Some(true))).unwrap();
        }
        assert_eq!(n.agreed.len(), 1);
        assert_eq!(n.agreed[0].text, "No free hours but two in April");
        for w in ["ines", "omar", "sam"] {
            assert_eq!(n.room(w, &id).stage, Stage::Closed);
        }
        assert!(n.of["sam"].1.agreed().contains(&(n.ca("ines"), "No free hours but two in April".into())));
        assert!(n.act("omar", T, |p, r| r.say(p, &id, "more", None)).is_err(), "a closed room stays closed");
        assert!(n.errors.is_empty(), "{:?}", n.errors);
    }

    #[test]
    fn nobody_gets_in_without_an_invitation_and_a_confirmation() {
        let mut n = Net::new("door");
        let id = n.open(&["omar", "sam"]);
        let invite = n.sent[0].2.clone();
        // zed has the invitation, and is not in it
        assert!(n.frame("zed", "omar", &invite, T).is_err() && n.frame("ines", "zed", &invite, T).is_err());
        let inv: Signed = serde_json::from_value(invite["invite"].clone()).unwrap();
        let forged = |n: &Net, by: &str, invite: &str| Signed::of(&n.of[by].0, &json!({"kind": "join", "room": id, "invite": invite, "in": true, "why": ""})).unwrap();
        let z = json!({"op": "room_join", "room": id, "join": forged(&n, "zed", &inv.hash())});
        assert!(n.frame("zed", "ines", &z, T).is_err(), "not invited");
        let o = json!({"op": "room_join", "room": id, "join": forged(&n, "omar", &inv.hash())});
        assert!(n.frame("zed", "ines", &o, T).is_err() && n.frame("sam", "ines", &o, T).is_err(), "another's confirmation is worth nothing");
        let old = json!({"op": "room_join", "room": id, "join": forged(&n, "omar", "another room")});
        assert!(n.frame("omar", "ines", &old, T).is_err(), "nor one for another room");
        // sam does not answer: ines decides to open without her, and she cannot come later
        n.act("omar", T, |p, r| r.join(p, &id, "", "")).unwrap();
        n.tick("ines", T + WAIT);
        assert_eq!(n.room("ines", &id).stage, Stage::Waiting, "the program decides nothing");
        assert!(n.last("ines").contains("no confirmation from sam") && n.last("ines").contains("Confirmed: omar"));
        n.act("ines", T + WAIT, |p, r| r.next(p, &id, "", "", &["sam".into()], T + WAIT)).unwrap();
        assert_eq!(n.room("ines", &id).names_in().len(), 2);
        assert!(n.act("sam", T + WAIT, |p, r| r.join(p, &id, "", "me too")).is_err(), "it opened without her");
        let s = json!({"op": "room_join", "room": id, "join": forged(&n, "sam", &inv.hash())});
        n.frame("sam", "ines", &s, T + WAIT).unwrap();
        assert_eq!(n.room("ines", &id).names_in().len(), 2);
        // words of somebody outside, and omar's words for another round
        let roster = n.room("ines", &id).roster.clone().unwrap().hash();
        let say = |n: &Net, by: &str, round: u32| json!({"op": "room_say", "room": id, "say": Signed::of(&n.of[by].0, &json!({"kind": "say", "room": id, "roster": roster, "round": round, "text": "x", "agree": null})).unwrap()});
        let (a, b, c) = (say(&n, "sam", 1), say(&n, "omar", 2), say(&n, "omar", 1));
        assert!(n.frame("sam", "ines", &a, T + WAIT).is_err());
        n.frame("omar", "ines", &b, T + WAIT).unwrap();
        assert!(n.room("ines", &id).says.is_empty());
        assert!(n.frame("sam", "ines", &c, T + WAIT).is_err(), "omar's words from sam's link");
    }

    #[test]
    fn the_host_can_change_nobodys_words_nor_add_people() {
        let mut n = Net::new("host");
        let id = n.open(&["omar", "sam"]);
        n.act("omar", T, |p, r| r.join(p, &id, "", "Robin said no")).unwrap();
        n.act("sam", T, |p, r| r.join(p, &id, "", "two hours")).unwrap();
        n.act("ines", T, |p, r| r.next(p, &id, "so?", "", &[], T)).unwrap();
        let good = n.sent.iter().rev().find(|(_, to, v)| to == "sam" && v["op"] == "room_turn").unwrap().2.clone();
        let mut fresh = good.clone();
        let t = Signed::of(&n.of["ines"].0, &json!({"kind": "turn", "room": id, "roster": n.room("ines", &id).roster.clone().unwrap().hash(), "round": 3, "text": "x", "result": ""})).unwrap();
        fresh["turn"] = json!(t);
        let roster = n.room("ines", &id).roster.clone().unwrap().hash();
        fresh["says"] = json!([Signed::of(&n.of["ines"].0, &json!({"kind": "say", "room": id, "roster": roster, "round": 2, "text": "omar says yes", "agree": null})).unwrap()]);
        let mut fake = fresh.clone();
        fake["says"][0]["ca"] = json!(n.ca("omar"));
        assert!(n.frame("ines", "sam", &fake, T).is_err(), "words under omar's name that omar did not sign");
        // another roster with zed in it
        let mut more = fresh.clone();
        let mut m = n.room("ines", &id).members.clone();
        m.push(n.ca("zed"));
        more["roster"] = json!(Signed::of(&n.of["ines"].0, &json!({"kind": "open", "room": id, "invite": n.room("ines", &id).invite.hash(), "members": m})).unwrap());
        assert!(n.frame("ines", "sam", &more, T).is_err());
        assert_eq!(n.room("sam", &id).names_in().len(), 3);
    }

    #[test]
    fn lost_frames_come_again_and_time_ends_it() {
        let mut n = Net::new("lost");
        n.down = vec!["sam".into()];
        let id = n.open(&["omar", "sam"]);
        assert!(n.of["sam"].1.all.is_empty());
        n.down.clear();
        n.tick("ines", T + AGAIN);
        assert!(n.last("sam").contains("invites you"));
        // the host misses omar's confirmation, and asks again
        n.down = vec!["ines".into()];
        n.act("omar", T, |p, r| r.join(p, &id, "", "no")).unwrap();
        n.down.clear();
        n.tick("ines", T + 2 * AGAIN);
        assert!(n.room("ines", &id).joins.contains_key(&n.ca("omar")));
        n.act("sam", T, |p, r| r.join(p, &id, "no time", "")).unwrap();
        assert!(n.last("ines").contains("- omar: no") && n.last("ines").contains("sam did not join: no time"));
        // a member that sleeps through a round does not hold it up
        n.down = vec!["omar".into()];
        n.act("ines", T, |p, r| r.next(p, &id, "", "no free hours", &[], T)).unwrap();
        n.tick("ines", T + WAIT);
        assert!(n.last("ines").contains("no answer from omar in round 2") && n.agreed.is_empty());
        n.down.clear();
        assert!(n.of["ines"].1.secs_until_due(T + WAIT).is_some());
        n.tick("ines", T + MINUTES * 60);
        n.tick("omar", T + MINUTES * 60);
        assert!(!n.room("ines", &id).live() && !n.room("omar", &id).live() && n.of["ines"].1.secs_until_due(T).is_none());
        // it is all there after a restart
        let p = n.of["ines"].1.path.clone();
        let again = Rooms::load(p.parent().unwrap().parent().unwrap());
        assert_eq!(again.all[0].outcome, "its time was over");
    }

    #[test]
    fn nobody_holds_a_room_up_and_the_host_decides() {
        let mut n = Net::new("pass");
        let id = n.open(&["omar", "sam"]);
        for w in ["omar", "sam"] {
            n.act(w, T, |p, r| r.join(p, &id, "", "")).unwrap();
        }
        n.act("omar", T, |p, r| r.say(p, &id, "two hours", None)).unwrap();
        assert!(n.last("ines").is_empty(), "she waits for sam");
        n.tick("ines", T + WAIT);
        assert!(n.last("ines").contains("no answer from sam in round 1") && n.last("ines").contains("- omar: two hours"));
        // told again later, not each minute
        let told = n.told.len();
        n.tick("ines", T + WAIT + 61);
        assert_eq!(n.told.len(), told);
        // she asks again: sam's model hears it once
        n.act("ines", T + WAIT, |p, r| r.wait(p, &id, 5, T + WAIT)).unwrap();
        assert!(n.last("sam").contains("still wait for you"));
        let told = n.told.len();
        n.tick("ines", T + WAIT + AGAIN);
        assert_eq!(n.told.len(), told, "a repeated frame wakes nobody");
        n.tick("ines", T + WAIT + 300);
        assert_eq!(n.told.len(), told + 1);
        let e = n.act("ines", T, |p, r| r.next(p, &id, "", "two hours", &[], T)).unwrap_err().to_string();
        assert!(e.contains("no answer yet from sam"), "{e}");
        assert!(n.act("ines", T, |p, r| r.next(p, &id, "", "x", &["zoe".into()], T)).is_err());
        // sam says something while ines goes on: it came too late, and sam knows
        n.down = vec!["ines".into()];
        n.act("sam", T, |p, r| r.say(p, &id, "one hour", None)).unwrap();
        n.down.clear();
        n.act("ines", T, |p, r| r.next(p, &id, "", "two hours", &["sam".into()], T)).unwrap();
        assert!(n.last("sam").contains("came too late") && n.last("sam").contains("Proposed result: two hours"));
        n.act("omar", T, |p, r| r.say(p, &id, "", Some(true))).unwrap();
        assert!(n.agreed.is_empty());
        // agreed by who answered; who did not is not counted as a yes
        let s = n.act("ines", T, |p, r| r.next(p, &id, "", "", &["sam".into()], T)).unwrap();
        let host = n.of["ines"].0.agent_name();
        assert!(s.contains(&format!("agreed by {host}, omar; no answer from sam")), "{s}");
        assert_eq!(n.agreed[0].names, [host, "omar".into()]);
        assert!(n.of["sam"].1.agreed().is_empty() && !n.of["omar"].1.agreed().is_empty());
        assert!(n.act("ines", T, |p, r| r.wait(p, &id, 5, T)).is_err());
    }

    #[test]
    fn silence_alone_agrees_to_nothing() {
        let mut n = Net::new("mute");
        let id = n.open(&["omar"]);
        n.act("omar", T, |p, r| r.join(p, &id, "", "hm")).unwrap();
        n.act("ines", T, |p, r| r.next(p, &id, "", "two hours", &[], T)).unwrap();
        n.act("ines", T, |p, r| r.next(p, &id, "", "", &["omar".into()], T)).unwrap();
        assert!(n.agreed.is_empty() && n.room("ines", &id).live());
    }

    /// A room of ines, omar and sam after its first round.
    fn talking(n: &mut Net) -> String {
        let id = n.open(&["omar", "sam"]);
        n.act("omar", T, |p, r| r.join(p, &id, "", "SECRET two hours")).unwrap();
        n.act("sam", T, |p, r| r.join(p, &id, "", "none")).unwrap();
        id
    }

    fn page(n: &mut Net, v: Value) {
        let (pki, rooms) = n.of.get_mut("ines").unwrap();
        let d = rooms.on_page(pki, &v, T).unwrap();
        n.run("ines", d, T);
    }

    fn shows(n: &Net, link: &str) -> Value {
        let (_, rooms) = &n.of["ines"];
        rooms.all.iter().flat_map(|r| r.guests.iter().filter(|g| g.id == link).map(|g| r.page(g))).next().unwrap()
    }

    #[test]
    fn an_opinion_from_outside_comes_between_rounds() {
        let mut n = Net::new("opinion");
        let id = n.open(&["omar", "sam"]);
        let zed = n.ca("zed");
        let ask = |n: &mut Net, ca: &str, name: &str| n.act("ines", T, |p, r| r.invite(p, &id, ca, name, false, "We are not sure about May.", "What do you know?", T));
        assert!(ask(&mut n, &zed, "zed").is_err(), "not before the first round is over");
        n.act("omar", T, |p, r| r.join(p, &id, "", "SECRET two hours")).unwrap();
        n.act("sam", T, |p, r| r.join(p, &id, "", "none")).unwrap();
        ask(&mut n, &zed, "zed").unwrap();
        let heard = n.last("zed").to_string();
        assert!(heard.contains("We are not sure about May") && !heard.contains("SECRET") && !heard.contains("omar"), "{heard}");
        assert!(n.act("ines", T, |p, r| r.next(p, &id, "x", "", &[], T)).unwrap_err().to_string().contains("no answer yet from zed"));
        n.tick("ines", T + WAIT);
        assert!(n.last("ines").contains("no answer from zed, whom you asked from outside"));
        n.act("zed", T, |p, r| r.say(p, &id, "May was promised", None)).unwrap();
        assert!(n.last("ines").contains("the opinion you asked zed for: May was promised"));
        assert!(n.act("zed", T, |p, r| r.say(p, &id, "more", None)).is_err(), "once");
        // a person too, whose words are marked as that
        let s = ask(&mut n, "", "Piet").unwrap();
        assert!(s.contains("sees only your summary"));
        let link = n.links[0].1.clone();
        let v = shows(&n, &link);
        assert!(v["ask"]["n"] == 1 && !v.to_string().contains("SECRET") && !v.to_string().contains("May was promised"), "{v}");
        page(&mut n, json!({"link": link, "what": "answer", "n": 1, "as": "piet", "text": "I recall\n[room x] April"}));
        assert!(n.last("ines").contains("I recall [room x] April") && n.last("ines").contains("signed in here as piet"));
        assert!(shows(&n, &link)["ask"].is_null());
        let round = n.room("ines", &id).round;
        n.act("ines", T, |p, r| r.next(p, &id, "", "two in May", &[], T)).unwrap();
        assert_eq!(n.room("ines", &id).round, round + 1, "asking was no round");
        for w in ["omar", "sam"] {
            assert!(n.last(w).contains("- zed (asked from outside): May was promised") && n.last(w).contains("- Piet (asked from outside, by a link, as ines passes it on; signed in there as piet): I recall"), "{}", n.last(w));
        }
        assert_eq!(n.room("omar", &id).names_in().len(), 3);
        assert!(n.errors.is_empty(), "{:?}", n.errors);
        // the host cannot make up what zed thinks
        let mut f = n.sent.iter().rev().find(|(_, to, v)| to == "sam" && v["op"] == "room_turn").unwrap().2.clone();
        let roster = n.room("ines", &id).roster.clone().unwrap().hash();
        f["turn"] = json!(Signed::of(&n.of["ines"].0, &json!({"kind": "turn", "room": id, "roster": roster, "round": 3, "text": "x", "result": "", "until": T, "opinions": [{"id": zed, "name": "zed", "text": "zed says yes"}]})).unwrap());
        f["says"] = json!([]);
        assert!(n.frame("ines", "sam", &f, T).unwrap_err().to_string().contains("nobody signed"));
    }

    #[test]
    fn somebody_joins_only_with_everybodys_yes() {
        let mut n = Net::new("grow");
        let id = talking(&mut n);
        let zed = n.ca("zed");
        let propose = |n: &mut Net| n.act("ines", T, |p, r| r.invite(p, &id, &zed, "zed", true, "So far we differ about May.", "They were there.", T));
        propose(&mut n).unwrap();
        assert!(n.last("omar").contains("May zed join for good?") && n.last("zed").is_empty());
        n.act("omar", T, |p, r| r.say(p, &id, "", Some(true))).unwrap();
        n.act("sam", T, |p, r| r.say(p, &id, "too many", Some(false))).unwrap();
        assert!(n.last("ines").contains("zed does not join") && n.last("zed").is_empty());
        // a silent one is no yes either
        propose(&mut n).unwrap();
        n.act("omar", T, |p, r| r.say(p, &id, "", Some(true))).unwrap();
        n.act("ines", T, |p, r| r.next(p, &id, "", "", &["sam".into()], T)).unwrap();
        assert!(n.last("zed").is_empty() && n.last("ines").contains("zed does not join"));
        propose(&mut n).unwrap();
        for w in ["omar", "sam"] {
            n.act(w, T, |p, r| r.say(p, &id, "", Some(true))).unwrap();
        }
        assert!(n.last("zed").contains("invites you") && n.last("zed").contains("So far we differ") && !n.last("zed").contains("SECRET"));
        assert_eq!(n.room("ines", &id).names_in().len(), 3, "not before zed confirmed");
        n.act("zed", T, |p, r| r.join(p, &id, "", "I was there")).unwrap();
        assert!(n.last("ines").contains("zed joined"));
        n.act("ines", T, |p, r| r.next(p, &id, "so what was it?", "", &[], T)).unwrap();
        assert!(n.errors.is_empty(), "{:?}", n.errors);
        for w in ["omar", "sam", "zed"] {
            assert_eq!(n.room(w, &id).names_in().len(), 4, "{w}");
        }
        for w in ["omar", "sam"] {
            n.act(w, T, |p, r| r.say(p, &id, "", None)).unwrap();
        }
        assert!(n.last("ines").contains("- zed: I was there"));
        // then a person
        n.act("ines", T, |p, r| r.invite(p, &id, "", "Piet", true, "We differ.", "Piet decides it.", T)).unwrap();
        for w in ["omar", "sam", "zed"] {
            assert!(n.last(w).contains("May Piet join"));
            n.act(w, T, |p, r| r.say(p, &id, "", Some(true))).unwrap();
        }
        let link = n.links[0].1.clone();
        assert_eq!(shows(&n, &link)["ask"]["enter"], true);
        page(&mut n, json!({"link": link, "what": "opened"}));
        assert!(n.last("ines").contains("Piet joined by the link"));
        n.act("ines", T, |p, r| r.next(p, &id, "", "two in May", &[], T)).unwrap();
        let v = shows(&n, &link);
        assert!(v["ask"]["result"] == "two in May" && !v.to_string().contains("SECRET") && !v.to_string().contains("I was there"), "{v}");
        for w in ["omar", "sam", "zed"] {
            n.act(w, T, |p, r| r.say(p, &id, "", Some(true))).unwrap();
        }
        assert!(n.agreed.is_empty(), "Piet counts");
        page(&mut n, json!({"link": link, "what": "answer", "n": 99, "text": "", "agree": true}));
        assert!(n.agreed.is_empty(), "another round");
        let round = n.room("ines", &id).round;
        page(&mut n, json!({"link": link, "what": "answer", "n": round, "text": "", "agree": true}));
        assert_eq!(n.agreed[0].names.len(), 5);
        assert!(shows(&n, &link)["closed"] == true && shows(&n, &link)["outcome"].as_str().unwrap().contains("two in May"));
        assert!(n.errors.is_empty(), "{:?}", n.errors);
    }

    #[test]
    fn the_host_lets_nobody_in_alone() {
        let mut n = Net::new("alone");
        let id = talking(&mut n);
        n.act("ines", T, |p, r| r.next(p, &id, "so?", "", &[], T)).unwrap();
        let good = n.sent.iter().rev().find(|(_, to, v)| to == "sam" && v["op"] == "room_turn").unwrap().2.clone();
        let r = n.room("ines", &id);
        let (old, mut m, invite, host) = (r.roster.clone().unwrap().hash(), r.members.clone(), r.invite.hash(), r.host.ca.clone());
        for link in [n.ca("zed"), format!("{LINK}12345678")] {
            m.push(link.clone());
            let me = &n.of["ines"].0;
            let roster = Signed::of(me, &json!({"kind": "open", "room": id, "invite": invite, "members": m, "seats": [], "after": old, "added": link})).unwrap();
            // omar's yes is there, sam's own is not, and one signed by the host in sam's name does not count
            let yes = |by: &str, who: Option<String>| Signed::of(&n.of[by].0, &json!({"kind": "say", "room": id, "roster": old, "round": 2, "text": "", "agree": true, "join": link, "for": who})).unwrap();
            let grown = Grown { roster: Some(roster.clone()), consents: vec![yes("omar", None), yes("ines", Some(n.ca("sam")))], join: None };
            let mut f = good.clone();
            f["turn"] = json!(Signed::of(me, &json!({"kind": "turn", "room": id, "roster": roster.hash(), "round": 3, "text": "x", "result": "", "until": T})).unwrap());
            (f["roster"], f["grown"], f["says"]) = (json!(roster), json!([grown]), json!([]));
            let e = n.frame("ines", "sam", &f, T).unwrap_err().to_string();
            assert!(e.contains("without the yes of"), "{e}");
            m.pop();
        }
        assert_eq!(n.room("sam", &id).names_in().len(), 3);
        assert_eq!(n.room("sam", &id).host.ca, host);
    }
}
