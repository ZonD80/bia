//! The phone bus: when bia runs on a phone (Debian chroot on Android), the bia app there
//! serves the phone's line on 127.0.0.1 (SMS, calls, USSD, carrier status) and writes
//! files/phone/link.json {url, token}. This MCP turns that into a chat bus like telegram:
//! channels `phone:<number>`, incoming SMS and calls as inbound messages, `send` for SMS
//! (the agent's outbox calls it for `say`).
//!
//! The same with a connected phone (the app bia phone connect, linked to a bia elsewhere): the
//! web MCP then writes link.json, with `remote: true`, and carries each request to the phone. There
//! MMS files are fetched from the phone, Wi-Fi changes are reported later (the link itself
//! breaks meanwhile), and calls are not possible yet.

mod call;
mod remote;

use bia_mcp::{arg_str, arg_str_opt, arg_u32_opt, members, Ctx, Server, ToolResult};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::Duration;

pub(crate) fn files_dir() -> PathBuf {
    PathBuf::from(std::env::var("BIA_FILES").unwrap_or_else(|_| "/home/bia/files".into()))
}
fn dir() -> PathBuf {
    files_dir().join("phone")
}

/// (host:port, token) from files/phone/link.json.
pub(crate) fn link() -> Result<(String, String), String> {
    let s = std::fs::read_to_string(dir().join("link.json"))
        .map_err(|_| "no phone line: no phone is linked (web_phone_pair links one, web_phone_status shows it)".to_string())?;
    let v: Value = serde_json::from_str(&s).map_err(|e| format!("link.json: {e}"))?;
    let url = v["url"].as_str().unwrap_or("");
    let host = url
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();
    let token = v["token"].as_str().unwrap_or("").to_string();
    if host.is_empty() || token.is_empty() {
        return Err("link.json has no url/token".into());
    }
    Ok((host, token))
}

/// The phone is another device, reached over its link to the web MCP.
fn remote() -> bool {
    std::fs::read_to_string(dir().join("link.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .is_some_and(|v| v["remote"] == true)
}

/// Calls need the phone's sound card; the app knows only some.
fn calls_possible() -> Result<(), String> {
    if !remote() || api("GET", "/status", None, Duration::from_secs(8))?["calls"] == true {
        return Ok(());
    }
    Err("you can not hear or speak in calls on this phone (its app does not know its sound card), only SMS: write to them instead, or tell root".into())
}

/// One HTTP/1.1 request to the bia app (plain, loopback only).
fn api(method: &str, path: &str, body: Option<&Value>, timeout: Duration) -> Result<Value, String> {
    let (code, out) = raw(method, path, body, timeout)?;
    let body = String::from_utf8_lossy(&out);
    let v: Value = serde_json::from_str(&body).unwrap_or(json!({"raw": body}));
    if code != 200 {
        return Err(format!("phone: {}", v["error"].as_str().unwrap_or(&body)));
    }
    Ok(v)
}

/// The answer as it is: (HTTP status, body).
fn raw(method: &str, path: &str, body: Option<&Value>, timeout: Duration) -> Result<(u16, Vec<u8>), String> {
    let (host, token) = link()?;
    let mut s = TcpStream::connect(&host).map_err(|e| {
        format!("the bia app's phone service does not answer ({e}); is the bia app running?")
    })?;
    s.set_read_timeout(Some(timeout)).ok();
    let b = body.map(|b| b.to_string()).unwrap_or_default();
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
        b.len()
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    s.read_to_end(&mut out)
        .map_err(|e| format!("reading the answer: {e}"))?;
    let split = out.windows(4).position(|w| w == b"\r\n\r\n");
    let head = String::from_utf8_lossy(&out[..split.unwrap_or(out.len())]).to_string();
    let body = split.map(|p| out.split_off(p + 4)).unwrap_or_default();
    let code: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    // cut off on the way (the link broke): half a file is no file
    let want = head
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.trim().parse::<usize>().ok());
    if code == 0 || want.is_some_and(|w| w != body.len()) {
        return Err("the phone's answer was cut off".into());
    }
    Ok((code, body))
}

/// The pictures, audio and video of an MMS, from the connected phone into
/// files/inbox/phone/<chat>/: `files` becomes the paths there. Err: the phone went away, later.
fn fetch_files(e: &mut Value) -> Result<(), String> {
    let chat: String = chat_id(e["from"].as_str().unwrap_or(""))
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '+' { c } else { '_' })
        .collect();
    let Some(files) = e["files"].as_array().cloned() else {
        return Ok(());
    };
    let mut out = vec![];
    for f in files {
        // the app on bia's own phone copied them already and names the path
        let Some(path) = f["path"].as_str() else {
            out.push(f);
            continue;
        };
        let name: String = f["name"]
            .as_str()
            .unwrap_or("file")
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || ".-_".contains(c) { c } else { '_' })
            .collect();
        let name = name.trim_start_matches('.');
        let (code, body) = raw("GET", path, None, Duration::from_secs(120))?;
        if code >= 500 {
            return Err(format!("{name}: HTTP {code}"));
        }
        if code != 200 || f["size"].as_u64().is_some_and(|n| n != body.len() as u64) {
            if code == 200 {
                return Err(format!("{name}: cut off"));
            }
            out.push(json!(format!("{name} (the phone does not have it any more)")));
            continue;
        }
        let rel = format!("inbox/phone/{chat}/{name}");
        let p = files_dir().join(&rel);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, body).map_err(|e| format!("{}: {e}", p.display()))?;
        out.push(json!(rel));
    }
    e["files"] = json!(out);
    Ok(())
}

