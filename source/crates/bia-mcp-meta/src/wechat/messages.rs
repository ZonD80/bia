//! WeChat's messages as the rows the MCP reads, and bia's messages out.

use super::hub::{enc, reason, terminal, Hub};
use super::people::{is_group, member_name, members, name_of};
use super::{items, me, s};
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Duration, Instant};

/// A voice message on WeChat is a minute at most.
const VOICE_LIMIT: f64 = 60.0;
/// One text message.
const TEXT_LIMIT: usize = 2000;

/// `2026-12-21T09:42:15+00:00` → Unix seconds.
pub fn unix(t: &str) -> i64 {
    let n = |a: usize, b: usize| t.get(a..b).and_then(|x| x.parse::<i64>().ok());
    let (Some(y), Some(mo), Some(d), Some(h), Some(mi), Some(sec)) =
        (n(0, 4), n(5, 7), n(8, 10), n(11, 13), n(14, 16), n(17, 19))
    else {
        return 0;
    };
    let (y2, m2) = if mo <= 2 {
        (y - 1, mo + 9)
    } else {
        (y, mo - 3)
    };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + (153 * m2 + 2) / 5 + d - 1;
    let days = era * 146_097 + doe - 719_468;
    let mut out = days * 86_400 + h * 3600 + mi * 60 + sec;
    let zone = t[19..].trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let (Some(sign), Some(zh), Some(zm)) = (
        zone.chars().next().filter(|c| matches!(c, '+' | '-')),
        zone.get(1..3).and_then(|x| x.parse::<i64>().ok()),
        zone.get(4..6).and_then(|x| x.parse::<i64>().ok()),
    ) {
        let off = zh * 3600 + zm * 60;
        out -= if sign == '+' { off } else { -off };
    }
    out
}

/// The id bia uses: WeChat's own number, the same in quotes, recalls and history.
fn id_of(m: &Value) -> String {
    match s(m, "serverId") {
        "" | "0" => s(m, "id").to_string(),
        x => x.to_string(),
    }
}

fn summary(m: &Value) -> Option<String> {
    let v = m.get("summary").filter(|v| v.is_object())?;
    let join = |parts: &[&str]| {
        parts
            .iter()
            .filter(|x| !x.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" — ")
    };
    let body = s(m, "body");
    Some(match s(v, "kind") {
        "contact_card" => format!(
            "[contact] {}",
            join(&[
                s(v, "nickname"),
                s(v, "alias"),
                s(v, "contactId"),
                s(v, "organization"),
                s(v, "region")
            ])
        ),
        // calls are told by the call events
        "call" => String::new(),
        "pat" => format!("[pat] {body}"),
        "red_packet" => format!(
            "[red packet] {} (money: it can be opened only in the WeChat app on the phone)",
            join(&[s(v, "greeting"), s(v, "description")])
        ),
        "transfer" => format!(
            "[money transfer] {} (it can be accepted only in the WeChat app on the phone)",
            join(&[s(v, "amountText"), s(v, "memo"), s(v, "status")])
        ),
        "split_bill" => format!("[split bill] {}", s(v, "title")),
        "group_announcement" => format!("[group announcement] {}", s(v, "text")),
        "mini_program" => format!(
            "[mini program] {}",
            join(&[s(v, "appName"), s(v, "title"), s(v, "description")])
        ),
        "note" => format!("[note] {}", join(&[s(v, "title"), s(v, "excerpt")])),
        "channels_live" => format!("[live stream] {}", join(&[s(v, "hostName"), s(v, "title")])),
        "location_sharing" => format!("[location sharing] {}", s(v, "title")),
        "file_upload" => format!("[file on its way] {}", s(v, "filename")),
        kind => format!(
            "[{}] {}",
            kind.replace('_', " "),
            if s(v, "title").is_empty() {
                body
            } else {
                s(v, "title")
            }
        ),
    })
}

