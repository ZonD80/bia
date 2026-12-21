//! Ignored chats (chat_ignore): a busy group whose talk is not for the model. Its
//! messages are kept here (`state/ignored/<chat>.jsonl`), not in the context, the
//! journal or the inbox, so they cost nothing and do not reach dreams; the chat stays
//! unread. The rules (`state/ignore.json`, `bia_mcp::ignore`) are checked by the chat
//! MCPs after a voice note is transcribed: a wake pattern or a reply to bia delivers the
//! message with the few ignored ones before it. The model sees how many it missed and
//! takes in as many as it needs with chat_restore, newest first, deeper each call; what
//! it restores is journaled like any message.
use crate::console::Inbound;
use anyhow::{bail, Result};
use bia_mcp::ignore::{self, Rule};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Channel of restored messages and of the notes about ignored chats.
pub const CH_IGNORED: &str = "ignored";
/// How the notes about ignored chats begin (dreams leave them out).
pub const NOTE_HEAD: &str = "[ignored chats, kept from you:";
/// Buses whose chats can be ignored (never the console, web chats or bia's own channels).
const BUSES: &[&str] = &[
    "telegram:",
    "whatsapp:",
    "messenger:",
    "instagram:",
    "max:",
    "wechat:",
];
/// Ignored messages shown with one that wakes the model.
const WOKE_CONTEXT: usize = 5;
/// chat_restore: messages per call by default, and the most.
const RESTORE_DEFAULT: usize = 50;
const RESTORE_MAX: usize = 500;
/// A restored message longer than this is cut (the chat's history tool has it whole).
const CLIP: usize = 600;
/// A chat's file is cut to its newest half past this size.
const MAX_FILE: u64 = 16 << 20;
/// How often the model is told about new ignored messages, at most.
const NOTE_GAP_SECS: u64 = 15 * 60;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Row {
    /// the chat (file names cannot be turned back into channels)
    #[serde(default)]
    ch: String,
    id: String,
    identity: String,
    issued: u64,
    text: String,
    #[serde(default)]
    restored: bool,
}

#[derive(Default)]
struct Counts {
    /// ignored since the model was last told
    new: u64,
    woke: u64,
    first_new: u64,
}

struct State {
    dir: PathBuf,
    counts: BTreeMap<String, Counts>,
    last_note: u64,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

/// `state` is files/state (the rules file is found through BIA_FILES, like the MCPs do).
pub fn init(state: &std::path::Path) {
    // a rules file from before 2.7.4 (`wake`) is rewritten with today's names
    match ignore::upgrade() {
        Ok(true) => eprintln!("ignored chats: rules file upgraded"),
        Ok(false) => {}
        Err(e) => eprintln!("ignored chats: rules file not upgraded: {e}"),
    }
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(State {
        dir: state.join("ignored"),
        counts: BTreeMap::new(),
        last_note: now(),
    });
}

fn with<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
        .map(f)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn can_ignore(channel: &str) -> bool {
    BUSES
        .iter()
        .any(|b| channel.strip_prefix(b).is_some_and(|rest| !rest.is_empty()))
}

fn file(dir: &std::path::Path, channel: &str) -> PathBuf {
    let name: String = channel
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.@".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    dir.join(format!("{name}.jsonl"))
}

fn read(dir: &std::path::Path, channel: &str) -> Vec<Row> {
    std::fs::read_to_string(file(dir, channel))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

fn write(dir: &std::path::Path, channel: &str, rows: &[Row]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let p = file(dir, channel);
    let tmp = p.with_extension("jsonl.tmp");
    let body: String = rows
        .iter()
        .filter_map(|r| serde_json::to_string(r).ok())
        .map(|l| l + "\n")
        .collect();
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, &p)?;
    Ok(())
}

/// An ignored message: kept for chat_restore, counted for the model's next note.
pub fn keep(ib: &Inbound) {
    with(|st| {
        let row = Row {
            ch: ib.channel.clone(),
            id: ib.id.clone(),
            identity: ib.identity.clone(),
            issued: secs(ib.issued),
            text: ib.text.clone(),
            restored: false,
        };
        let p = file(&st.dir, &ib.channel);
        let _ = std::fs::create_dir_all(&st.dir);
        if let Ok(line) = serde_json::to_string(&row) {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&p)
            {
                let _ = writeln!(f, "{line}");
            }
        }
        if std::fs::metadata(&p)
            .map(|m| m.len() > MAX_FILE)
            .unwrap_or(false)
        {
            let rows = read(&st.dir, &ib.channel);
            let _ = write(&st.dir, &ib.channel, &rows[rows.len() / 2..]);
        }
        let c = st.counts.entry(ib.channel.clone()).or_default();
        if c.new == 0 {
            c.first_new = row.issued;
        }
        c.new += 1;
    });
}

