//! Voice calls over the daemon's WebSockets: one control socket while the account is on, and a
//! media socket (16 kHz mono PCM both ways) for the call bia is in.

use super::hub::{enc, Hub};
use super::{emit, name_of, s};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::{Message, WebSocket};

type Ws = WebSocket<TcpStream>;

const HEADER: usize = 36;

#[derive(Default, Clone)]
struct Call {
    id: String,
    peer: String,
    incoming: bool,
    /// ringing | dialing | active
    state: String,
    revision: u64,
    accepted: bool,
    /// bia's answer is on its way: the offer goes away because of it
    answering: bool,
    owner_token: String,
    /// what the other side last signalled: busy, rejected, no_response…
    peer_status: String,
    rejected_here: bool,
    media: bool,
    frames_in: u64,
    frames_out: u64,
    peak_in: u16,
}

enum Out {
    Command(Value, mpsc::Sender<Result<Value, String>>),
}

#[derive(Default)]
struct Shared {
    call: Option<Call>,
    last: Option<Call>,
    client_id: String,
    direct_audio: bool,
    connected: bool,
    problem: String,
    commands: Option<mpsc::Sender<Out>>,
    pcm: Option<mpsc::Sender<Vec<u8>>>,
}

fn shared() -> &'static Mutex<Shared> {
    static S: OnceLock<Mutex<Shared>> = OnceLock::new();
    S.get_or_init(Default::default)
}

fn open(hub: &Hub, path: &str) -> Result<Ws, String> {
    let (addr, token) = hub.ensure()?;
    let tcp = TcpStream::connect(&addr).map_err(|e| e.to_string())?;
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(10)));
    let mut req = format!("ws://{addr}/v1/accounts/{}/{path}", enc(hub.account()))
        .into_client_request()
        .map_err(|e| e.to_string())?;
    req.headers_mut().insert(
        "Authorization",
        format!("Bearer {token}").parse().map_err(|_| "bad token")?,
    );
    let (ws, _) = tungstenite::client(req, tcp).map_err(|e| e.to_string())?;
    let _ = ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(10)));
    Ok(ws)
}

/// The next message, None when nothing is there yet.
fn read(ws: &mut Ws) -> Result<Option<Message>, String> {
    match ws.read() {
        Ok(Message::Close(_)) => Err("closed".into()),
        Ok(m) => Ok(Some(m)),
        Err(tungstenite::Error::Io(e))
            if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
        {
            Ok(None)
        }
        Err(e) => Err(e.to_string()),
    }
}

fn write(ws: &mut Ws, v: &Value) -> Result<(), String> {
    ws.send(Message::text(v.to_string()))
        .map_err(|e| e.to_string())
}

/// Keep the control socket open while `on()`.
pub fn run(hub: Arc<Hub>, on: impl Fn() -> bool) {
    let mut nap = Duration::from_secs(1);
    while on() {
        let began = Instant::now();
        let end = control(&hub, &on);
        let gone = {
            let mut g = shared().lock().unwrap();
            g.connected = false;
            g.commands = None;
            g.pcm = None;
            g.call.take()
        };
        if let Some(c) = gone {
            ended(&hub, c, "CONNECTION_LOST");
        }
        if !on() {
            return;
        }
        if let Err(e) = end {
            shared().lock().unwrap().problem = e.clone();
            eprintln!("bia-wechat: calls socket: {e}");
        }
        nap = if began.elapsed() > Duration::from_secs(60) {
            Duration::from_secs(1)
        } else {
            (nap * 2).min(Duration::from_secs(60))
        };
        std::thread::sleep(nap);
    }
}