fn chat_history(h: &Value, depth: usize) -> Vec<String> {
    let mut out = Vec::new();
    for i in h["items"].as_array().into_iter().flatten().take(100) {
        let pad = "  ".repeat(depth);
        let text = ["text", "body", "title", "filename"]
            .iter()
            .map(|k| s(i, k))
            .find(|x| !x.is_empty())
            .unwrap_or("");
        let kind = s(i, "kind");
        let what = if kind == "text" || kind.is_empty() {
            text.to_string()
        } else {
            format!("[{}] {text}", kind.replace('_', " "))
        };
        out.push(format!("{pad}{}: {}", s(i, "senderName"), what.trim()));
        if i["items"].is_array() && depth < 3 {
            out.extend(chat_history(i, depth + 1));
        }
    }
    out
}

/// One of the daemon's messages as the row the MCP delivers and lists.
pub fn row(hub: &Hub, m: &Value) -> Value {
    let chat = s(m, "threadId");
    let sender = s(m, "senderId");
    let group = is_group(chat);
    let mut v = json!({
        "chat": chat, "id": id_of(m), "group": group, "ts": unix(s(m, "createdAt")),
        "me": s(m, "direction") == "outgoing" || (!sender.is_empty() && sender == me(hub)),
        // WeChat's own notices (who joined, "you can now chat")
        "admin": sender.is_empty() || m["type"] == 10000 || m["type"] == 10002,
        "sender": sender, "sender_name": member_name(hub, chat, sender),
        "chat_title": name_of(hub, chat),
    });
    if let Some(q) = m.get("quote").filter(|q| q.is_object()) {
        let from = s(q, "senderId");
        let name = if s(q, "senderName").is_empty() {
            member_name(hub, chat, from)
        } else {
            s(q, "senderName").into()
        };
        v["reply"] = json!({"id": s(q, "serverId"), "sender": from, "sender_name": name,
            "text": s(q, "embeddedText"), "me": s(q, "direction") == "outgoing" || from == me(hub)});
    }
    let tagged = &m["mentions"];
    let mut who: Vec<String> = Vec::new();
    if tagged["self"] == true || tagged["all"] == true {
        who.push("you".into());
    }
    if tagged["all"] == true {
        who.push("everyone".into());
    }
    for id in tagged["userIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if id != me(hub) {
            who.push(crate::inbound::label(id, &member_name(hub, chat, id)));
        }
    }
    if !who.is_empty() {
        v["mentions"] = json!(who);
    }
    let body = s(m, "body").replace('\u{2005}', " ");
    let mut text = body.clone();
    let mut notes: Vec<String> = Vec::new();
    let mut atts = Vec::new();
    let mut attach = |kind: &str, name: &str| {
        atts.push(json!({"kind": kind, "name": name, "mime": "", "ref": s(m, "id")}));
    };
    let app = m["appMessageType"].as_i64().unwrap_or(0);
    match m["type"].as_i64().unwrap_or(0) {
        3 => attach("image", ""),
        34 => attach("voice", ""),
        43 | 62 => attach("video", ""),
        47 => attach("sticker", ""),
        49 if app == 6 => {
            let name = hub
                .get(&format!("~/messages/{}/media", enc(s(m, "id"))))
                .ok()
                .and_then(|v| items(&v).first().map(|a| s(a, "filename").to_string()))
                .unwrap_or_default();
            attach("document", &name);
        }
        49 if app == 8 => attach("sticker", ""),
        _ => {}
    }
    if !atts.is_empty() {
        text.clear();
    }
    if let Some(l) = m.get("location").filter(|l| l.is_object()) {
        text.clear();
        let place: Vec<&str> = [s(l, "name"), s(l, "address")]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect();
        v["location"] =
            json!({"lat": l["latitude"], "lon": l["longitude"], "name": place.join(", ")});
    } else if let Some(h) = m.get("chatHistory").filter(|h| h.is_object()) {
        text = format!("[forwarded chat] {}", s(h, "title"))
            .trim()
            .to_string();
        notes = chat_history(h, 0);
    } else if let Some(l) = m.get("link").filter(|l| l.is_object()) {
        let mut parts: Vec<String> = Vec::new();
        for k in ["title", "description", "url"] {
            if !s(l, k).is_empty() {
                parts.push(s(l, k).to_string());
            }
        }
        text = format!("[link] {}", parts.join("\n"));
    } else if let Some(t) = summary(m) {
        text = t;
    } else if text.is_empty() && atts.is_empty() {
        text = format!(
            "[a WeChat message this client cannot show (type {}); it is in the app on the phone]",
            m["type"]
        );
    }
    if s(&m["summary"], "kind") == "call" {
        v["call"] = json!(true);
    }
    if s(&m["summary"], "kind") == "pat" {
        v["pat_me"] = m["summary"]["targetsSelf"].clone();
    }
    v["text"] = json!(text);
    v["notes"] = json!(notes);
    v["attachments"] = json!(atts);
    v
}