fn line(r: &Row) -> String {
    let text = r.text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = if text.chars().count() > CLIP {
        text.chars().take(CLIP).collect::<String>() + "…"
    } else {
        text
    };
    format!("[{} id {}] {}: {text}", hm(r.issued), r.id, r.identity)
}

/// `10-29 14:05` in the machine's timezone.
fn hm(t: u64) -> String {
    let (min, hour, day, month, _) =
        crate::clock::shifted_fields(t, crate::clock::offset_east_at(t));
    format!("{month:02}-{day:02} {hour:02}:{min:02}")
}

/// A message that woke the model in an ignored chat: what woke it and the ignored
/// messages just before it go in front (those then count as restored).
pub fn woke(mut ib: Inbound, why: &str) -> Inbound {
    let head = with(|st| {
        st.counts.entry(ib.channel.clone()).or_default().woke += 1;
        let mut rows = read(&st.dir, &ib.channel);
        let open: Vec<usize> = (0..rows.len()).filter(|&i| !rows[i].restored).collect();
        let shown: Vec<usize> = open
            .iter()
            .rev()
            .take(WOKE_CONTEXT)
            .rev()
            .copied()
            .collect();
        let mut head = format!(
            "[ignored chat {}: this message woke you ({why}); {} ignored message(s) not shown",
            ib.channel,
            open.len()
        );
        if !shown.is_empty() {
            head.push_str(&format!(", the last {}:", shown.len()));
            for &i in &shown {
                head.push_str("\n  ");
                head.push_str(&line(&rows[i]));
                rows[i].restored = true;
            }
            let _ = write(&st.dir, &ib.channel, &rows);
        }
        head.push_str("\nchat_restore gives more; chat_unignore stops ignoring]");
        head
    });
    if let Some(h) = head {
        ib.text = format!("{h}\n{}", ib.text);
    }
    ib
}

/// A person to watch as the chat MCPs name a sender: `telegram:123`. Takes that form, a
/// bare id (`123`, `+34600111222` on WhatsApp) or the label a message came with
/// (`Anna (@anna, 123)`, `Anna (34600111222)`): the id is the last item in its brackets.
fn person(chat: &str, raw: &str) -> Result<String> {
    let bus = chat.split(':').next().unwrap_or_default();
    let mut id = raw.trim();
    if let Some(inner) = id
        .strip_suffix(')')
        .and_then(|t| t.rsplit_once('(').map(|(_, i)| i))
    {
        id = inner.rsplit(',').next().unwrap_or(inner).trim();
    }
    if let Some(rest) = id.strip_prefix(&format!("{bus}:")) {
        id = rest.trim();
    }
    if bus == "whatsapp" {
        id = id.trim_start_matches('+');
    }
    let id: String = id.chars().filter(|c| !c.is_whitespace()).collect();
    if id.is_empty() || id.starts_with('@') || id.contains(':') {
        bail!("{raw:?} is not a sender id on {bus}: give the id from the label their messages come with (Anna (@anna, 123) → {bus}:123; chat_levels lists a group's people)");
    }
    Ok(format!("{bus}:{id}"))
}

