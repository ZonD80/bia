//! The WeChat helper: agent-wechat's daemon (`wx serve`, a linked desktop device of the account)
//! behind the JSON lines bia-meta and bia_max.py speak. `bia-mcp-wechat --platform wechat --dir D`
//! is this program; the daemon is its child and keeps its data in D/hub.

mod calls;
mod hub;
mod messages;
mod people;

use hub::{enc, terminal, Hub};
use people::{is_group, name_of};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub(crate) fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

/// The entries of one of the daemon's lists, without its markers of removed ones.
pub(crate) fn items(v: &Value) -> Vec<Value> {
    v["items"]
        .as_array()
        .map(|a| a.iter().filter(|x| x["deleted"] != true).cloned().collect())
        .unwrap_or_default()
}

/// One line to the MCP.
pub(crate) fn emit(v: Value) {
    let mut out = std::io::stdout().lock();
    if writeln!(out, "{v}").and_then(|_| out.flush()).is_err() {
        std::process::exit(0);
    }
}

fn me_slot() -> &'static Mutex<String> {
    static M: OnceLock<Mutex<String>> = OnceLock::new();
    M.get_or_init(Default::default)
}

/// This account's own id.
pub(crate) fn me(hub: &Hub) -> String {
    let known = me_slot().lock().unwrap().clone();
    if !known.is_empty() {
        return known;
    }
    let id = hub
        .get("~")
        .map(|a| s(&a, "ownUsername").to_string())
        .unwrap_or_default();
    *me_slot().lock().unwrap() = id.clone();
    id
}

struct Helper {
    hub: Arc<Hub>,
    dir: PathBuf,
    /// logged in: the event and call sockets are kept up
    on: Arc<AtomicBool>,
    watching: AtomicBool,
    /// the login being waited for; a newer one ends the older wait
    login: AtomicU64,
    error: Mutex<String>,
    rosters: Mutex<HashMap<String, BTreeMap<String, String>>>,
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args
        .iter()
        .position(|a| a == "--dir")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let _ = std::fs::create_dir_all(&dir);
    let h = Arc::new(Helper {
        hub: Arc::new(Hub::new(&dir)),
        dir,
        on: Default::default(),
        watching: Default::default(),
        login: Default::default(),
        error: Default::default(),
        rosters: Default::default(),
    });
    // `stop` of the MCP is a kill: the daemon ends by itself then (--exit-with-parent)
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let Ok(req) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let method = s(&req, "method").to_string();
        if method == "call_pcm" {
            calls::speak(s(&req["params"], "pcm"));
            continue;
        }
        let h = h.clone();
        // a slow upload must not hold up the rest
        let _ = std::thread::Builder::new()
            .name(format!("wx-{method}"))
            .spawn(move || {
                let r = h.handle(&method, &req["params"]);
                if !req["id"].is_null() {
                    emit(match r {
                        Ok(v) => json!({"id": req["id"], "result": v}),
                        Err(e) => json!({"id": req["id"], "error": e}),
                    });
                }
            });
    }
    h.on.store(false, Ordering::SeqCst);
    h.hub.stop();
}