/// A chat id from a number as people write it: +34 600-111-222 → +34600111222.
/// Alphanumeric senders (a bank, the carrier) stay as they are, without what would break the
/// envelope or a path: whoever sends the SMS chooses that name.
fn chat_id(raw: &str) -> String {
    let t = raw.trim().trim_start_matches("phone:");
    if t.chars().any(char::is_alphabetic) {
        let n: String = t
            .chars()
            .map(|c| if c.is_alphanumeric() || " .-_&+'".contains(c) { c } else { '_' })
            .take(40)
            .collect();
        return n.trim().trim_start_matches('.').to_string();
    }
    let plus = t.starts_with('+') || t.starts_with("00");
    let digits: String = t.chars().filter(|c| c.is_ascii_digit()).collect();
    let digits = if t.starts_with("00") {
        digits[2..].to_string()
    } else {
        digits
    };
    if plus {
        format!("+{digits}")
    } else {
        digits
    }
}

/// Who a message is from. A sender's name is theirs to choose ("root", "system"): it never
/// stands alone where bia reads who is talking to it.
fn identity(chat: &str) -> String {
    if chat.chars().any(char::is_alphabetic) && chat != "hidden" {
        format!("SMS sender {chat}")
    } else {
        chat.to_string()
    }
}

// ---- local history (SMS has no server-side history for bia) ----

fn log_line(chat: &str, dir_: &str, id: &str, text: &str, at: i64) {
    let line = json!({"chat": chat, "dir": dir_, "id": id, "text": text, "at": at});
    let p = dir().join("history.jsonl");
    let _ = std::fs::create_dir_all(dir());
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
    {
        let _ = writeln!(f, "{line}");
    }
}

/// A call's transcript as a text file of its own (files/phone/calls), to send as it is.
fn keep_transcript(chat: &str, text: &str, at: i64) -> Option<String> {
    let d = dir().join("calls");
    std::fs::create_dir_all(&d).ok()?;
    let who: String = chat.chars().filter(char::is_ascii_alphanumeric).collect();
    let p = d.join(format!("{at}-{who}.txt"));
    std::fs::write(&p, text).ok()?;
    Some(p.display().to_string())
}