fn control(hub: &Arc<Hub>, on: &impl Fn() -> bool) -> Result<(), String> {
    let mut ws = open(hub, "calls/socket")?;
    write(
        &mut ws,
        &json!({"type": "call.hello", "supportedProtocolVersions": [3, 4]}),
    )?;
    let (tx, rx) = mpsc::channel();
    shared().lock().unwrap().commands = Some(tx);
    let mut waiting: HashMap<String, mpsc::Sender<Result<Value, String>>> = HashMap::new();
    let mut next = 0u64;
    let mut pinged = Instant::now();
    // the daemon tells everything it has on each change: availability first, the pending offer
    // last. A ringing call it no longer names in between was given up by the caller.
    let mut named = true;
    while on() {
        while let Ok(Out::Command(mut v, reply)) = rx.try_recv() {
            next += 1;
            let id = format!("bia-{next}");
            v["requestId"] = json!(id);
            waiting.insert(id, reply);
            write(&mut ws, &v)?;
        }
        if pinged.elapsed() > Duration::from_secs(25) {
            pinged = Instant::now();
            ws.send(Message::Ping(Default::default()))
                .map_err(|e| e.to_string())?;
        }
        let Some(m) = read(&mut ws)? else { continue };
        let Message::Text(t) = m else { continue };
        let Ok(ev) = serde_json::from_str::<Value>(t.as_str()) else {
            continue;
        };
        match s(&ev, "type") {
            "hello" => {
                {
                    let mut g = shared().lock().unwrap();
                    g.connected = true;
                    g.problem.clear();
                    g.client_id = s(&ev, "clientId").into();
                    g.direct_audio = ev["capabilities"]["directAudio"].as_bool().unwrap_or(false);
                }
                write(
                    &mut ws,
                    &json!({"type": "call.ready", "requestId": "ready", "ready": true,
                    "format": ev["audioFormat"], "scope": {"kind": "all"}}),
                )?;
                if ev["currentOffer"].is_object() {
                    offered(hub, &ev["currentOffer"]);
                }
            }
            "calls.availability" => named = false,
            "call.offered" => {
                named = true;
                offered(hub, &ev["offer"]);
            }
            "call.pending" => {
                if !named && !ev["offer"].is_object() {
                    given_up(hub);
                }
                named = true;
            }
            "call.state" => {
                named = true;
                changed(hub, &ev["call"]);
            }
            "call.peer_status" => {
                let kind = s(&ev["status"], "kind").to_string();
                if let Some(c) = shared()
                    .lock()
                    .unwrap()
                    .call
                    .as_mut()
                    .filter(|c| c.id == s(&ev, "callId"))
                {
                    c.peer_status = kind;
                }
            }
            "command.result" => {
                let ok = s(&ev, "status") != "error";
                if let Some(tx) = waiting.remove(s(&ev, "requestId")) {
                    let _ = tx.send(if ok {
                        Ok(ev.clone())
                    } else {
                        Err(s(&ev, "code").into())
                    });
                } else if !ok {
                    eprintln!("bia-wechat WRN calls are not ready: {}", s(&ev, "code"));
                    shared().lock().unwrap().problem = s(&ev, "code").replace('_', " ");
                }
            }
            "call.error" => return Err(s(&ev, "code").replace('_', " ")),
            _ => {}
        }
    }
    let _ = ws.close(None);
    Ok(())
}

fn event(hub: &Hub, c: &Call, state: &str, reason: &str) {
    emit(
        json!({"event": "call", "state": state, "conversation": c.id, "chat": c.peer,
        "peer": c.peer, "name": name_of(hub, &c.peer), "incoming": c.incoming,
        "accepted": c.accepted, "reason": reason}),
    );
}

fn offered(hub: &Hub, o: &Value) {
    let revision = o["revision"].as_u64().unwrap_or(0);
    let c = {
        let mut g = shared().lock().unwrap();
        match g.call.as_mut() {
            Some(c) if c.id == s(o, "callId") => {
                c.revision = c.revision.max(revision);
                return;
            }
            Some(_) => return,
            None => {}
        }
        let c = Call {
            id: s(o, "callId").into(),
            peer: s(o, "callerId").into(),
            incoming: true,
            state: "ringing".into(),
            revision,
            ..Default::default()
        };
        g.call = Some(c.clone());
        c
    };
    event(hub, &c, "ringing", "");
}

/// The caller stopped ringing, or another device took the call.
fn given_up(hub: &Hub) {
    let c = {
        let mut g = shared().lock().unwrap();
        match g.call.as_ref() {
            Some(c) if c.incoming && !c.accepted && !c.answering && c.state == "ringing" => {
                g.call.take()
            }
            _ => None,
        }
    };
    if let Some(c) = c {
        ended(hub, c, "");
    }
}

fn changed(hub: &Arc<Hub>, v: &Value) {
    let state = s(v, "state");
    let (c, now_active) = {
        let mut g = shared().lock().unwrap();
        let Some(c) = g.call.as_mut() else { return };
        if c.id.is_empty() && s(v, "direction") == "outgoing" {
            // the call bia is placing: its id is known only now
            c.id = s(v, "callId").into();
        }
        if c.id != s(v, "callId") {
            return;
        }
        c.revision = c.revision.max(v["revision"].as_u64().unwrap_or(0));
        if matches!(state, "ended" | "uncertain") {
            let c = g.call.take().unwrap();
            g.pcm = None;
            drop(g);
            return ended(hub, c, "");
        }
        let now = state == "connected" && c.state != "active";
        if state == "connected" {
            c.state = "active".into();
        }
        (c.clone(), now)
    };
    if now_active {
        up(hub, &c);
    }
}