/// The newest messages of a chat, older than `before` when that is given.
pub fn history(hub: &Hub, chat: &str, limit: usize, before: &str) -> Result<Vec<Value>, String> {
    let mut out: Vec<Value> = Vec::new();
    let mut found = before.is_empty();
    page(hub, chat, |m| {
        if found {
            out.push(m.clone());
        } else if id_of(m) == before || s(m, "id") == before {
            found = true;
        }
        out.len() < limit
    })?;
    if !found {
        return Err(format!(
            "message {before} is not in this chat's saved history"
        ));
    }
    Ok(out.iter().map(|m| row(hub, m)).collect())
}

fn page(hub: &Hub, chat: &str, mut each: impl FnMut(&Value) -> bool) -> Result<(), String> {
    let mut cursor = String::new();
    for _ in 0..50 {
        let mut p = format!("~/threads/{}/messages?limit=100", enc(chat));
        if !cursor.is_empty() {
            p.push_str(&format!("&cursor={}", enc(&cursor)));
        }
        let v = hub.get(&p)?;
        for m in items(&v) {
            if !each(&m) {
                return Ok(());
            }
        }
        cursor = s(&v, "nextCursor").to_string();
        if cursor.is_empty() {
            break;
        }
    }
    Ok(())
}

/// The daemon's message behind one of bia's ids.
pub fn find(hub: &Hub, chat: &str, id: &str) -> Result<Value, String> {
    if id.starts_with("msg_") {
        return hub.get(&format!("~/messages/{}", enc(id)));
    }
    let mut hit = None;
    page(hub, chat, |m| {
        if s(m, "serverId") == id {
            hit = Some(m.clone());
        }
        hit.is_none()
    })?;
    hit.ok_or_else(|| format!("no message {id} in wechat:{chat}"))
}

// --- out ---

/// `text` with the group members it tags, as the daemon takes them.
fn tags(hub: &Hub, chat: &str, text: &str) -> (String, Option<Value>) {
    if !is_group(chat) || !text.contains('@') {
        return (text.into(), None);
    }
    let all = members(hub, chat).unwrap_or_default();
    let who: Vec<bia_mcp::share::Taggable> = all
        .iter()
        .map(|m| {
            let mut names: Vec<String> = [
                "displayName",
                "mentionName",
                "nickname",
                "roomDisplayName",
                "alias",
                "id",
            ]
            .iter()
            .map(|k| s(m, k).to_string())
            .filter(|x| !x.is_empty())
            .collect();
            if let Some(first) = names.first().and_then(|n| n.split_whitespace().next()) {
                names.push(first.to_string());
            }
            bia_mcp::share::Taggable {
                names,
                number: String::new(),
            }
        })
        .collect();
    let found = bia_mcp::share::find_tags(text, &who);
    if found.is_empty() {
        return (text.into(), None);
    }
    let (mut out, mut ids, mut positions, mut at) =
        (String::new(), Vec::<String>::new(), Vec::new(), 0);
    let utf16 = |t: &str| t.encode_utf16().count();
    for t in &found {
        let m = &all[t.who];
        let id = s(m, "id").to_string();
        let index = ids.iter().position(|x| *x == id).unwrap_or_else(|| {
            ids.push(id);
            ids.len() - 1
        });
        out.push_str(&text[at..t.start]);
        let start = utf16(&out);
        let name = [s(m, "mentionName"), s(m, "displayName")]
            .into_iter()
            .find(|x| !x.is_empty())
            .unwrap_or("");
        // WeChat ends a tag with this space
        out.push_str(&format!("@{name}\u{2005}"));
        positions.push(json!({"start": start, "end": utf16(&out), "index": index}));
        at = t.end;
        if text[at..].starts_with(' ') {
            at += 1;
        }
    }
    out.push_str(&text[at..]);
    (out, Some(json!({"userIds": ids, "positions": positions})))
}