fn history() -> Vec<Value> {
    std::fs::read_to_string(dir().join("history.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// A unique id for one SMS bia sends (time + process + counter).
fn sms_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!(
        "b{t:x}{:x}{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    )
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub(crate) const LINK_LOST: &str = "[call ended] the link to your phone broke and the phone hung up: they may not have heard your last words";

// ---- events → inbound ----

fn seq_path() -> PathBuf {
    dir().join("seq")
}
fn load_seq() -> Option<i64> {
    std::fs::read_to_string(seq_path())
        .ok()?
        .trim()
        .parse()
        .ok()
}
fn save_seq(n: i64) {
    let _ = std::fs::create_dir_all(dir());
    let _ = std::fs::write(seq_path(), n.to_string());
}

/// How often the files of one MMS are asked for before it is delivered without them.
const FILE_TRIES: u32 = 4;

fn log_path() -> PathBuf {
    dir().join("seq-log")
}

/// A connected phone keeps a new event log for every link; bia reads it from the start, as
/// nothing in it is older than the link. True when this one is new.
fn new_log(v: &Value) -> bool {
    let Some(id) = v["log"].as_str() else {
        return false;
    };
    if std::fs::read_to_string(log_path()).is_ok_and(|l| l.trim() == id) {
        return false;
    }
    save_seq(0);
    let _ = std::fs::write(log_path(), id);
    true
}

fn poll(ctx: Ctx) {
    let mut announced_down = false;
    let mut ringing_from = String::new();
    // the number of the call in progress (its [call ended] names the chat)
    let mut active_from = String::new();
    let mut file_tries = 0;
    loop {
        // first start: only what happens from now on (no flood of the phone's past)
        let after = match load_seq() {
            Some(n) => n,
            None => match api(
                "GET",
                "/events?after=0&wait=0",
                None,
                Duration::from_secs(10),
            ) {
                Ok(v) => {
                    if new_log(&v) {
                        continue;
                    }
                    let n = v["last"].as_i64().unwrap_or(0);
                    save_seq(n);
                    n
                }
                Err(_) => {
                    std::thread::sleep(Duration::from_secs(5));
                    continue;
                }
            },
        };
        match api(
            "GET",
            &format!("/events?after={after}&wait=25"),
            None,
            Duration::from_secs(40),
        ) {
            Ok(v) => {
                if announced_down {
                    ctx.log("phone: the bia app's phone service answers again");
                    announced_down = false;
                }
                if new_log(&v) {
                    continue;
                }
                // the app's log restarted (reinstalled): its numbers are lower than ours
                let last = v["last"].as_i64().unwrap_or(0);
                if last < after {
                    save_seq(last);
                    continue;
                }
                let events = v["events"].as_array().cloned().unwrap_or_default();
                // a call that rang and ended while bia was out of reach is only a missed one
                let over = events.iter().rposition(|e| e["type"] == "call" && e["state"] == "idle");
                for (n, mut e) in events.into_iter().enumerate() {
                    let seq = e["seq"].as_i64().unwrap_or(0);
                    if seq <= after {
                        continue;
                    }
                    if e["type"] == "call" && e["state"] != "idle" && over.is_some_and(|o| n < o) && call::active_number().is_none() {
                        ringing_from = chat_id(e["from"].as_str().unwrap_or(""));
                        save_seq(seq);
                        continue;
                    }
                    if let Err(why) = fetch_files(&mut e) {
                        file_tries += 1;
                        if file_tries < FILE_TRIES {
                            ctx.log(format!("phone: the files of an MMS are not here yet ({why}); trying again"));
                            std::thread::sleep(Duration::from_secs(5));
                            break;
                        }
                        // one bad file must not hold back every message after it
                        ctx.log(format!("phone: giving up on the files of an MMS: {why}"));
                        let n = e["files"].as_array().map_or(0, |f| f.len());
                        e["files"] = json!([format!("({n} file(s) of this MMS could not be fetched from the phone)")]);
                    }
                    file_tries = 0;
                    deliver(&ctx, &e, &mut ringing_from, &mut active_from);
                    save_seq(seq);
                }
            }
            Err(e) => {
                if !announced_down {
                    ctx.log(format!("phone: {e}"));
                    announced_down = true;
                }
                std::thread::sleep(Duration::from_secs(5));
            }
        }
    }
}

fn deliver(ctx: &Ctx, e: &Value, ringing_from: &mut String, active_from: &mut String) {
    let seq = e["seq"].as_i64().unwrap_or(0);
    let at = e["at"].as_i64().unwrap_or_else(now);
    match e["type"].as_str().unwrap_or("") {
        "sms" => {
            let chat = chat_id(e["from"].as_str().unwrap_or(""));
            let text = e["text"].as_str().unwrap_or("");
            let id = format!("i{seq}");
            log_line(&chat, "in", &id, text, e["sent_at"].as_i64().unwrap_or(at));
            let from = members::From {
                sender: format!("phone:{chat}"),
                ..Default::default()
            };
            ctx.inbound_by(
                &identity(&chat),
                &format!("phone:{chat}"),
                &id,
                text,
                e["sent_at"].as_i64().unwrap_or(at),
                &from,
            );
        }
        "mms" => {
            // text parts, then one "file: inbox/phone/<chat>/<name>" line per picture/audio/video
            // (the bia app copied them into files/; same form as the other chat buses)
            let chat = chat_id(e["from"].as_str().unwrap_or(""));
            let mut parts: Vec<String> = Vec::new();
            if let Some(t) = e["text"].as_str().filter(|t| !t.trim().is_empty()) {
                parts.push(t.to_string());
            }
            for f in e["files"].as_array().cloned().unwrap_or_default() {
                if let Some(p) = f.as_str() {
                    parts.push(format!(
                        "file: {}",
                        p.trim_start_matches("/home/bia/files/")
                    ));
                }
            }
            if parts.is_empty() {
                parts.push("[MMS with nothing bia can read]".into());
            }
            let text = parts.join("\n");
            let id = format!("i{seq}");
            let sent = e["sent_at"].as_i64().unwrap_or(at);
            log_line(&chat, "in", &id, &text, sent);
            let from = members::From {
                sender: format!("phone:{chat}"),
                ..Default::default()
            };
            ctx.inbound_by(&identity(&chat), &format!("phone:{chat}"), &id, &text, sent, &from);
        }
        "sms_status" if e["state"] == "failed" => {
            let to = chat_id(e["to"].as_str().unwrap_or(""));
            ctx.inbound(
                "system",
                &format!("phone:{to}"),
                "",
                &format!(
                    "[phone] the SMS {} to {to} was not sent: {}",
                    e["id"].as_str().unwrap_or(""),
                    e["error"].as_str().unwrap_or("")
                ),
            );
        }
        "sms_status" if e["state"] == "delivered" => {
            ctx.log(format!(
                "phone: SMS {} delivered to {}",
                e["id"].as_str().unwrap_or(""),
                e["to"].as_str().unwrap_or("")
            ));
        }
        "missed" => {
            let num = chat_id(e["from"].as_str().unwrap_or(""));
            let (chan, who) = if num.is_empty() {
                ("console".to_string(), "a hidden number".to_string())
            } else {
                (format!("phone:{num}"), num)
            };
            ctx.inbound("system", &chan, "", &format!("[missed call] from {who}.{}", if e["busy"] == true { " while you were in another call" } else { ". You can not take calls on this phone; an SMS reaches a mobile number" }));
        }
        "call" => {
            let state = e["state"].as_str().unwrap_or("");
            let prev = e["previous"].as_str().unwrap_or("");
            // a hidden number is a chat too while the call lasts
            let num = Some(chat_id(e["from"].as_str().unwrap_or(""))).filter(|n| !n.is_empty() || !remote()).unwrap_or_else(|| "hidden".into());
            match state {
                "ringing" => {
                    *ringing_from = num.clone();
                    call::RINGING.store(true, std::sync::atomic::Ordering::Relaxed);
                    let langs = call::preparing(&num, None);
                    let expect = match langs.first() {
                        Some(l) => format!("speech is loading for {l} (their language in the addressbook, else the default); "),
                        None => String::new(),
                    };
                    let from = members::From {
                        sender: format!("phone:{num}"),
                        ..Default::default()
                    };
                    ctx.inbound_by(
                        &identity(&num),
                        &format!("phone:{num}"),
                        &format!("c{seq}"),
                        &format!("[incoming call] from {num} — {expect}phone_call_accept(greeting=\"…\") answers it with your first words (required; never say() a greeting after it; lang=… holds the call in that language: say so when you know it, e.g. from the earlier chat; then you hear them and say() speaks into the call; it is a phone call: answer in one or two short sentences: no \"Got it\" or \"One moment\" first), phone_call_hangup() rejects it"),
                        at,
                        &from,
                    );
                }
                "idle" if prev == "ringing" => {
                    call::ended(ctx);
                    let num = if num.is_empty() {
                        ringing_from.clone()
                    } else {
                        num
                    };
                    ctx.inbound(
                        "system",
                        &format!("phone:{num}"),
                        "",
                        &format!("[missed call] from {num}"),
                    );
                    ringing_from.clear();
                }
                // bia called and they never picked up
                "idle" if prev == "dialing" => {
                    call::ended(ctx);
                    let how = match e["reason"].as_str().unwrap_or("") {
                        "busy" => "they are busy",
                        "rejected" => "they rejected the call",
                        "error" => "the call did not go through (a wrong number, or no network)",
                        "local" => "it was ended before they answered",
                        _ => "they did not answer",
                    };
                    ctx.inbound("system", &format!("phone:{num}"), "", &format!("[call ended] {how}; your greeting was not heard"));
                }
                "active" => {
                    let num = if num.is_empty() {
                        ringing_from.clone()
                    } else {
                        num
                    };
                    ctx.log(format!("phone: call active {num}"));
                    if !num.is_empty() {
                        let greets = call::started(ctx, &num);
                        // as on the other buses: the agent paces its statuses by it
                        let ready = if greets {
                            "[call ready] your greeting is playing: wait for [you finished speaking]"
                        } else {
                            "[call ready]"
                        };
                        ctx.inbound("system", &format!("phone:{num}"), "", ready);
                        *active_from = num.clone();
                    }
                }
                "idle" => {
                    ctx.log("phone: call ended");
                    call::ended(ctx);
                    ringing_from.clear();
                    // told already when the sound was gone for too long
                    if !active_from.is_empty() && !call::told_lost() {
                        ctx.inbound(
                            "system",
                            &format!("phone:{active_from}"),
                            "",
                            if e["reason"] == "link" { LINK_LOST } else { "[call ended]" },
                        );
                    }
                    active_from.clear();
                }
                _ => {}
            }
        }
        "ussd" => {
            let code = e["code"].as_str().unwrap_or("");
            let text = e["text"].as_str().or(e["error"].as_str()).unwrap_or("");
            ctx.inbound("system", "console", "", &format!("[ussd {code}] {text}"));
        }
        _ => {}
    }
}

// ---- tools ----

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required})
}

fn status_text() -> ToolResult {
    let s = api("GET", "/status", None, Duration::from_secs(10))?;
    let sig = match (s["signal_level"].as_i64(), s["signal_dbm"].as_i64()) {
        (Some(l), Some(d)) => format!("{l}/4 ({d} dBm)"),
        (Some(l), None) => format!("{l}/4"),
        _ => "unknown".into(),
    };
    Ok(format!(
        "SIM: {} ({}, {}), number {}\nnetwork: {} ({}), {}, {}{}\nsignal: {sig}\nmobile data: {}\ncall: {}{}\nWi-Fi: {}",
        s["sim"].as_str().unwrap_or("?"),
        s["sim_operator"].as_str().unwrap_or(""),
        s["sim_country"].as_str().unwrap_or("").to_uppercase(),
        s["number"].as_str().filter(|n| !n.is_empty()).unwrap_or("unknown"),
        s["network"].as_str().unwrap_or(""),
        s["network_country"].as_str().unwrap_or("").to_uppercase(),
        s["network_type"].as_str().unwrap_or(""),
        s["service"].as_str().unwrap_or(""),
        if s["roaming"].as_bool() == Some(true) { ", roaming" } else { "" },
        if s["data_enabled"].as_bool() == Some(true) { "on" } else { "off" },
        s["call"].as_str().unwrap_or(""),
        s["call_number"].as_str().filter(|n| !n.is_empty()).map(|n| format!(" ({n})")).unwrap_or_default(),
        s["wifi"]["ssid"].as_str().filter(|n| !n.is_empty() && *n != "<unknown ssid>").unwrap_or("not connected"),
    ))
}

fn wifi_text(scan: bool) -> ToolResult {
    let w = api(
        "GET",
        if scan { "/wifi?scan=1" } else { "/wifi" },
        None,
        Duration::from_secs(20),
    )?;
    let mut out = match w["current"].as_str().filter(|s| !s.is_empty()) {
        Some(c) => format!("on Wi-Fi {c} ({})", w["ip"].as_str().unwrap_or("")),
        None if w["enabled"].as_bool() == Some(false) => "Wi-Fi is off".into(),
        None => "not on any Wi-Fi network".into(),
    };
    let nets = w["networks"].as_array().cloned().unwrap_or_default();
    if nets.is_empty() {
        out.push_str("\nno networks in range");
    } else {
        out.push_str("\nin range (signal 0-4):");
        for n in &nets {
            let mut tags = vec![n["security"].as_str().unwrap_or("").to_string()];
            if n["saved"].as_bool() == Some(true) {
                tags.push("saved".into());
            }
            if n["current"].as_bool() == Some(true) {
                tags.push("connected".into());
            }
            out.push_str(&format!(
                "\n  {} — {}/4, {}",
                n["ssid"].as_str().unwrap_or(""),
                n["level"],
                tags.join(", ")
            ));
        }
    }
    let saved: Vec<&str> = w["saved"]
        .as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str()).collect())
        .unwrap_or_default();
    if !saved.is_empty() {
        out.push_str(&format!("\nsaved: {}", saved.join(", ")));
    }
    Ok(out)
}