/// chat_ignore (wake_on_regex, except_people). `wake` and `people` None keep what the
/// rule had; Some replaces it.
pub fn ignore(
    chat: &str,
    wake: Option<&[String]>,
    people: Option<&[String]>,
    why: &str,
) -> Result<String> {
    if !can_ignore(chat) {
        bail!("{chat} cannot be ignored: only telegram, whatsapp, messenger, instagram, max and wechat chats (a chat id as channels lists it, e.g. telegram:-1001234567890)");
    }
    for p in wake.unwrap_or_default() {
        ignore::compile(p).map_err(anyhow::Error::msg)?;
    }
    let people: Option<Vec<String>> = people
        .map(|ps| {
            let mut v = ps
                .iter()
                .map(|p| person(chat, p))
                .collect::<Result<Vec<_>>>()?;
            v.sort();
            v.dedup();
            Ok::<_, anyhow::Error>(v)
        })
        .transpose()?;
    let mut rules = ignore::load();
    let old = rules.chats.get(chat).cloned();
    let again = old.is_some();
    let old = old.unwrap_or_default();
    let rule = Rule {
        since: if again { old.since } else { now() },
        except_people: people.unwrap_or(old.except_people),
        wake_on_regex: wake.map(<[String]>::to_vec).unwrap_or(old.wake_on_regex),
        note: if why.is_empty() {
            old.note
        } else {
            why.to_string()
        },
        title: old.title,
    };
    let wakes = wakes(&rule);
    rules.chats.insert(chat.to_string(), rule);
    ignore::save(&rules)?;
    Ok(format!(
        "{} {chat}: its messages are kept from you and it stays unread. Wakes you: {wakes} (patterns are checked on voice transcripts too). You are told how many you miss; chat_restore(chat) shows them.",
        if again { "Still ignoring" } else { "Ignoring" }
    ))
}

/// What wakes the model in an ignored chat, in words.
fn wakes(r: &Rule) -> String {
    let mut parts = vec!["replies to your messages".to_string()];
    if !r.except_people.is_empty() {
        parts.push(format!("anything from {}", r.except_people.join(", ")));
    }
    if !r.wake_on_regex.is_empty() {
        parts.push(format!("patterns {}", r.wake_on_regex.join(", ")));
    }
    parts.join("; ")
}

/// chat_unignore
pub fn unignore(chat: &str) -> Result<String> {
    let mut rules = ignore::load();
    let was = rules.chats.remove(chat).is_some();
    ignore::save(&rules)?;
    let open = with(|st| read(&st.dir, chat).iter().filter(|r| !r.restored).count()).unwrap_or(0);
    Ok(match (was, open) {
        (false, _) => format!("{chat} was not ignored"),
        (true, 0) => format!("{chat}: its messages reach you again"),
        (true, n) => format!("{chat}: its messages reach you again. {n} ignored message(s) were not shown; chat_restore(chat) shows them, newest first."),
    })
}

/// chat_restore: the newest `count` ignored messages not shown yet, oldest first, as one
/// message for the model (journaled like any other). Returns that text and a summary.
pub fn restore(chat: &str, count: Option<usize>) -> Result<(String, String)> {
    let n = count.unwrap_or(RESTORE_DEFAULT).clamp(1, RESTORE_MAX);
    let out = with(|st| -> Result<(String, String)> {
        let mut rows = read(&st.dir, chat);
        let open: Vec<usize> = (0..rows.len()).filter(|&i| !rows[i].restored).collect();
        if open.is_empty() {
            bail!(
                "no ignored messages from {chat} left to show{}",
                if rows.is_empty() {
                    ""
                } else {
                    " (all shown already; the chat's history tool goes further back)"
                }
            );
        }
        let take: Vec<usize> = open.iter().rev().take(n).rev().copied().collect();
        let older = open.len() - take.len();
        let (from, to) = (rows[take[0]].issued, rows[*take.last().unwrap()].issued);
        let mut text = format!(
            "[restored from ignored chat {chat}: {} message(s), {}–{}, oldest first",
            take.len(),
            hm(from),
            hm(to)
        );
        text.push_str(&if older > 0 {
            format!("; {older} older ones still not shown (chat_restore again)]")
        } else {
            "]".to_string()
        });
        for &i in &take {
            text.push('\n');
            text.push_str(&line(&rows[i]));
            rows[i].restored = true;
        }
        write(&st.dir, chat, &rows)?;
        let summary = format!(
            "restored {} message(s) from {chat} ({}–{}); they follow as a system message{}",
            take.len(),
            hm(from),
            hm(to),
            if older > 0 {
                format!("; {older} older ones left")
            } else {
                String::new()
            }
        );
        Ok((text, summary))
    });
    out.unwrap_or_else(|| bail!("ignored chats are not set up"))
}