/// Cut a long text at a line, a space, or anywhere.
fn pieces(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text.trim();
    while rest.chars().count() > TEXT_LIMIT {
        let max = rest
            .char_indices()
            .nth(TEXT_LIMIT)
            .map(|(i, _)| i)
            .unwrap_or(rest.len());
        let head = &rest[..max];
        let cut = head
            .rfind('\n')
            .or_else(|| head.rfind(' '))
            .filter(|i| *i > max / 2)
            .unwrap_or(max);
        out.push(rest[..cut].trim_end().to_string());
        rest = rest[cut..].trim_start();
    }
    if !rest.is_empty() {
        out.push(rest.to_string());
    }
    out
}

/// Send one body and wait until WeChat has it; bia's id of the message.
pub fn deliver(hub: &Hub, body: Value, timeout: Duration) -> Result<String, String> {
    let r = hub.send("POST", "~/sends", body)?;
    let id = ["sendId", "id"]
        .iter()
        .map(|k| s(&r, k))
        .find(|x| !x.is_empty())
        .unwrap_or("")
        .to_string();
    let path = format!("~/sends/{}", enc(&id));
    let v = hub.poll(&path, timeout, |v| terminal(s(v, "state")))?;
    match s(&v, "state") {
        "accepted" | "succeeded" => {
            let sent = ["serverId", "serverMessageId"].iter().map(|k| s(&v, k)).find(|x| !x.is_empty()).unwrap_or("");
            Ok(if sent.is_empty() { id } else { sent.to_string() })
        }
        "needs_review" => Err(format!(
            "WeChat did not confirm this message, so it may have arrived: read wechat_history before sending it again{}",
            reason(&v)
        )),
        st => Err(format!("WeChat did not take the message: {st}{}", reason(&v))),
    }
}

fn file_kind(path: &str, kind: &str, seconds: f64) -> &'static str {
    if kind == "voice" {
        // longer than a WeChat voice message can be: as a file, whole
        return if seconds > VOICE_LIMIT {
            "file"
        } else {
            "voice"
        };
    }
    match Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" | "png" | "webp" | "gif" => "image",
        "mp4" | "mov" | "m4v" => "video",
        _ => "file",
    }
}

pub fn send(hub: &Hub, p: &Value) -> Result<Value, String> {
    let chat = s(p, "chat");
    let mut ids: Vec<String> = Vec::new();
    let mut quote = match s(p, "reply_to") {
        "" => None,
        // an older id of the daemon's own is looked up; WeChat's number goes as it is
        r if r.starts_with("msg_") => {
            Some(json!({"serverId": s(&find(hub, chat, r)?, "serverId")}))
        }
        r => Some(json!({"serverId": r})),
    };
    let so_far = |ids: &[String], e: String| {
        if ids.is_empty() {
            e
        } else {
            format!("{e} (already sent: {})", ids.join(", "))
        }
    };
    for part in pieces(s(p, "text")) {
        let (text, mentions) = tags(hub, chat, &part);
        let mut body = json!({"threadId": chat, "text": text});
        if let Some(m) = mentions {
            body["mentions"] = m;
        }
        if let Some(q) = quote.take() {
            body["quote"] = q;
        }
        ids.push(deliver(hub, body, Duration::from_secs(90)).map_err(|e| so_far(&ids, e))?);
    }
    for f in p["files"].as_array().into_iter().flatten() {
        let path = s(f, "path");
        let kind = file_kind(path, s(f, "kind"), f["seconds"].as_f64().unwrap_or(0.0));
        let one = |quote: &mut Option<Value>| -> Result<String, String> {
            let source = hub.upload(Path::new(path))?;
            let mut body = json!({"threadId": chat, "kind": kind, "sourceId": source});
            if kind != "file" {
                if let Some(q) = quote.take() {
                    body["quote"] = q;
                }
            }
            deliver(hub, body, Duration::from_secs(15 * 60))
        };
        ids.push(one(&mut quote).map_err(|e| so_far(&ids, format!("{path}: {e}")))?);
    }
    Ok(json!({"ids": ids}))
}