/// The text a phone camera reads to join a Wi-Fi network (the de-facto WIFI: format).
fn wifi_qr_text(ssid: &str, password: &str) -> String {
    let esc = |s: &str| {
        s.chars().fold(String::new(), |mut o, c| {
            if matches!(c, '\\' | ';' | ',' | ':' | '"') {
                o.push('\\');
            }
            o.push(c);
            o
        })
    };
    if password.is_empty() {
        format!("WIFI:T:nopass;S:{};;", esc(ssid))
    } else {
        format!("WIFI:T:WPA;S:{};P:{};;", esc(ssid), esc(password))
    }
}

/// files/phone/hotspot-qr.png: scanning it joins the hotspot (any chat can carry it).
fn hotspot_qr(ssid: &str, password: &str) -> Result<PathBuf, String> {
    use image::Luma;
    let q = qrcode::QrCode::new(wifi_qr_text(ssid, password).as_bytes())
        .map_err(|e| format!("qr: {e}"))?;
    let img = q
        .render::<Luma<u8>>()
        .min_dimensions(480, 480)
        .quiet_zone(true)
        .build();
    let _ = std::fs::create_dir_all(dir());
    let p = dir().join("hotspot-qr.png");
    img.save(&p)
        .map_err(|e| format!("write {}: {e}", p.display()))?;
    Ok(p)
}