/// The call is connected: bring its audio up, once bia's claim on it has come back too.
fn up(hub: &Arc<Hub>, c: &Call) {
    let token = {
        let mut g = shared().lock().unwrap();
        match g.call.as_mut().filter(|x| x.id == c.id) {
            Some(x) if x.state == "active" && !x.owner_token.is_empty() && !x.media => {
                x.media = true;
                x.accepted = true;
                x.owner_token.clone()
            }
            _ => return,
        }
    };
    let (hub, id) = (hub.clone(), c.id.clone());
    let _ = std::thread::Builder::new()
        .name("wx-media".into())
        .spawn(move || {
            let (tx, rx) = mpsc::channel();
            shared().lock().unwrap().pcm = Some(tx);
            if let Err(e) = media(&hub, &id, &token, &rx) {
                // the call may simply be over
                if shared()
                    .lock()
                    .unwrap()
                    .call
                    .as_ref()
                    .is_some_and(|c| c.id == id)
                {
                    eprintln!("bia-wechat WRN call audio: {e}");
                    let _ = hangup(&hub, "");
                }
            }
        });
}

fn ended(hub: &Hub, c: Call, why: &str) {
    let reason = if !why.is_empty() {
        why.to_string()
    } else if c.rejected_here {
        "REJECTED".into()
    } else {
        match c.peer_status.as_str() {
            "busy" | "rejected" | "no_response" if !c.accepted && !c.incoming => {
                c.peer_status.clone()
            }
            _ => String::new(),
        }
    };
    event(hub, &c, "ended", &reason);
    shared().lock().unwrap().last = Some(c);
}

/// One `WXCM` audio frame: 36-byte header, then PCM16LE.
fn frame(track: u32, generation: u32, seq: u64, micros: u64, pcm: &[u8]) -> Vec<u8> {
    let mut b = Vec::with_capacity(HEADER + pcm.len());
    b.extend_from_slice(b"WXCM");
    b.extend_from_slice(&[3, 1, 0, 0]);
    b.extend_from_slice(&track.to_be_bytes());
    b.extend_from_slice(&generation.to_be_bytes());
    b.extend_from_slice(&seq.to_be_bytes());
    b.extend_from_slice(&micros.to_be_bytes());
    b.extend_from_slice(&(pcm.len() as u32).to_be_bytes());
    b.extend_from_slice(pcm);
    b
}

/// The PCM of an audio frame.
fn audio(b: &[u8]) -> Option<&[u8]> {
    (b.len() > HEADER && &b[..4] == b"WXCM" && b[4] == 3 && b[5] == 1).then(|| &b[HEADER..])
}