/// Take back messages bia sent. WeChat allows it for about two minutes.
pub fn recall(hub: &Hub, chat: &str, id: &str) -> Result<(), String> {
    let m = find(hub, chat, id)?;
    if s(&m, "direction") != "outgoing" {
        return Err("only bia's own messages can be recalled".into());
    }
    hub.operation(
        "POST",
        &format!("~/messages/{}/recall", enc(s(&m, "id"))),
        json!({"serverId": s(&m, "serverId")}),
    )
    .map(|_| ())
    .map_err(|e| format!("{e}; WeChat lets a message be recalled only for about two minutes"))
}

/// The copy of an attachment to keep: the best one, never a thumbnail or raw Silk.
fn best(assets: &[Value]) -> Option<&Value> {
    let rank = |a: &&Value| match s(a, "variant") {
        "original" => 0,
        "best" => 1,
        "normal" => 2,
        "standard" => 3,
        _ => 9,
    };
    let mut ok: Vec<&Value> = assets.iter().filter(|a| rank(a) < 9).collect();
    ok.sort_by_key(|a| (s(a, "state") != "available", rank(a)));
    ok.first().copied()
}

pub fn download(hub: &Hub, message: &str, dest: &Path) -> Result<Value, String> {
    let path = format!("~/messages/{}/media", enc(message));
    let end = Instant::now() + Duration::from_secs(15 * 60);
    let mut asked = false;
    let mut empty = 0;
    loop {
        let all = items(&hub.get(&path)?);
        match best(&all) {
            Some(a) if s(a, "state") == "available" => {
                let mime = hub.fetch(&format!("~/media/{}/content", enc(s(a, "id"))), dest)?;
                return Ok(json!({"mime": mime}));
            }
            Some(a) if asked && !matches!(s(a, "state"), "pending" | "queued" | "running") => {
                return Err(match s(a, "reason") {
                    "" => format!("WeChat has no copy of it ({})", s(a, "state")),
                    r => r.replace('_', " "),
                });
            }
            None if empty >= 20 => return Err("WeChat lists no file for this message".into()),
            None => empty += 1,
            _ => {}
        }
        if !asked && !all.is_empty() {
            asked = true;
            let _ = hub.send(
                "POST",
                &format!("~/messages/{}/media-transfers", enc(message)),
                json!({"messageId": message, "quality": "best"}),
            );
        }
        if Instant::now() > end {
            return Err("the download did not finish".into());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(unix("1970-01-01T00:00:00Z"), 0);
        assert_eq!(unix("2023-11-14T22:13:20+00:00"), 1_700_000_000);
        assert_eq!(unix("2023-11-15T06:13:20.123456+08:00"), 1_700_000_000);
        assert_eq!(unix("x"), 0);
    }

    #[test]
    fn long_texts_are_cut_at_lines() {
        assert!(pieces("  ").is_empty());
        assert_eq!(pieces("hi"), ["hi"]);
        let t = format!("{}\n{}", "a".repeat(1500), "b".repeat(1500));
        assert_eq!(pieces(&t), ["a".repeat(1500), "b".repeat(1500)]);
        assert_eq!(pieces(&"я".repeat(4100)).len(), 3);
    }

    #[test]
    fn files_and_copies() {
        assert_eq!(file_kind("a.PNG", "", 0.0), "image");
        assert_eq!(file_kind("a.ogg", "voice", 12.0), "voice");
        assert_eq!(file_kind("a.ogg", "voice", 75.0), "file");
        assert_eq!(file_kind("a.pdf", "", 0.0), "file");
        let a = [
            json!({"id": "t", "variant": "thumbnail", "state": "available"}),
            json!({"id": "o", "variant": "original", "state": "pending"}),
            json!({"id": "n", "variant": "normal", "state": "available"}),
        ];
        assert_eq!(best(&a).unwrap()["id"], "n");
        assert!(best(&a[..1]).is_none());
    }
}