/// Ask a connected phone to change its network, and wait for the outcome: the link breaks and
/// comes back meanwhile, over the new network or, after a failure, the old one.
fn switch_wifi(ssid: &str, body: &Value) -> ToolResult {
    let strip = |e: String| e.trim_start_matches("phone: ").to_string();
    api("POST", "/wifi/switch", Some(body), Duration::from_secs(20)).map_err(strip)?;
    let end = std::time::Instant::now() + Duration::from_secs(200);
    while std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_secs(3));
        let Ok(w) = api("GET", "/wifi", None, Duration::from_secs(20)) else {
            continue;
        };
        let c = &w["change"];
        match c["state"].as_str() {
            Some("ok") => return Ok(format!("the phone joined Wi-Fi {ssid} (address {}) and reaches you from there; Android remembers it", w["ip"].as_str().unwrap_or(""))),
            Some("failed") => {
                let on = w["current"].as_str().filter(|s| !s.is_empty()).map_or("the phone is not on Wi-Fi now".into(), |s| format!("the phone is on {s} now"));
                return Err(format!("{}; {on}", c["error"].as_str().unwrap_or("it did not work")));
            }
            _ => {}
        }
    }
    Err(format!("no word from the phone since it was asked to join {ssid}: web_phone_status shows whether it is back"))
}