impl Helper {
    fn handle(self: &Arc<Self>, method: &str, p: &Value) -> Result<Value, String> {
        let hub = &self.hub;
        let chat = s(p, "chat");
        let room = enc(chat);
        Ok(match method {
            "login_qr" => self.login_qr()?,
            "status" => self.status(),
            "restore" => self.restore()?,
            "logout" => self.logout()?,
            "send" => messages::send(hub, p)?,
            "edit" => return Err(
                "WeChat messages cannot be edited: send a new message (wechat_send), and within about two minutes wechat_delete_messages can recall the old one".into(),
            ),
            "react" => self.react(chat, s(p, "id"), s(p, "emoji"))?,
            "pat" => {
                let user = if is_group(chat) {
                    people::resolve_member(hub, chat, s(p, "user"))?
                } else {
                    chat.to_string()
                };
                let mut body = json!({"kind": "pat", "threadId": chat, "userId": user});
                if !s(p, "id").is_empty() {
                    body["referenceMessageId"] = messages::find(hub, chat, s(p, "id"))?["id"].clone();
                }
                json!({"ids": [messages::deliver(hub, body, Duration::from_secs(60))?], "name": people::member_name(hub, chat, &user)})
            }
            "delete" => self.delete(chat, p),
            "recent" => json!([]),
            "history" => json!(messages::history(
                hub, chat, p["limit"].as_u64().unwrap_or(30) as usize, s(p, "before"))?),
            "chats" => {
                let limit = p["limit"].as_u64().unwrap_or(50).min(200);
                json!(items(&hub.get(&format!("~/threads?limit={limit}"))?).iter().map(|t| {
                    let unread = t["unreadCount"].as_u64().unwrap_or(0);
                    json!({"chat": s(t, "id"), "title": s(t, "displayName"), "group": s(t, "kind") == "group",
                        "about": if unread > 0 { format!("{unread} unread") } else { String::new() }})
                }).collect::<Vec<_>>())
            }
            "search" => json!(people::search(hub, s(p, "query"), p["limit"].as_u64().unwrap_or(20) as usize)?),
            "resolve" => people::resolve(hub, s(p, "query"))?,
            "members" => {
                let all = self.roster(chat)?;
                json!({"title": name_of(hub, chat), "count": all.len(),
                    "members": all.iter().map(|(id, name)| json!({"id": id, "name": name})).collect::<Vec<_>>()})
            }
            "group_info" => self.group_info(chat)?,
            "rename" => {
                hub.operation("PATCH", &format!("~/groups/{room}"), json!({"name": s(p, "title")}))?;
                people::forget(chat);
                json!({})
            }
            "group_settings" => {
                let text = s(p, "description").trim();
                let path = format!("~/groups/{room}/announcement");
                if text.is_empty() {
                    hub.operation("DELETE", &path, Value::Null)?;
                } else {
                    hub.operation("PUT", &path, json!({"text": text}))?;
                }
                json!({})
            }
            "group_qr" => {
                let (bytes, _) = hub.bytes(&format!("~/groups/{room}/qr-code"))?;
                std::fs::write(s(p, "path"), bytes).map_err(|e| e.to_string())?;
                json!({})
            }
            "create_group" => self.create_group(p)?,
            "add_members" => {
                let ids = self.people(p)?;
                let r = hub.operation("POST", &format!("~/groups/{room}/members"), json!({"members": ids}))?;
                json!({"failed": refused(&r)})
            }
            "remove_member" => {
                let id = people::resolve_member(hub, chat, s(p, "member"))?;
                hub.operation("DELETE", &format!("~/groups/{room}/members"), json!({"members": [id]}))?
            }
            "leave" => hub.operation("POST", &format!("~/groups/{room}/leave"), json!({}))?,
            "block" => {
                let id = people::resolve_id(hub, s(p, "user"))?;
                let c = hub.get(&format!("~/contacts/{}", enc(&id)))?;
                let version = s(&c, "privacyVersion");
                if version.is_empty() {
                    return Err(format!("{id} is not a contact, so WeChat has nothing to block; wechat_ban stops their messages in bia"));
                }
                hub.operation("PATCH", &format!("~/contacts/{}", enc(&id)),
                    json!({"expectedVersion": version, "blocked": p["on"]}))?
            }
            "mute" => hub.operation("PUT", &format!("~/threads/{room}/notifications"),
                json!({"muted": p["seconds"].as_i64().unwrap_or(-1) != 0}))?,
            "pin" => hub.operation("PUT", &format!("~/threads/{room}/pin"), json!({"pinned": p["on"]}))?,
            // WeChat shows typing only in chats with one person
            "typing" if is_group(chat) => json!({}),
            "typing" => hub.send("PUT", &format!("~/threads/{room}/typing"), json!({"active": p["on"]}))?,
            "read" => self.read(chat)?,
            "set_profile" => {
                let mut b = json!({});
                for (from, to) in [("name", "nickname"), ("description", "signature")] {
                    if let Some(v) = p.get(from) {
                        b[to] = v.clone();
                    }
                }
                if b.as_object().is_some_and(|o| !o.is_empty()) {
                    hub.send("PATCH", "~/profile", b)?;
                }
                if !s(p, "photo").is_empty() {
                    let path = Path::new(s(p, "photo"));
                    let mime = match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
                        "png" => "image/png",
                        "webp" => "image/webp",
                        "gif" => "image/gif",
                        _ => "image/jpeg",
                    };
                    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                    hub.put_bytes("~/profile/avatar", mime, bytes)?;
                }
                json!({})
            }
            "send_contact" => {
                let id = people::resolve_id(hub, s(p, "user"))?;
                let body = json!({"kind": "contact_card", "threadId": chat, "contactId": id});
                json!({"ids": [messages::deliver(hub, body, Duration::from_secs(60))?]})
            }
            "add_friend" => {
                let f = people::lookup(hub, s(p, "user"))?;
                if !s(&f, "contactId").is_empty() {
                    return Err(format!("{} is already a contact: wechat:{}", s(&f, "displayName"), s(&f, "contactId")));
                }
                if s(&f, "recipientRef").is_empty() {
                    return Err("WeChat does not let this person be added from here".into());
                }
                hub.operation("POST", "~/contact-requests",
                    json!({"recipientRef": f["recipientRef"], "message": s(p, "message")}))?;
                json!({"name": s(&f, "displayName")})
            }
            "friend_requests" => json!(requests(hub)?),
            "accept_friend" => {
                let q = s(p, "id");
                let r = requests(hub)?.into_iter()
                    .find(|r| s(r, "id") == q || s(r, "peer") == q || s(r, "name").eq_ignore_ascii_case(q))
                    .ok_or_else(|| format!("no friend request from {q}; see wechat_friend_requests"))?;
                hub.operation("POST", &format!("~/contact-requests/{}/accept", enc(s(&r, "id"))),
                    json!({"expectedVersion": r["version"]}))?;
                r
            }
            "download" => messages::download(hub, s(p, "ref"), Path::new(s(p, "path")))?,
            "call_status" => calls::status(hub),
            "call_start" => {
                // an id works as it is; WeChat itself says when it is nobody
                let id = match people::resolve_id(hub, chat) {
                    Ok(id) => id,
                    Err(_) if !chat.contains(' ') => chat.to_string(),
                    Err(e) => return Err(e),
                };
                calls::dial(hub, &id)?
            }
            "call_accept" => calls::answer(hub, chat)?,
            "call_hangup" => calls::hangup(hub, chat)?,
            _ => return Err(format!("WeChat has no {} here", method.replace('_', " "))),
        })
    }

    // --- the account ---

    fn state(&self, st: &str, error: &str) -> Value {
        let id = me(&self.hub);
        json!({"state": st, "id": id, "name": self.own_name(), "error": error})
    }

    fn own_name(&self) -> String {
        self.hub
            .get("~/profile")
            .map(|v| s(&v, "nickname").to_string())
            .unwrap_or_default()
    }

    fn status(&self) -> Value {
        let error = self.error.lock().unwrap().clone();
        match self.hub.get("~") {
            Ok(a) if a["authenticated"] == true => {
                let st = if s(&a, "connection") == "online" {
                    "ready"
                } else {
                    "reconnecting"
                };
                self.state(st, &error)
            }
            // the login is kept, and the daemon is on its way back to WeChat with it
            Ok(a) if s(&a, "connection") == "reconnecting" => self.state("reconnecting", &error),
            Ok(_) => json!({"state": "logged_out", "error": error}),
            Err(e) => json!({"state": "error", "error": e}),
        }
    }

    /// Show a QR and wait for its scan in the background.
    fn login_qr(self: &Arc<Self>) -> Result<Value, String> {
        self.hub.create_account()?;
        if self.back_by_itself(Duration::from_secs(20))? {
            self.start();
            return Ok(self.state("ready", ""));
        }
        let mine = self.login.fetch_add(1, Ordering::SeqCst) + 1;
        self.error.lock().unwrap().clear();
        // the daemon keeps its event log over a logout: this login hears only what comes from here
        let from = self
            .hub
            .get("~/events?newest=true&limit=1")
            .ok()
            .and_then(|v| items(&v).last().map(|e| s(e, "cursor").to_string()))
            .unwrap_or_default();
        let op = self.hub.send(
            "POST",
            "~/auth/login",
            json!({"strategy": "qr", "computerName": "bia",
            "timeoutSeconds": 900, "qrRefresh": {"mode": "auto", "maxRefreshes": 3}}),
        )?;
        let path = format!("~/account-operations/{}", enc(s(&op, "id")));
        let (tx, rx) = std::sync::mpsc::channel();
        let h = self.clone();
        let _ = std::thread::Builder::new()
            .name("wx-login".into())
            .spawn(move || h.follow_login(&path, mine, &from, tx));
        rx.recv_timeout(Duration::from_secs(100))
            .map_err(|_| "WeChat gave no QR code; try again".to_string())?
    }

    fn follow_login(
        self: &Arc<Self>,
        path: &str,
        mine: u64,
        from: &str,
        tx: std::sync::mpsc::Sender<Result<Value, String>>,
    ) {
        let (mut shown, mut scanned, mut lan) = (0, false, false);
        let mut told = Instant::now();
        let mut lost = 0;
        while self.login.load(Ordering::SeqCst) == mine {
            std::thread::sleep(Duration::from_millis(500));
            let op = match self.hub.get(path) {
                Ok(v) => v,
                Err(e) => {
                    lost += 1;
                    if lost > 20 {
                        let _ = tx.send(Err(e.clone()));
                        return self.login_failed(&e);
                    }
                    continue;
                }
            };
            lost = 0;
            let r = &op["result"];
            let st = s(&op, "state");
            let n = r["qrGeneration"].as_u64().unwrap_or(0);
            if r["qrAvailable"] == true && n != shown {
                if let Ok((png, _)) = self.hub.bytes(&format!("{path}/qr?generation={n}")) {
                    shown = n;
                    let file = self.dir.join("login-qr.png");
                    if std::fs::write(&file, png).is_ok() {
                        emit(json!({"event": "qr", "png": file}));
                    }
                    let _ = tx.send(Ok(json!({"state": "waiting_qr"})));
                }
            }
            // the web app takes a QR older than two minutes for a leftover: this one still counts
            if st == "awaiting_scan"
                && shown == n
                && n > 0
                && told.elapsed() > Duration::from_secs(45)
            {
                told = Instant::now();
                emit(json!({"event": "qr", "png": self.dir.join("login-qr.png")}));
            }
            if st == "awaiting_approval" && !scanned {
                scanned = true;
                emit(
                    json!({"event": "login_step", "text": "the QR was scanned: now confirm the login in the WeChat app on that phone"}),
                );
            }
            if s(r, "lanChallenge") == "waiting_for_phone" && !lan {
                lan = true;
                emit(
                    json!({"event": "login_step", "text": "WeChat wants the phone to reach this computer over the local network before it approves the login: put the phone on the same Wi-Fi or network as bia's computer (it tries ports 8050-8100). When the computer is far away, a VPN between them does it"}),
                );
            }
            if !terminal(st) {
                continue;
            }
            let _ = std::fs::remove_file(self.dir.join("login-qr.png"));
            if st == "succeeded" {
                me_slot().lock().unwrap().clear();
                let _ = std::fs::write(self.cursor(), if from.is_empty() { "0" } else { from });
                let v = self.state("ready", "");
                emit(json!({"event": "logged_in", "id": v["id"], "name": v["name"]}));
                self.start();
                let _ = tx.send(Ok(v));
                return;
            }
            let why = match (st, s(r, "hint")) {
                (_, h) if !h.is_empty() => h.to_string(),
                ("expired", _) => {
                    "nobody scanned the QR in time; call wechat_login for a new one".into()
                }
                _ => format!("{}{}", st.replace('_', " "), hub::reason(&op)),
            };
            let _ = tx.send(Err(why.clone()));
            return self.login_failed(&why);
        }
    }

    fn login_failed(&self, why: &str) {
        *self.error.lock().unwrap() = why.to_string();
        emit(json!({"event": "status", "state": "error", "error": why, "login": true}));
    }

    /// Whether the account is on, giving a daemon that reconnects with the kept login the time
    /// to do it. Asking it to log in meanwhile would hold that up.
    fn back_by_itself(&self, wait: Duration) -> Result<bool, String> {
        let end = Instant::now() + wait;
        loop {
            let a = self.hub.get("~")?;
            if a["authenticated"] == true {
                return Ok(true);
            }
            if s(&a, "connection") != "reconnecting" || Instant::now() > end {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    fn restore(self: &Arc<Self>) -> Result<Value, String> {
        // tests: agent-wechat's call fixture has calls but no login
        if std::env::var_os("BIA_WECHAT_CALLS_ONLY").is_some() {
            self.start();
            return Ok(json!({"state": "ready", "name": "test"}));
        }
        // only a daemon that knows no account means logged out: any other error may pass
        if self.hub.find("~")?.is_none() {
            return Ok(json!({"state": "logged_out"}));
        }
        let mut on = self.back_by_itself(Duration::from_secs(60))?;
        let end = Instant::now() + Duration::from_secs(130);
        while !on {
            let op = self.hub.send(
                "POST",
                "~/auth/login",
                json!({"strategy": "saved-device", "allowQr": false, "computerName": "bia", "timeoutSeconds": 120}),
            );
            let op = match op {
                Ok(op) => op,
                // a daemon that just started connects the account by itself: wait for that
                Err(e) if e.contains("in progress") && Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(500));
                    on = self.hub.get("~")?["authenticated"] == true;
                    continue;
                }
                Err(e) => return Err(e),
            };
            let op = self.hub.poll(
                &format!("~/account-operations/{}", enc(s(&op, "id"))),
                Duration::from_secs(130),
                |v| terminal(s(v, "state")),
            )?;
            match s(&op, "state") {
                "succeeded" => on = true,
                "needs_login" | "rejected" => {
                    return Ok(json!({"state": "logged_out", "error": hub::reason(&op).trim()}))
                }
                // the daemon goes on trying: be there when it succeeds
                st => {
                    self.start();
                    return Ok(json!({"state": st, "error": hub::reason(&op).trim()}));
                }
            }
        }
        self.start();
        let end = Instant::now() + Duration::from_secs(40);
        loop {
            let v = self.status();
            if v["state"] == "ready" || Instant::now() > end {
                return Ok(v);
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    fn logout(&self) -> Result<Value, String> {
        self.on.store(false, Ordering::SeqCst);
        self.login.fetch_add(1, Ordering::SeqCst);
        let r = self.hub.operation("POST", "~/logout", json!({}));
        if let Err(e) = r {
            // WeChat not reachable: at least this computer forgets the login
            self.hub.send("POST", "~/auth/logout-local", json!({}))?;
            eprintln!("bia-wechat WRN logout: {e}; the login was removed on this computer only");
        }
        me_slot().lock().unwrap().clear();
        let _ = std::fs::remove_file(self.cursor());
        self.hub.stop();
        Ok(json!({}))
    }

    /// Hold the event and call sockets while the account is on.
    fn start(self: &Arc<Self>) {
        self.on.store(true, Ordering::SeqCst);
        if self.watching.swap(true, Ordering::SeqCst) {
            return;
        }
        let h = self.clone();
        let _ = std::thread::Builder::new()
            .name("wx-events".into())
            .spawn(move || h.watch());
        let (hub, on) = (self.hub.clone(), self.on.clone());
        let _ = std::thread::Builder::new()
            .name("wx-calls".into())
            .spawn(move || {
                calls::run(hub, || on.load(Ordering::SeqCst));
            });
    }

    // --- what the account hears ---

    fn cursor(&self) -> PathBuf {
        self.dir.join("cursor")
    }

    fn watch(self: &Arc<Self>) {
        let mut nap = Duration::from_secs(1);
        while self.on.load(Ordering::SeqCst) {
            let after = std::fs::read_to_string(self.cursor())
                .ok()
                .filter(|c| !c.is_empty());
            let began = Instant::now();
            let r = self
                .hub
                .follow(Some(after.as_deref().unwrap_or("0")), |id, ev| {
                    if !self.on.load(Ordering::SeqCst) {
                        return;
                    }
                    self.heard(&ev);
                    if !id.is_empty() {
                        let _ = std::fs::write(self.cursor(), id);
                    }
                });
            if !self.on.load(Ordering::SeqCst) {
                break;
            }
            match r {
                Err(e) if e == "event_cursor_expired" => {
                    let newest = self
                        .hub
                        .get("~/threads?limit=1")
                        .map(|v| s(&v, "asOfEventCursor").to_string());
                    let _ = std::fs::write(self.cursor(), newest.unwrap_or_default());
                    self.catch_up();
                    continue;
                }
                Err(e) => eprintln!("bia-wechat: events: {e}"),
                Ok(()) => {}
            }
            nap = if began.elapsed() > Duration::from_secs(30) {
                Duration::from_secs(1)
            } else {
                (nap * 2).min(Duration::from_secs(30))
            };
            std::thread::sleep(nap);
        }
        self.watching.store(false, Ordering::SeqCst);
    }

    /// The event log no longer reaches back: offer the newest messages of the recent chats; the
    /// MCP keeps those it has not delivered.
    fn catch_up(&self) {
        let mut all = Vec::new();
        for t in self
            .hub
            .get("~/threads?limit=50")
            .map(|v| items(&v))
            .unwrap_or_default()
        {
            if t["unreadCount"].as_u64().unwrap_or(0) > 0 {
                all.extend(messages::history(&self.hub, s(&t, "id"), 50, "").unwrap_or_default());
            }
        }
        all.retain(wanted);
        emit(json!({"event": "backlog", "messages": all}));
    }

    fn heard(self: &Arc<Self>, ev: &Value) {
        let d = &ev["data"];
        match s(ev, "kind") {
            "message.committed" if s(d, "direction") != "outgoing" => {
                let m = match self
                    .hub
                    .get(&format!("~/messages/{}", enc(s(d, "messageId"))))
                {
                    Ok(m) => m,
                    Err(e) => {
                        eprintln!("bia-wechat WRN a message could not be read: {e}");
                        return;
                    }
                };
                let mut row = messages::row(&self.hub, &m);
                if is_group(s(d, "threadId")) && row["admin"] == true {
                    self.members_changed(s(d, "threadId"));
                }
                if !wanted(&row) {
                    return;
                }
                if s(d, "origin") == "live" {
                    row["event"] = json!("message");
                    emit(row);
                } else {
                    emit(json!({"event": "backlog", "messages": [row]}));
                }
            }
            "message.recalled" if !matches!(s(d, "origin"), "local_recall" | "catchup") => {
                emit(json!({"event": "delete", "chat": s(d, "threadId"), "id": s(d, "serverId")}));
            }
            "group.updated" => {
                let room = [s(d, "groupId"), s(d, "id")]
                    .into_iter()
                    .find(|x| !x.is_empty())
                    .unwrap_or("")
                    .to_string();
                people::forget(&room);
                self.members_changed(&room);
            }
            "contact.updated" => people::forget(s(d, "contactId")),
            "friend_request.updated" => self.friend_request(),
            "account.updated" | "account.connection" => {
                let gone =
                    s(d, "authentication") == "logged_out" || s(d, "state") == "auth_required";
                let out = gone && self.hub.get("~").is_ok_and(|a| a["authenticated"] != true);
                if out && self.on.swap(false, Ordering::SeqCst) {
                    let why = match d["serviceCode"].as_i64() {
                        Some(c) => format!("WeChat ended the session, code {c}"),
                        None => "WeChat ended the session; the phone may have removed this device"
                            .into(),
                    };
                    *self.error.lock().unwrap() = why.clone();
                    emit(json!({"event": "logged_out", "reason": why}));
                }
            }
            _ => {}
        }
    }

    fn friend_request(&self) {
        static TOLD: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
        for r in requests(&self.hub).unwrap_or_default() {
            if TOLD
                .lock()
                .unwrap()
                .insert(format!("{} {}", s(&r, "id"), r["ts"]))
            {
                emit(
                    json!({"event": "friend_request", "id": r["peer"], "name": r["name"], "text": r["message"]}),
                );
            }
        }
    }

    fn roster(&self, room: &str) -> Result<BTreeMap<String, String>, String> {
        let now: BTreeMap<String, String> = people::members(&self.hub, room)?
            .iter()
            .map(|m| (s(m, "id").to_string(), s(m, "displayName").to_string()))
            .collect();
        self.rosters
            .lock()
            .unwrap()
            .insert(room.into(), now.clone());
        Ok(now)
    }

    /// Who came and went since the group was last listed.
    fn members_changed(&self, room: &str) {
        let Some(was) = self.rosters.lock().unwrap().get(room).cloned() else {
            return;
        };
        let Ok(now) = self.roster(room) else { return };
        if was.is_empty() || now.is_empty() {
            return;
        }
        let (title, own) = (name_of(&self.hub, room), me(&self.hub));
        let tell = |op: &str, id: &String, name: &String| {
            emit(
                json!({"event": "member", "chat": room, "title": title, "op": op,
                "id": id, "name": name, "me": *id == own}),
            );
        };
        now.iter()
            .filter(|(id, _)| !was.contains_key(*id))
            .for_each(|(i, n)| tell("join", i, n));
        was.iter()
            .filter(|(id, _)| !now.contains_key(*id))
            .for_each(|(i, n)| tell("leave", i, n));
    }

    // --- chats ---

    /// Everything up to now is read: WeChat keeps one mark per chat.
    fn read(&self, chat: &str) -> Result<Value, String> {
        let path = format!("~/threads/{}", enc(chat));
        let mut tries = 0;
        loop {
            let t = self.hub.get(&path)?;
            if t["unreadCount"].as_u64() == Some(0) {
                return Ok(json!({}));
            }
            // a message that arrives meanwhile moves the version
            match self.hub.send(
                "POST",
                &format!("{path}/read-state"),
                json!({"expectedVersion": t["readStateVersion"]}),
            ) {
                Ok(_) => return Ok(json!({})),
                Err(e) if tries >= 3 => return Err(e),
                Err(_) => tries += 1,
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn delete(&self, chat: &str, p: &Value) -> Value {
        let (mut done, mut failed) = (Vec::new(), Vec::new());
        for id in p["ids"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            let r = if p["everyone"] == false {
                Err("removing a message only for this account is not possible here".to_string())
            } else {
                messages::recall(&self.hub, chat, id)
            };
            match r {
                Ok(()) => done.push(id),
                Err(e) => failed.push(format!("{id}: {e}")),
            }
        }
        json!({"deleted": done, "failed": failed})
    }

    /// WeChat has no reactions: the emoji goes as a reply that quotes the message, and taking it
    /// back recalls that reply.
    fn react(&self, chat: &str, id: &str, emoji: &str) -> Result<Value, String> {
        let file = self.dir.join("reactions.json");
        static LOCK: Mutex<()> = Mutex::new(());
        let key = format!("{chat} {id}");
        let load = || -> Vec<(String, String)> {
            std::fs::read(&file)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default()
        };
        if emoji.is_empty() {
            let sent = load()
                .into_iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| v)
                .ok_or("bia has no emoji reply on this message")?;
            messages::recall(&self.hub, chat, &sent)?;
            let _g = LOCK.lock().unwrap();
            let mut all = load();
            all.retain(|(k, _)| *k != key);
            let _ = std::fs::write(&file, json!(all).to_string());
            return Ok(json!({}));
        }
        let r = messages::send(
            &self.hub,
            &json!({"chat": chat, "text": emoji, "reply_to": id}),
        )?;
        let sent = r["ids"][0].as_str().unwrap_or("").to_string();
        let _g = LOCK.lock().unwrap();
        let mut all = load();
        all.retain(|(k, _)| *k != key);
        all.push((key, sent));
        let extra = all.len().saturating_sub(300);
        all.drain(..extra);
        let _ = std::fs::write(&file, json!(all).to_string());
        Ok(r)
    }

    fn people(&self, p: &Value) -> Result<Vec<String>, String> {
        p["members"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|m| people::resolve_id(&self.hub, m))
            .collect()
    }

    fn create_group(&self, p: &Value) -> Result<Value, String> {
        let ids = self.people(p)?;
        if ids.len() < 2 {
            return Err("a WeChat group needs at least two other people".into());
        }
        let r = self.hub.operation(
            "POST",
            "~/groups",
            json!({"members": ids, "name": s(p, "title")}),
        )?;
        let failed = refused(&r);
        let warning = if failed.is_empty() {
            String::new()
        } else {
            format!("not added: {}", failed.join(", "))
        };
        Ok(json!({"chat": s(&r, "groupId"), "warning": warning}))
    }

    fn group_info(&self, room: &str) -> Result<Value, String> {
        let path = format!("~/groups/{}", enc(room));
        // the saved list can be partial; an old one is better than none
        let _ = self
            .hub
            .operation("POST", &format!("{path}/members/refresh"), json!({}));
        let g = self.hub.get(&path)?;
        let owner = s(&g, "ownerId");
        let admins: Vec<&str> = g["administratorIds"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let own = me(&self.hub);
        let members: Vec<Value> = people::members(&self.hub, room)?.iter().map(|m| {
            let id = s(m, "id");
            let role = if id == owner { "owner" } else if admins.contains(&id) { "admin" } else { "member" };
            json!({"id": id, "name": s(m, "displayName"), "username": s(m, "alias"), "role": role})
        }).collect();
        let settings = if s(&g, "announcement").is_empty() {
            vec![]
        } else {
            vec![format!("announcement: {}", s(&g, "announcement"))]
        };
        Ok(
            json!({"title": s(&g, "displayName"), "kind": "group", "settings": settings, "members": members,
            "you_admin": own == owner || admins.contains(&own.as_str()),
            "note": if g["isInGroup"] == false { "bia is no longer in this group" } else { "" }}),
        )
    }
}

/// What reaches the model: not bia's own messages, WeChat's notices, call records (the call
/// events tell those) or a pat between two others.
fn wanted(row: &Value) -> bool {
    row["me"] != true && row["admin"] != true && row["call"] != true && row["pat_me"] != false
}

/// Members a group change did not take.
fn refused(r: &Value) -> Vec<String> {
    r["members"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["status"].as_i64().unwrap_or(0) != 0)
        .map(|m| {
            [s(m, "nickname"), s(m, "username")]
                .into_iter()
                .find(|x| !x.is_empty())
                .unwrap_or("someone")
                .to_string()
        })
        .chain(
            r["unconfirmedMembers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m.as_str().map(String::from)),
        )
        .collect()
}

/// People who asked to be bia's contact and wait for an answer.
fn requests(hub: &Hub) -> Result<Vec<Value>, String> {
    let v = hub.get("~/contact-requests?actionable=true&direction=incoming&limit=50")?;
    Ok(items(&v)
        .iter()
        .filter(|r| r["actionable"] == true)
        .map(|r| {
            json!({"id": s(r, "id"), "peer": s(r, "peerId"), "name": s(r, "displayName"),
            "message": s(r, "message"), "ts": r["updatedAt"], "version": s(r, "version")})
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_reaches_the_model() {
        assert!(wanted(&json!({"text": "hi"})));
        assert!(wanted(&json!({"pat_me": true})));
        assert!(!wanted(&json!({"pat_me": false})));
        assert!(!wanted(&json!({"call": true})));
        assert!(!wanted(&json!({"admin": true})));
        let r = json!({"members": [{"nickname": "Ann", "status": 0}, {"username": "bo", "status": 3}], "unconfirmedMembers": ["cy"]});
        assert_eq!(refused(&r), ["bo", "cy"]);
        assert_eq!(
            items(&json!({"items": [{"id": 1}, {"deleted": true}]})).len(),
            1
        );
    }
}