fn media(hub: &Hub, id: &str, token: &str, rx: &mpsc::Receiver<Vec<u8>>) -> Result<(), String> {
    let mut ws = open(hub, &format!("calls/{}/media", enc(id)))?;
    let client = shared().lock().unwrap().client_id.clone();
    write(
        &mut ws,
        &json!({"type": "media.attach", "supportedProtocolVersions": [3, 4],
        "clientId": client, "ownerToken": token}),
    )?;
    let mut track: Option<(u32, u32)> = None;
    let (mut seq, mut samples) = (0u64, 0u64);
    loop {
        if !shared()
            .lock()
            .unwrap()
            .call
            .as_ref()
            .is_some_and(|c| c.id == id)
        {
            let _ = ws.close(None);
            return Ok(());
        }
        while let Ok(pcm) = rx.try_recv() {
            let Some((t, gen)) = track else { continue };
            // 20 ms frames
            for part in pcm.chunks(640) {
                let b = frame(t, gen, seq, samples * 1_000_000 / 16_000, part);
                seq += 1;
                samples += part.len() as u64 / 2;
                ws.send(Message::binary(b)).map_err(|e| e.to_string())?;
            }
            if let Some(c) = shared().lock().unwrap().call.as_mut() {
                c.frames_out += 1;
            }
        }
        match read(&mut ws)? {
            Some(Message::Binary(b)) => {
                let Some(pcm) = audio(&b) else { continue };
                let peak = pcm
                    .chunks_exact(2)
                    .map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs())
                    .max()
                    .unwrap_or(0);
                if let Some(c) = shared().lock().unwrap().call.as_mut() {
                    c.frames_in += 1;
                    c.peak_in = c.peak_in.max(peak);
                }
                emit(json!({"event": "call_audio",
                    "pcm": base64::engine::general_purpose::STANDARD.encode(pcm)}));
            }
            Some(Message::Text(t)) => {
                let ev: Value = serde_json::from_str(t.as_str()).unwrap_or(Value::Null);
                match s(&ev, "type") {
                    "media.ready" => {
                        let t = ev["sendTracks"]
                            .as_array()
                            .and_then(|a| a.iter().find(|t| s(t, "media") == "audio"))
                            .ok_or("this call has no audio track to speak on")?;
                        track = start(&mut ws, t)?;
                        let c = shared().lock().unwrap().call.clone();
                        if let Some(c) = c {
                            event(hub, &c, "active", "");
                        }
                    }
                    "track.updated" => {
                        let t = &ev["track"];
                        let same = track.is_some_and(|(id, _)| t["id"].as_u64() == Some(id as u64));
                        if same && s(t, "direction") != "receive" {
                            (seq, samples) = (0, 0);
                            track = start(&mut ws, t)?;
                        }
                    }
                    "call.error" => return Err(s(&ev, "code").replace('_', " ")),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn start(ws: &mut Ws, t: &Value) -> Result<Option<(u32, u32)>, String> {
    let id = t["id"].as_u64().unwrap_or(0) as u32;
    let gen = t["generation"].as_u64().unwrap_or(0) as u32;
    write(
        ws,
        &json!({"type": "track.start", "trackId": id, "generation": gen}),
    )?;
    Ok(Some((id, gen)))
}

// --- what the MCP asks ---

fn command(v: Value) -> Result<Value, String> {
    let tx = {
        let g = shared().lock().unwrap();
        if !g.connected {
            return Err(format!(
                "WeChat calls are not connected{}; check wechat_call_status",
                if g.problem.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", g.problem)
                }
            ));
        }
        g.commands.clone().ok_or("WeChat calls are not connected")?
    };
    let (reply, rx) = mpsc::channel();
    tx.send(Out::Command(v, reply))
        .map_err(|_| "WeChat calls are not connected")?;
    rx.recv_timeout(Duration::from_secs(60))
        .map_err(|_| "WeChat did not answer the call command".to_string())?
}

fn explain(code: &str) -> String {
    match code {
        "busy" => "this WeChat account is already in a call".into(),
        "offer_expired" => "the call is no longer ringing".into(),
        "already_claimed" => "the call was answered elsewhere".into(),
        "unsupported" => "WeChat does not allow this call here".into(),
        "outcome_unknown" => {
            "WeChat did not say whether the call went out; do not redial, check wechat_call_status"
                .into()
        }
        c => c.replace('_', " "),
    }
}

/// Send a command about the current call; a revision that moved meanwhile is tried again.
fn on_call(kind: &str, id: &str) -> Result<Value, String> {
    let mut tries = 0;
    loop {
        let revision = shared()
            .lock()
            .unwrap()
            .call
            .as_ref()
            .filter(|c| c.id == id)
            .map(|c| c.revision)
            .ok_or("the call has ended")?;
        match command(json!({"type": kind, "callId": id, "expectedRevision": revision})) {
            Err(e) if e == "stale" && tries < 3 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(150));
            }
            r => return r.map_err(|e| explain(&e)),
        }
    }
}

fn claimed(hub: &Arc<Hub>, id: &str, r: &Value) {
    let c = {
        let mut g = shared().lock().unwrap();
        let Some(c) = g.call.as_mut().filter(|c| c.id == id) else {
            return;
        };
        c.owner_token = s(r, "ownerToken").into();
        c.accepted |= c.incoming;
        c.clone()
    };
    up(hub, &c);
}

pub fn dial(hub: &Arc<Hub>, peer: &str) -> Result<Value, String> {
    if peer.ends_with("@chatroom") {
        return Err(
            "WeChat calls here are to one person: pass the person's chat, not a group".into(),
        );
    }
    {
        let mut g = shared().lock().unwrap();
        if g.call.is_some() {
            return Err("a call is already on; end it first".into());
        }
        if g.connected && !g.direct_audio {
            return Err("this WeChat login cannot place voice calls".into());
        }
        // before the command: the call's first events can overtake its answer
        g.call = Some(Call {
            peer: peer.into(),
            state: "dialing".into(),
            ..Default::default()
        });
    }
    let r = command(json!({"type": "call.dial", "target": {"kind": "direct", "contactId": peer}, "callType": "voice"}))
        .map_err(|e| {
            let mut g = shared().lock().unwrap();
            if g.call.as_ref().is_some_and(|c| c.id.is_empty()) {
                g.call = None;
            }
            explain(&e)
        })?;
    let id = s(&r, "callId").to_string();
    if let Some(c) = shared()
        .lock()
        .unwrap()
        .call
        .as_mut()
        .filter(|c| c.id.is_empty())
    {
        c.id = id.clone();
    }
    claimed(hub, &id, &r);
    Ok(json!({"chat": peer, "name": name_of(hub, peer)}))
}

fn answering(id: &str, on: bool) {
    if let Some(c) = shared()
        .lock()
        .unwrap()
        .call
        .as_mut()
        .filter(|c| c.id == id)
    {
        c.answering = on;
    }
}

pub fn answer(hub: &Arc<Hub>, chat: &str) -> Result<Value, String> {
    let c = shared()
        .lock()
        .unwrap()
        .call
        .clone()
        .ok_or("no WeChat call is ringing")?;
    if !c.incoming || c.state != "ringing" {
        return Err("no WeChat call is ringing".into());
    }
    if !chat.is_empty() && chat != c.peer {
        return Err(format!("the ringing call is from wechat:{}", c.peer));
    }
    answering(&c.id, true);
    match on_call("call.answer", &c.id) {
        Ok(r) => claimed(hub, &c.id, &r),
        Err(e) => {
            answering(&c.id, false);
            if e == explain("offer_expired") || e == explain("already_claimed") {
                given_up(hub);
            }
            return Err(e);
        }
    }
    Ok(json!({"chat": c.peer}))
}

pub fn hangup(_hub: &Hub, chat: &str) -> Result<Value, String> {
    let c = shared()
        .lock()
        .unwrap()
        .call
        .clone()
        .ok_or("no WeChat call")?;
    if !chat.is_empty() && chat != c.peer {
        return Err(format!("the call is with wechat:{}", c.peer));
    }
    let reject = c.incoming && !c.accepted;
    let kind = match (reject, c.state.as_str()) {
        (true, _) => "call.reject",
        (_, "active") => "call.hangup",
        (_, _) if c.incoming => "call.hangup",
        _ => "call.cancel",
    };
    if reject {
        if let Some(x) = shared().lock().unwrap().call.as_mut() {
            x.rejected_here = true;
        }
    }
    on_call(kind, &c.id)?;
    Ok(json!({"chat": c.peer, "reason": if reject { "REJECTED" } else { "HUNGUP" }}))
}

pub fn status(hub: &Hub) -> Value {
    let (call, last, problem) = {
        let g = shared().lock().unwrap();
        let p = if !g.connected {
            if g.problem.is_empty() {
                "not connected".to_string()
            } else {
                g.problem.clone()
            }
        } else if !g.direct_audio {
            "this WeChat login has no voice calls".into()
        } else {
            g.problem.clone()
        };
        (g.call.clone(), g.last.clone(), p)
    };
    let mut v = json!({"problem": problem});
    if let Some(c) = call {
        v["state"] = json!(c.state);
        v["chat"] = json!(c.peer);
        v["peer"] = json!(c.peer);
        v["name"] = json!(name_of(hub, &c.peer));
        v["incoming"] = json!(c.incoming);
        v["frames_in"] = json!(c.frames_in);
        v["peak_in"] = json!(c.peak_in);
        v["frames_out"] = json!(c.frames_out);
    }
    if let Some(c) = last {
        v["last_frames_in"] = json!(c.frames_in);
        v["last_peak_in"] = json!(c.peak_in);
        v["last_frames_out"] = json!(c.frames_out);
    }
    v
}

/// What bia says, already paced in real time.
pub fn speak(pcm: &str) {
    let tx = shared().lock().unwrap().pcm.clone();
    if let (Some(tx), Ok(b)) = (tx, base64::engine::general_purpose::STANDARD.decode(pcm)) {
        let _ = tx.send(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_carry_pcm() {
        let pcm = [1u8, 0, 2, 0];
        let b = frame(7, 2, 5, 40_000, &pcm);
        assert_eq!(b.len(), HEADER + 4);
        assert_eq!(&b[8..12], &7u32.to_be_bytes());
        assert_eq!(&b[32..36], &4u32.to_be_bytes());
        assert_eq!(audio(&b), Some(&pcm[..]));
        assert_eq!(audio(b"WXCMshort"), None);
    }

    #[test]
    fn an_answered_call_is_not_given_up() {
        // the daemon withdraws the offer before it tells that the call connects
        let hub = Hub::new(std::path::Path::new("/nonexistent"));
        shared().lock().unwrap().call = Some(Call {
            id: "c1".into(),
            peer: "ann".into(),
            incoming: true,
            state: "ringing".into(),
            ..Default::default()
        });
        answering("c1", true);
        given_up(&hub);
        assert!(shared().lock().unwrap().call.is_some());
        answering("c1", false);
        given_up(&hub);
        assert!(shared().lock().unwrap().call.is_none());
    }
}