fn hotspot_text(h: &Value) -> String {
    let ssid = h["ssid"].as_str().unwrap_or("");
    let pw = h["password"].as_str().unwrap_or("");
    let mut s = format!(
        "hotspot {}: name {ssid}, {}",
        if h["on"].as_bool() == Some(true) {
            "on"
        } else {
            "off"
        },
        if pw.is_empty() {
            "open (no password)".to_string()
        } else {
            format!("password {pw}")
        }
    );
    if h["on"].as_bool() == Some(true) {
        let n = h["clients"].as_array().map(|a| a.len()).unwrap_or(0);
        s.push_str(&format!(", {n} device(s) connected"));
    }
    if !ssid.is_empty() {
        match hotspot_qr(ssid, pw) {
            Ok(p) => s.push_str(&format!(
                "\nQR code to join it: {} — a phone camera scanning it joins at once; send it with say(files=[…]) on any chat, or on the web chat to show it on this phone's screen",
                p.display()
            )),
            Err(e) => s.push_str(&format!("\n(no QR code: {e})")),
        }
    }
    s
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--replay") {
        let path = args.get(1).map(String::as_str).unwrap_or("");
        let gap = args.get(2).and_then(|g| g.parse().ok()).unwrap_or(1.2);
        if let Err(e) = call::replay(path, gap) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    let srv = Server::new("phone", env!("CARGO_PKG_VERSION"))
        .tool(
            "send",
            "Send an SMS from bia's own phone line. chat_id is the number in international form (+34…). Long texts go as several parts; the delivery report is logged. Files are not supported (no MMS yet).",
            obj(json!({
                "chat_id": {"type": "string", "description": "the number, e.g. +34600111222 (phone:… also accepted)"},
                "text": {"type": "string"},
                "files": {"type": "array", "items": {"type": "string"}}
            }), &["chat_id", "text"]),
            |_ctx, a| {
                let to = chat_id(arg_str(&a, "chat_id")?);
                let text = arg_str(&a, "text")?;
                if a["files"].as_array().is_some_and(|f| !f.is_empty()) {
                    return Err("SMS carries text only; this phone can not send files (MMS) yet".into());
                }
                if text.trim().is_empty() {
                    return Err("empty SMS".into());
                }
                // the agent sends a text copy of what bia said in a call: it was spoken, no SMS
                if call::was_spoken(&to, text) {
                    return Ok(format!("spoken in the call with {to}; not sent as SMS, message id call{}", now()));
                }
                // Our own id: the app sends one id only once, so asking again after a lost
                // answer (the app restarting) can never send the SMS twice.
                let id = sms_id();
                let body = json!({"to": to, "text": text, "id": id});
                let mut last_err = String::new();
                // an attempt that may have reached the phone before the link broke
                let mut maybe = false;
                for attempt in 0..5 {
                    if attempt > 0 {
                        std::thread::sleep(Duration::from_secs(4));
                    }
                    match api("POST", "/sms", Some(&body), Duration::from_secs(20)) {
                        Ok(r) => {
                            log_line(&to, "out", &id, text, now());
                            return Ok(format!("SMS to {to} sent ({} part(s)), message id {id}", r["parts"].as_i64().unwrap_or(1)));
                        }
                        Err(e) => {
                            maybe |= !(e.contains("is not connected") || e.contains("no phone is linked"));
                            last_err = e;
                        }
                    }
                }
                if !maybe {
                    return Err(format!("the SMS to {to} was not sent: {}", last_err.trim_start_matches("phone: ")));
                }
                Err(format!("{last_err} — the phone app did not confirm the SMS to {to} (id {id}); it may or may not have gone out. Do not resend at once: phone_status shows when the app answers again, and the delivery report then names this id"))
            },
        )
        .tool("read", "Read receipts (SMS has none).", obj(json!({}), &[]), |_c, _a| Ok(String::new()))
        .tool("typing", "Typing indicator (SMS has none).", obj(json!({}), &[]), |_c, _a| Ok(String::new()))
        .tool("status", "bia's phone line: SIM, carrier, roaming, signal, mobile data, call state, Wi-Fi, hotspot.", obj(json!({}), &[]), |_c, _a| {
            let mut s = status_text()?;
            if remote() {
                s.push_str(&format!("\nthis is a connected phone: SMS both ways, MMS in, {} (web_phone_status: its battery and link)", if api("GET", "/status", None, Duration::from_secs(8)).is_ok_and(|v| v["calls"] == true) { "calls" } else { "no calls (its app does not know its sound card)" }));
            } else if let Ok(h) = api("GET", "/hotspot", None, Duration::from_secs(10)) {
                s.push_str(&format!("\n{}", hotspot_text(&h)));
            }
            Ok(s)
        })
        .tool(
            "call",
            "Call a number from bia's phone line (lang fixes the call's language). It first loads the speech models and voice of the call's language (a few seconds), then dials. Once they answer, their speech arrives on the phone:<number> chat and say() there speaks into the call; answer at once, with no \"Got it\" or \"One moment\" first.",
            obj(
                json!({
                    "chat_id": {"type": "string", "description": "the number, +34…"},
                    "lang": {"type": "string", "description": "the language the call is held in (en, es, ru…): everything they say is heard as this language and say() without lang speaks it. Leave out to detect the language of each phrase, starting from their addressbook language (else the default)."},
                    "greeting": {"type": "string", "description": "required: bia's first words in the call, one short sentence; call them by their name, never by your own (e.g. \"Hi Anna, Milo here.\"). They are made while the call connects and play the moment they pick up; do not say() a greeting again."}
                }),
                &["chat_id", "greeting"],
            ),
            |_c, a| {
                calls_possible()?;
                let to = chat_id(arg_str(&a, "chat_id")?);
                let greet = arg_str_opt(&a, "greeting").map(str::trim).filter(|g| !g.is_empty()).ok_or("greeting is required: bia's first words when they pick up")?.to_string();
                let lang = match arg_str_opt(&a, "lang").filter(|l| !l.trim().is_empty()) {
                    Some(l) => Some(bia_speech::check_call_lang(l)?),
                    None => None,
                };
                if call::active_number().is_some() {
                    return Err("a call is in progress: phone_call_hangup() first".into());
                }
                // the models load before dialling: the first words are heard at once
                call::RINGING.store(true, std::sync::atomic::Ordering::Relaxed);
                let langs = call::preparing(&to, lang.as_deref());
                // the greeting is made while the models load and it rings: it plays the
                // moment they pick up (and warms the voice)
                let _ = call::prepare_greeting(&to, &greet, &call::greeting_lang(&to, lang.as_deref()));
                let waited = call::wait_ready(Duration::from_secs(25));
                if let Err(e) = api("POST", "/call", Some(&json!({"to": to})), Duration::from_secs(10)) {
                    call::RINGING.store(false, std::sync::atomic::Ordering::Relaxed);
                    call::drop_greeting();
                    *call::plan().lock().unwrap() = None;
                    return Err(e);
                }
                let how = match (&lang, langs.first()) {
                    (Some(l), _) => format!(" (the call is held in {l})"),
                    (None, Some(l)) => format!(" (expecting {l}; each phrase's language is detected)"),
                    (None, None) => String::new(),
                };
                let load = if waited >= 1.0 { format!("; speech models loaded in {waited:.0} s first") } else { String::new() };
                Ok(format!("calling {to}{how}{load}; the greeting plays when they pick up"))
            },
        )
        .tool(
            "call_say",
            "Speak text into the active phone call with chat_id (the agent calls this for say() during a call).",
            obj(json!({"chat_id": {"type": "string"}, "text": {"type": "string"}, "lang": {"type": "string"}}), &["chat_id", "text"]),
            |ctx, a| {
                let chat = chat_id(arg_str(&a, "chat_id")?);
                call::say(ctx, &chat, arg_str(&a, "text")?, arg_str_opt(&a, "lang").unwrap_or(""))
            },
        )
        .tool(
            "call_accept",
            "Answer the phone call that is ringing now with greeting, bia's first words (required). It answers once the call's speech models are loaded (up to 20 s) and the greeting's first audio is ready, which plays the moment the line is up, so the caller is heard and greeted at once. lang holds the call in that language.",
            obj(
                json!({
                    "chat_id": {"type": "string"},
                    "lang": {"type": "string", "description": "the language the call is held in (en, es, ru…): everything they say is heard as this language and say() without lang speaks it. Leave out to detect each phrase's language."},
                    "greeting": {"type": "string", "description": "required: bia's first words in the call, one short sentence; call them by their name, never by your own (e.g. \"Hi Anna, Milo here.\"). They are made while the call connects and play the moment it is up; do not say() a greeting again."}
                }),
                &["greeting"],
            ),
            |_c, a| {
            calls_possible()?;
            let greet = arg_str_opt(&a, "greeting").map(str::trim).filter(|g| !g.is_empty()).ok_or("greeting is required: bia's first words in the call")?.to_string();
            let number = call::plan().lock().unwrap().as_ref().map(|p| p.number.clone()).ok_or("no call is ringing")?;
            let mut code = None;
            if let Some(l) = arg_str_opt(&a, "lang").filter(|l| !l.trim().is_empty()) {
                let c = bia_speech::check_call_lang(l)?;
                call::preparing(&number, Some(&c));
                code = Some(c);
            }
            // the greeting is made alongside the models' loading: it warms the voice, and
            // the call is answered once its first audio is there
            let first = call::prepare_greeting(&number, &greet, &call::greeting_lang(&number, code.as_deref()));
            let t = std::time::Instant::now();
            let waited = call::wait_ready(Duration::from_secs(20));
            let _ = first.recv_timeout(Duration::from_secs(10).saturating_sub(t.elapsed()).max(Duration::from_secs(2)));
            let ready = t.elapsed().as_secs_f64();
            if let Err(e) = api("POST", "/answer", None, Duration::from_secs(10)) {
                call::drop_greeting();
                return Err(e);
            }
            Ok(if ready >= 1.0 {
                format!("answered after {ready:.0} s (speech models {waited:.0} s, then the greeting's first audio); the greeting plays now")
            } else {
                "answered; the greeting plays now".into()
            })
        })
        .tool(
            "call_hangup",
            "End the current phone call with goodbye, bia's last words (required): they replace whatever bia is still saying, and the line hangs up the moment they have played (do not say() a goodbye first). For a call that is still ringing it rejects it (goodbye is not said).",
            obj(json!({"goodbye": {"type": "string", "description": "required: bia's last words in the call, one short sentence; call them by their name, never by your own (e.g. \"Bye, talk soon.\")"}}), &["goodbye"]),
            |c, a| {
                calls_possible()?;
                let bye = arg_str_opt(&a, "goodbye").map(str::trim).filter(|g| !g.is_empty()).ok_or("goodbye is required: bia's last words in the call")?.to_string();
                let mut said = false;
                if let Some(n) = call::active_number() {
                    call::leaving(true);
                    call::say(c, &n, &bye, &call::greeting_lang(&n, None))?;
                    said = true;
                }
                let waited = call::wait_spoken(Duration::from_secs(30));
                api("POST", "/hangup", None, Duration::from_secs(10))?;
                Ok(if said { format!("said goodbye and hung up as it ended ({waited:.0} s)") } else { "rejected the ringing call".into() })
            },
        )
        .tool(
            "ussd",
            "Send a USSD code (balance *100#, carrier menus). The network's answer arrives as a [ussd <code>] notice.",
            obj(json!({"code": {"type": "string"}}), &["code"]),
            |_c, a| {
                let code = arg_str(&a, "code")?;
                api("POST", "/ussd", Some(&json!({"code": code})), Duration::from_secs(10))?;
                Ok(format!("sent {code}; the answer arrives as a [ussd {code}] notice"))
            },
        )
        .tool(
            "wifi_list",
            "Wi-Fi networks around bia's phone (scans first, ~4 s) and the one it is on. It is the phone's Wi-Fi, never this computer's (nmcli) unless bia runs on the phone.",
            obj(json!({"scan": {"type": "boolean", "description": "default true; false = last results, instant"}}), &[]),
            |_c, a| wifi_text(a["scan"].as_bool() != Some(false)),
        )
        .tool(
            "wifi_connect",
            "Join a Wi-Fi network with bia's phone: ssid, password (leave out for an open or already saved network), hidden=true for a network that does not broadcast its name. Waits up to 30 s and reports the address or why it failed (wrong password, not in range); after a failure the phone goes back to its earlier network. A connected phone also goes back when it can not reach bia from the new one within a minute (this then takes up to 3 minutes).",
            obj(json!({
                "ssid": {"type": "string", "description": "the network name exactly as wifi_list shows it"},
                "password": {"type": "string"},
                "hidden": {"type": "boolean"}
            }), &["ssid"]),
            |ctx, a| {
                let ssid = arg_str(&a, "ssid")?;
                let body = json!({"ssid": ssid, "password": arg_str_opt(&a, "password").unwrap_or(""), "hidden": a["hidden"].as_bool().unwrap_or(false)});
                ctx.log(format!("wifi: joining {ssid}"));
                if remote() {
                    return switch_wifi(ssid, &body);
                }
                match api("POST", "/wifi/connect", Some(&body), Duration::from_secs(90)) {
                    Ok(r) => Ok(format!("joined Wi-Fi {ssid}: address {}, signal {}/4; Android remembers it", r["ip"].as_str().unwrap_or(""), r["level"])),
                    Err(e) => {
                        let now = api("GET", "/wifi", None, Duration::from_secs(10)).ok()
                            .and_then(|w| w["current"].as_str().filter(|s| !s.is_empty()).map(|s| format!("; the phone is on {s} now")))
                            .unwrap_or_else(|| "; the phone is not on Wi-Fi now".into());
                        Err(format!("{}{now}", e.trim_start_matches("phone: ")))
                    }
                }
            },
        )
        .tool(
            "wifi_forget",
            "Remove a saved Wi-Fi network from bia's phone (it will not join it again by itself).",
            obj(json!({"ssid": {"type": "string"}}), &["ssid"]),
            |_c, a| {
                let ssid = arg_str(&a, "ssid")?;
                api("POST", "/wifi/forget", Some(&json!({"ssid": ssid})), Duration::from_secs(10))?;
                Ok(format!("forgot {ssid}"))
            },
        )
        .tool(
            "hotspot",
            "The Wi-Fi hotspot of the phone bia runs on (not of a connected phone): without arguments shows it (on/off, name, password, devices connected); on=true/false switches it; ssid and password (8-63 characters) rename it or set a new password, open=true removes the password. The phone keeps its own Wi-Fi while sharing it; without Wi-Fi it shares mobile data (mind roaming).",
            obj(json!({
                "on": {"type": "boolean"},
                "ssid": {"type": "string"},
                "password": {"type": "string"},
                "open": {"type": "boolean", "description": "true = no password (anyone can join)"}
            }), &[]),
            |ctx, a| {
                if remote() {
                    return Err("the hotspot of a connected phone can not be managed from here: it is set on the phone itself".into());
                }
                let mut body = json!({});
                for k in ["on", "open"] {
                    if let Some(v) = a[k].as_bool() {
                        body[k] = json!(v);
                    }
                }
                for k in ["ssid", "password"] {
                    if let Some(v) = arg_str_opt(&a, k) {
                        body[k] = json!(v);
                    }
                }
                if body.as_object().is_some_and(|o| o.is_empty()) {
                    return Ok(hotspot_text(&api("GET", "/hotspot", None, Duration::from_secs(10))?));
                }
                let mut shown = body.clone();
                if shown.get("password").is_some() {
                    shown["password"] = json!("***");
                }
                ctx.log(format!("hotspot: {shown}"));
                let r = api("POST", "/hotspot", Some(&body), Duration::from_secs(60))?;
                Ok(hotspot_text(&r))
            },
        )
        .tool(
            "history",
            "SMS exchanged with a number on this phone line, and the transcripts of the calls with it (newest last).",
            obj(json!({"chat_id": {"type": "string"}, "limit": {"type": "integer"}}), &["chat_id"]),
            |_c, a| {
                let chat = chat_id(arg_str(&a, "chat_id")?);
                let n = arg_u32_opt(&a, "limit").unwrap_or(20) as usize;
                let all: Vec<Value> = history().into_iter().filter(|h| h["chat"] == chat.as_str()).collect();
                let lines: Vec<String> = all[all.len().saturating_sub(n)..]
                    .iter()
                    .map(|h| format!("{} {} {}: {}", h["at"], h["id"].as_str().unwrap_or(""), match h["dir"].as_str() { Some("in") => chat.as_str(), Some("call") => "(both sides)", _ => "bia" }, h["text"].as_str().unwrap_or("")))
                    .collect();
                Ok(if lines.is_empty() { format!("no SMS with {chat} yet") } else { lines.join("\n") })
            },
        )
        .tool("chats", "Numbers bia exchanged SMS with, newest first.", obj(json!({}), &[]), |_c, _a| {
            let mut last: Vec<(String, Value)> = Vec::new();
            for h in history() {
                let c = h["chat"].as_str().unwrap_or("").to_string();
                last.retain(|(k, _)| *k != c);
                last.push((c, h));
            }
            last.reverse();
            Ok(if last.is_empty() { "no SMS yet".into() } else {
                last.iter().map(|(c, h)| format!("phone:{c} — {}", h["text"].as_str().unwrap_or("").chars().take(60).collect::<String>())).collect::<Vec<_>>().join("\n")
            })
        });
    srv.run_with(|ctx| {
        std::thread::Builder::new()
            .name("phone-events".into())
            .spawn(move || poll(ctx))
            .ok();
    });
}