/// chat_ignored: chats ignored now, and others with ignored messages not shown.
pub fn list() -> String {
    let rules = ignore::load();
    let rows = with(|st| {
        let mut chans: Vec<String> = rules.chats.keys().cloned().collect();
        // chats no longer ignored with messages still kept
        if let Ok(rd) = std::fs::read_dir(&st.dir) {
            for e in rd
                .flatten()
                .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            {
                let first = std::fs::read_to_string(e.path()).ok().and_then(|t| {
                    t.lines()
                        .next()
                        .and_then(|l| serde_json::from_str::<Row>(l).ok())
                });
                chans.extend(first.map(|r| r.ch).filter(|c| !c.is_empty()));
            }
        }
        chans.sort();
        chans.dedup();
        chans
            .iter()
            .map(|c| {
                let all = read(&st.dir, c);
                let open = all.iter().filter(|r| !r.restored).count();
                match rules.chats.get(c) {
                    Some(r) => format!(
                        "{c}  ignored since {}  {open} not shown ({} kept)  wakes you: {}{}",
                        hm(r.since),
                        all.len(),
                        wakes(r),
                        if r.note.is_empty() {
                            String::new()
                        } else {
                            format!("  ({})", r.note)
                        }
                    ),
                    None if open == 0 => String::new(),
                    None => format!("{c}  not ignored now  {open} not shown"),
                }
            })
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    if rows.is_empty() {
        "no chat is ignored".into()
    } else {
        rows.join("\n")
    }
}

/// For the model's next turn, at most every quarter of an hour: how many messages it
/// missed in ignored chats since it was last told. None when there is nothing new.
pub fn note() -> Option<String> {
    with(|st| {
        let t = now();
        if t.saturating_sub(st.last_note) < NOTE_GAP_SECS || st.counts.values().all(|c| c.new == 0)
        {
            return None;
        }
        st.last_note = t;
        let parts: Vec<String> = st
            .counts
            .iter_mut()
            .filter(|(_, c)| c.new > 0)
            .map(|(ch, c)| {
                let s = format!(
                    "{ch} {} new since {}{}",
                    c.new,
                    hm(c.first_new),
                    if c.woke > 0 {
                        format!(" ({} woke you)", c.woke)
                    } else {
                        String::new()
                    }
                );
                *c = Counts::default();
                s
            })
            .collect();
        Some(format!(
            "{NOTE_HEAD} {}. chat_restore(chat) shows them; chat_unignore(chat) stops ignoring]",
            parts.join("; ")
        ))
    })
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ib(chan: &str, id: &str, text: &str, t: u64) -> Inbound {
        Inbound {
            identity: "Anna (@anna)".into(),
            channel: chan.into(),
            issued: UNIX_EPOCH + std::time::Duration::from_secs(t),
            id: id.into(),
            text: text.into(),
            sender: String::new(),
            group: false,
        }
    }

    #[test]
    fn keep_wake_restore() {
        let dir = std::env::temp_dir().join(format!("bia-ignored-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("BIA_FILES", &dir);
        // a rules file from before 2.7.4 is rewritten with today's names at start
        std::fs::create_dir_all(dir.join("state")).unwrap();
        std::fs::write(
            ignore::path(),
            r#"{"chats":{"telegram:-1009":{"since":5,"wake":["zebra"],"note":"old","title":""}}}"#,
        )
        .unwrap();
        init(&dir.join("state"));
        let up = std::fs::read_to_string(ignore::path()).unwrap();
        assert!(
            up.contains("wake_on_regex") && !up.contains("\"wake\""),
            "{up}"
        );
        assert_eq!(
            ignore::load().chats["telegram:-1009"].wake_on_regex,
            ["zebra"]
        );
        assert!(unignore("telegram:-1009").is_ok());
        let g = "telegram:-1001";
        assert!(
            can_ignore(g)
                && !can_ignore("web:c1")
                && !can_ignore("console")
                && !can_ignore("telegram:")
        );
        assert!(ignore("console", Some(&[]), None, "").is_err());
        assert!(ignore(g, Some(&["(bad".into()]), None, "").is_err());
        assert!(ignore(g, None, Some(&["@anna".into()]), "").is_err());
        assert!(ignore(g, Some(&[r"\bfred\b".into()]), None, "crypto talk")
            .unwrap()
            .starts_with("Ignoring"));
        assert!(ignore::load().chats.contains_key(g));
        // people by id, channel form or the label their messages come with; wake and the
        // note kept when left out
        let out = ignore(
            g,
            None,
            Some(&[
                "Anna (@anna, 42)".into(),
                "telegram:43".into(),
                " 44 ".into(),
                "42".into(),
            ]),
            "",
        )
        .unwrap();
        assert!(
            out.starts_with("Still ignoring")
                && out.contains("anything from telegram:42, telegram:43, telegram:44"),
            "{out}"
        );
        let r = ignore::load().chats[g].clone();
        assert_eq!(
            r.except_people,
            ["telegram:42", "telegram:43", "telegram:44"]
        );
        assert_eq!((r.wake_on_regex.len(), r.note.as_str()), (1, "crypto talk"));
        assert_eq!(
            person("whatsapp:1@g.us", "Bo (+34 600 111 222)").unwrap(),
            "whatsapp:34600111222"
        );
        assert_eq!(
            person("messenger:t1", "Ann (100)").unwrap(),
            "messenger:100"
        );
        assert!(!ignore(g, None, Some(&[]), "")
            .unwrap()
            .contains("anything from"));
        assert!(ignore::load().chats[g].except_people.is_empty());
        for i in 0..12 {
            keep(&ib(g, &i.to_string(), &format!("msg {i}"), 1_000 + i));
        }
        // a wake-up shows the last five before it
        let w = woke(ib(g, "12", "fred, look", 1_100), "wake pattern fred");
        assert!(
            w.text
                .contains("12 ignored message(s) not shown, the last 5:"),
            "{}",
            w.text
        );
        assert!(
            w.text.contains("msg 7")
                && w.text.contains("msg 11")
                && !w.text.contains("msg 6")
                && w.text.ends_with("fred, look")
        );
        // restore goes deeper each call, newest first
        let (t, s) = restore(g, Some(4)).unwrap();
        assert!(
            t.contains("msg 3")
                && t.contains("msg 6")
                && !t.contains("msg 7")
                && !t.contains("msg 2"),
            "{t}"
        );
        assert!(t.contains("3 older ones still not shown") && s.contains("3 older ones left"));
        let (t, _) = restore(g, None).unwrap();
        assert!(t.contains("msg 0") && t.contains("msg 2") && !t.contains("older"));
        assert!(restore(g, None).is_err());
        // the note: counts once, then quiet
        with(|st| st.last_note = 0);
        let n = note().unwrap();
        assert!(
            n.contains(&format!("{g} 12 new")) && n.contains("(1 woke you)"),
            "{n}"
        );
        assert!(note().is_none());
        assert!(list().contains("crypto talk"));
        assert!(unignore(g).unwrap().contains("reach you again"));
        assert!(!ignore::load().chats.contains_key(g));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
