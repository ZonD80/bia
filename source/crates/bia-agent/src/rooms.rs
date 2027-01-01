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
pub const FUNCTIONS: &[&str] = &["room_open", "room_join", "room_say", "room_next", "room_wait", "room_close", "rooms"];
/// First line of everything signed here.
const KIND: &str = "bia-room-v1\n";
/// After this without a confirmation, or without an answer in a round, the host's model is told
/// who is silent and decides; again after twice as long, and so on.
const WAIT: u64 = 180;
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

#[derive(Default)]
pub struct Did {
    pub todo: Todo,
    pub agreed: Vec<Agreed>,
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
        self.seats
            .iter()
            .filter(|s| !self.passed.contains(&s.ca))
            .filter(|s| match self.stage {
                Stage::Waiting => !self.joins.contains_key(&s.ca) && !self.refused.contains_key(&s.ca),
                Stage::Open => !self.told && self.members.contains(&s.ca) && !self.says.contains_key(&s.ca),
                _ => false,
            })
            .cloned()
            .collect()
    }
    /// What each said in this round (host).
    fn answers(&self) -> Vec<(String, String)> {
        self.others().filter_map(|s| Some((s.name.clone(), said(self, self.says.get(&s.ca)?, self.round)?))).collect()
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
        if r.frame["round"] == r.round {
            bail!("you answered in this round already: you are told when the host goes on");
        }
        let text = line(text, MAX_TEXT);
        if !r.result.is_empty() && agree.is_none() {
            bail!("a result is proposed: agree=true, or agree=false with what is wrong in text");
        }
        if agree == Some(false) && text.is_empty() {
            bail!("say in text why you do not agree");
        }
        let agree = agree.filter(|_| !r.result.is_empty());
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
                Some(s) => r.passed.push(s.ca.clone()),
                None if r.seats.iter().any(|s| s.name.eq_ignore_ascii_case(p.trim())) => {}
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
            let d = collect(r, pki)?;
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
        if r.round >= MAX_ROUNDS {
            bail!("{} had {MAX_ROUNDS} rounds: close it (room_close) and ask whoever has the last word", r.id);
        }
        let (text, result) = (line(text, MAX_TEXT), line(result, crate::profiles::MAX_TEXT));
        if text.is_empty() && result.is_empty() {
            bail!("message or result is required");
        }
        let d = turn(r, pki, &text, &result, now)?;
        let out = format!(
            "round {} of {} is out{}",
            r.round,
            r.id,
            if r.round >= ROUNDS { ". If this does not settle it, close the room and ask whoever has the last word" } else { "" }
        );
        self.save();
        Ok((out, d))
    }

    /// The host waits longer, and those who are silent are asked again.
    pub fn wait(&mut self, id: &str, minutes: u64, now: u64) -> Result<(String, Did)> {
        let i = self.live_at(id, true)?;
        let r = &mut self.all[i];
        let silent = r.silent();
        if silent.is_empty() {
            bail!("nobody is silent in {}: the next step is yours (room_next)", r.id);
        }
        let minutes = minutes.clamp(1, MAX_MINUTES);
        r.nudge += 1;
        r.frame["nudge"] = json!(r.nudge);
        r.due = now + minutes * 60;
        // a room does not end while the host has chosen to wait
        r.until = r.until.max(r.due + WAIT);
        (r.again, r.tries) = (now + AGAIN, 0);
        let mut d = Did::default();
        for s in &silent {
            d.todo.send.push((s.name.clone(), r.frame.clone()));
        }
        let names: Vec<&str> = silent.iter().map(|s| s.name.as_str()).collect();
        let out = format!("asked {} again; you are told when they answer, or in {minutes} minutes", names.join(", "));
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
                    question: line(p["question"].as_str().unwrap_or(""), MAX_TEXT),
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
                self.all.push(r);
            }
            "room_join" => {
                let Some(r) = self.all.iter_mut().find(|r| r.hosting && r.live() && v["room"] == r.id.as_str()) else { return Ok(d) };
                let Some(s) = r.seats.iter().find(|s| s.ca == ca).cloned() else { bail!("{peer} is not invited to {}", r.id) };
                let Some(j) = signed("join").filter(|j| j.ca == ca) else { bail!("a confirmation {peer} did not sign") };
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
                let Some(o) = roster.read("open").filter(|o| o["room"] == r.id.as_str() && o["invite"] == r.invite.hash().as_str()) else {
                    bail!("a wrong roster for {}", r.id)
                };
                if r.stage == Stage::Asked {
                    bail!("{} opened with this bia, which did not confirm", r.id);
                }
                let members: Vec<String> = serde_json::from_value(o["members"].clone()).unwrap_or_default();
                match &r.roster {
                    Some(old) if old.hash() != roster.hash() => bail!("another roster for {}: nobody joins an open room", r.id),
                    Some(_) => {}
                    None => {
                        let joins: Vec<Signed> = serde_json::from_value(v["joins"].clone()).unwrap_or_default();
                        for m in members.iter().filter(|m| **m != r.host.ca) {
                            let ok = r.seats.iter().any(|s| s.ca == *m)
                                && joins.iter().any(|j| {
                                    j.ca == *m && j.read("join").is_some_and(|p| p["room"] == r.id.as_str() && p["invite"] == r.invite.hash().as_str() && p["in"] == true)
                                });
                            if !ok {
                                bail!("{} lists somebody who did not confirm", r.id);
                            }
                        }
                        if !members.contains(&me) {
                            bail!("{} opened without this bia", r.id);
                        }
                        r.members = members;
                        r.roster = Some(roster.clone());
                        r.stage = Stage::Open;
                    }
                }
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
                let mut heard = round == 1;
                for s in serde_json::from_value::<Vec<Signed>>(v["says"].clone()).unwrap_or_default() {
                    let Some(p) = said(r, &s, round - 1) else { bail!("words in {} that nobody there signed", r.id) };
                    if s.ca != me {
                        news.push((r.name(&s.ca), p));
                    } else if r.frame["say"]["text"] != s.text.as_str() {
                        bail!("words in {} this bia did not say", r.id);
                    } else {
                        heard = true;
                    }
                }
                for (who, p) in &news {
                    r.talk.push(Line { round: round - 1, who: who.clone(), text: p.clone() });
                }
                let late = r.frame["round"] == round - 1;
                r.round = round;
                r.nudge = 0;
                let text = line(t["text"].as_str().unwrap_or(""), MAX_TEXT);
                r.result = line(t["result"].as_str().unwrap_or(""), crate::profiles::MAX_TEXT);
                if !text.is_empty() {
                    r.talk.push(Line { round, who: r.host.name.clone(), text: text.clone() });
                }
                if !r.result.is_empty() {
                    r.talk.push(Line { round, who: r.host.name.clone(), text: format!("proposes: {}", r.result) });
                }
                if round == 1 && !r.held.is_empty() && r.result.is_empty() {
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
                    s.push_str(&if r.result.is_empty() {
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
                if said(r, &s, round).is_none() {
                    // of an earlier round (sent twice), or not for this room
                    return Ok(d);
                }
                r.says.insert(ca.into(), s);
                if r.silent().is_empty() {
                    d = collect(r, pki)?;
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
                r.close(why.clone());
                if !agreed {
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
            } else if r.hosting && !r.told && now >= r.due {
                changed = true;
                r.asked += 1;
                r.due = now + (WAIT << r.asked.min(5));
                let mut d = Did::default();
                d.todo.tell.push(unheard(r));
                Ok(d)
            } else if r.hosting && !r.told && now >= r.again && r.tries < TRIES {
                changed = true;
                r.again = now + AGAIN;
                r.tries += 1;
                let mut d = Did::default();
                for s in r.silent() {
                    d.todo.send.push((s.name, r.frame.clone()));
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
            .map(|r| match (r.hosting, r.told) {
                (true, false) => r.until.min(r.due).min(if r.tries < TRIES { r.again } else { u64::MAX }),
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
    let silent: Vec<String> = r.silent().into_iter().map(|s| s.name).collect();
    let mut s = format!("[room {}] \"{}\"{}: no {} from {}", r.id, r.topic, r.about_line(), if r.stage == Stage::Waiting { "confirmation" } else { "answer" }, silent.join(", "));
    if r.stage == Stage::Open {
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

/// What `s` says in `round` of this room, when a member signed it for this roster.
fn said(r: &Room, s: &Signed, round: u32) -> Option<String> {
    let roster = r.roster.as_ref()?.hash();
    if !r.members.contains(&s.ca) {
        return None;
    }
    let p = s.read("say")?;
    if p["room"] != r.id.as_str() || p["roster"] != roster.as_str() || p["round"] != round {
        return None;
    }
    let text = line(p["text"].as_str().unwrap_or(""), MAX_TEXT);
    Some(match p["agree"].as_bool() {
        Some(true) => format!("agrees{}", if text.is_empty() { String::new() } else { format!(": {text}") }),
        Some(false) => format!("DOES NOT AGREE: {text}"),
        None if text.is_empty() => "(nothing to add)".into(),
        None => text,
    })
}

fn speak(r: &mut Room, pki: &Pki, text: &str, agree: Option<bool>) -> Result<Did> {
    let roster = r.roster.as_ref().ok_or_else(|| anyhow!("not open"))?.hash();
    let s = Signed::of(pki, &json!({"kind": "say", "room": r.id, "roster": roster, "round": r.round, "text": text, "agree": agree}))?;
    r.talk.push(Line { round: r.round, who: "you".into(), text: said(r, &s, r.round).unwrap_or_default() });
    if agree == Some(true) {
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
    let t = Signed::of(pki, &json!({"kind": "turn", "room": r.id, "roster": roster.hash(), "round": r.round, "text": text, "result": result}))?;
    let joins: Vec<&Signed> = r.joins.values().collect();
    r.frame = json!({"op": "room_turn", "room": r.id, "roster": roster, "joins": joins, "turn": t, "says": says});
    (r.due, r.again, r.tries) = ((now + WAIT).min(r.until), now + AGAIN, 0);
    let mut d = Did::default();
    for s in r.others() {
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
    r.members = [r.host.ca.clone()].into_iter().chain(r.joins.keys().cloned()).collect();
    r.passed.clear();
    r.roster = Some(Signed::of(pki, &json!({"kind": "open", "room": r.id, "invite": r.invite.hash(), "members": r.members}))?);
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
fn collect(r: &mut Room, pki: &Pki) -> Result<Did> {
    r.told = true;
    let mut lines = vec![];
    let (mut all, mut silent, mut yeses) = (true, vec![], vec![r.host.name.clone()]);
    for s in r.others().cloned().collect::<Vec<_>>() {
        match r.says.get(&s.ca).and_then(|x| Some((said(r, x, r.round)?, x.read("say")?["agree"] == true))) {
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
    s.push_str(&format!(
        "\nGo on with room_next(id={:?}, result=<one text all can stand by>), or message=<what is still open>; or room_close(id, why).{}",
        r.id,
        if r.round >= ROUNDS { " It was the third round or a later one: if they still do not agree, close it and ask whoever has the last word." } else { "" }
    ));
    let mut d = Did::default();
    d.todo.tell.push(s);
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
        if r.members.is_empty() || r.members.contains(&s.ca) {
            d.todo.send.push((s.name.clone(), f.clone()));
        }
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
            Net { of, told: vec![], agreed: vec![], errors: vec![], down: vec![], sent: vec![] }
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
        n.act("ines", T + WAIT, |_, r| r.wait(&id, 5, T + WAIT)).unwrap();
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
        assert!(n.act("ines", T, |_, r| r.wait(&id, 5, T)).is_err());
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
}