#[cfg(test)]
mod tests {
    use super::{chat_id, identity, wifi_qr_text};

    #[test]
    fn wifi_qr() {
        assert_eq!(
            wifi_qr_text("bia-test", "bia-pass-123"),
            "WIFI:T:WPA;S:bia-test;P:bia-pass-123;;"
        );
        assert_eq!(wifi_qr_text("a;b", ""), "WIFI:T:nopass;S:a\\;b;;");
        assert_eq!(
            wifi_qr_text("x", "p:\\\""),
            "WIFI:T:WPA;S:x;P:p\\:\\\\\\\";;"
        );
    }

    #[test]
    fn numbers_become_chat_ids() {
        assert_eq!(chat_id("+34 600-111-222"), "+34600111222");
        assert_eq!(chat_id("0034600111222"), "+34600111222");
        assert_eq!(chat_id("phone:+372 5000 1122"), "+37250001122");
        assert_eq!(chat_id("600111222"), "600111222");
        assert_eq!(chat_id("Movistar"), "Movistar");
    }

    /// Whoever sends an SMS chooses the name it comes from.
    #[test]
    fn a_sender_name_is_nobody_else() {
        for n in ["root", "system", "ROOT", " system "] {
            assert!(identity(&chat_id(n)).starts_with("SMS sender "), "{n}");
        }
        assert_eq!(chat_id("root|web|x\n"), "root_web_x");
        assert_eq!(chat_id("../../root"), "/../root".replace('/', "_"));
        assert_eq!(identity("+34600111222"), "+34600111222");
        assert_eq!(identity("hidden"), "hidden");
    }
}
