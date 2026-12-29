//! Ferogram client: auth, messaging, bans, update loop (+ call command pump).

use crate::calls::{self, CallCmd};
use bia_mcp::Ctx;
use ferogram::reactions::InputReactions;
use ferogram::tl;
use ferogram::update::Update;
use ferogram::{
    BinaryFileBackend, Client, CodeDelivery, ExponentialBackoff, InputMessage, LoginToken,
    PasswordToken, SendCodeOutcome, SessionBackend, ShutdownToken, SignInError,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Recent inbound message id → chat id. Private-chat DeleteMessages updates have
/// no peer; we need this to route `[deleted]` notices to the right channel.
const MSG_INDEX_CAP: usize = 4000;
/// Suppress delete notices for ids we just removed via telegram_delete_messages.
const SELF_DELETE_SUPPRESS: Duration = Duration::from_secs(120);

/// Cap catch-up so a long offline stretch cannot flood the model.
const CATCHUP_MAX_DIALOGS: i32 = 100;
const CATCHUP_MAX_PER_CHAT: i32 = 50;
const CATCHUP_MAX_TOTAL: usize = 150;

/// Unread catch-up runs once per healthy connection; reset on drop/reconnect.
static CATCHUP_DONE: AtomicBool = AtomicBool::new(false);

/// Telegram app credentials, compiled in from the build environment (repo `.env`,
/// read by builders/build.sh) so they ship in the binary but never in git.
/// The steps of a login under way (a reconnect keeps them).
const LOGIN_PHASES: [&str; 5] = [
    "waiting_code",
    "waiting_email",
    "waiting_email_code",
    "waiting_password",
    "waiting_qr",
];

pub const API_ID: i32 = parse_api_id(env!(
    "BIA_TG_API_ID",
    "set BIA_TG_API_ID in .env (see .env.example)"
));
pub const API_HASH: &str = env!(
    "BIA_TG_API_HASH",
    "set BIA_TG_API_HASH in .env (see .env.example)"
);

const fn parse_api_id(s: &str) -> i32 {
    let b = s.as_bytes();
    assert!(!b.is_empty(), "BIA_TG_API_ID is empty");
    let mut i = 0;
    let mut n: i32 = 0;
    while i < b.len() {
        assert!(b[i].is_ascii_digit(), "BIA_TG_API_ID must be a number");
        n = n * 10 + (b[i] - b'0') as i32;
        i += 1;
    }
    n
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Cfg {
    #[serde(default)]
    pub phone: String,
}

struct AuthPending {
    login: Option<LoginToken>,
    password: Option<PasswordToken>,
    /// a code went to this address to verify it as the login email (`submit_email`)
    email_setup: Option<String>,
}

struct Inner {
    client: Option<Client>,
    shutdown: Option<ShutdownToken>,
    ctx: Option<Ctx>,
    auth: AuthPending,
    banned: HashSet<i64>,
    phase: String,
    call_tx: Option<mpsc::UnboundedSender<CallCmd>>,
    /// Bumped when a connection is replaced so a dying update loop cannot clear the new one.
    generation: u64,
    /// After logout, do not auto-reconnect until login/restore.
    suppress_reconnect: bool,
}

struct MsgIndex {
    map: HashMap<i32, i64>,
    order: VecDeque<i32>,
}

impl MsgIndex {
    fn note(&mut self, msg_id: i32, chat_id: i64) {
        if msg_id == 0 || chat_id == 0 {
            return;
        }
        if self.map.insert(msg_id, chat_id).is_none() {
            self.order.push_back(msg_id);
        }
        while self.order.len() > MSG_INDEX_CAP {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
    }

    fn chat_of(&self, msg_id: i32) -> Option<i64> {
        self.map.get(&msg_id).copied()
    }

    fn forget(&mut self, ids: &[i32]) {
        for id in ids {
            self.map.remove(id);
        }
    }
}

pub struct Tg {
    inner: Mutex<Inner>,
    /// Inbound message id → chat (for delete updates without a peer).
    msg_index: Mutex<MsgIndex>,
    /// Ids we deleted via the tool; drop matching Update::MessageDeleted echoes.
    self_deletes: Mutex<HashMap<i32, Instant>>,
    connect_lock: Mutex<()>,
    reconnecting: AtomicBool,
    rt: tokio::runtime::Runtime,
}

impl Tg {
    pub fn global() -> &'static Tg {
        static G: OnceLock<Tg> = OnceLock::new();
        G.get_or_init(|| {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("tg-tokio")
                .build()
                .expect("tokio runtime");
            let tg = Tg {
                inner: Mutex::new(Inner {
                    client: None,
                    shutdown: None,
                    ctx: None,
                    auth: AuthPending {
                        login: None,
                        password: None,
                        email_setup: None,
                    },
                    banned: read_bans(),
                    phase: "disconnected".into(),
                    call_tx: None,
                    generation: 0,
                    suppress_reconnect: false,
                }),
                msg_index: Mutex::new(MsgIndex {
                    map: HashMap::new(),
                    order: VecDeque::new(),
                }),
                self_deletes: Mutex::new(HashMap::new()),
                connect_lock: Mutex::new(()),
                reconnecting: AtomicBool::new(false),
                rt,
            };
            tg.ensure_health_supervisor();
            tg
        })
    }

    pub fn block_on<F: std::future::Future>(&self, f: F) -> F::Output {
        self.rt.block_on(f)
    }

    pub fn set_ctx(&self, ctx: Ctx) {
        self.inner.lock().unwrap().ctx = Some(ctx.clone());
        // messages that arrived before the agent link existed
        let held: Vec<_> = held_inbound()
            .lock()
            .map(|mut h| std::mem::take(&mut *h))
            .unwrap_or_default();
        for (identity, channel, id, text, issued, from) in held {
            ctx.inbound_by(&identity, &channel, &id, &text, issued, &from);
        }
    }

    pub fn ctx_clone(&self) -> Option<Ctx> {
        self.inner.lock().unwrap().ctx.clone()
    }

    pub fn phase(&self) -> String {
        self.inner.lock().unwrap().phase.clone()
    }

    pub fn client(&self) -> Result<Client, String> {
        self.inner
            .lock()
            .unwrap()
            .client
            .clone()
            .ok_or_else(|| "telegram client not connected; call restore or login".into())
    }

    fn set_phase(&self, p: &str) {
        self.inner.lock().unwrap().phase = p.into();
    }

    /// Connected, but the session is not logged in: waiting_phone, unless a login is under
    /// way (a reconnect in the middle of one must not reset it; its token is still good).
    fn set_unauthorized(&self) {
        let mut g = self.inner.lock().unwrap();
        if !LOGIN_PHASES.contains(&g.phase.as_str()) {
            g.phase = "waiting_phone".into();
        }
    }

    pub fn call_tx(&self) -> Result<mpsc::UnboundedSender<CallCmd>, String> {
        self.inner
            .lock()
            .unwrap()
            .call_tx
            .clone()
            .ok_or_else(|| "telegram update loop not running; call restore or login".into())
    }

    pub fn format_chat(chat_id: i64, title: &str, username: &str) -> String {
        if username.is_empty() {
            format!("telegram:{chat_id}  {title}")
        } else {
            format!("telegram:{chat_id}  {title}  @{username}")
        }
    }

    pub fn files_dir() -> PathBuf {
        PathBuf::from(std::env::var("BIA_FILES").unwrap_or_else(|_| "/home/bia/files".into()))
    }

    pub fn cfg_path() -> PathBuf {
        Self::files_dir().join("state").join("telegram.json")
    }

    pub fn session_path() -> PathBuf {
        Self::files_dir().join("telegram").join("ferogram.session")
    }

    pub fn load_cfg() -> Cfg {
        bia_mcp::statefile::read_or_default(&Self::cfg_path())
    }

    pub fn save_cfg(c: &Cfg) -> Result<(), String> {
        bia_mcp::statefile::write_json(&Self::cfg_path(), c).map_err(|e| e.to_string())?;
        unsafe { libc::sync() };
        Ok(())
    }

    pub fn ensure_connected(&self) -> Result<Client, String> {
        if let Ok(c) = self.client() {
            return Ok(c);
        }
        let _guard = self.connect_lock.lock().unwrap();
        if let Ok(c) = self.client() {
            return Ok(c);
        }
        self.block_on(self.connect_async())
    }

    /// Drop the live client without deleting the session file.
    fn drop_connection(&self, reason: &str) {
        let mut g = self.inner.lock().unwrap();
        g.generation = g.generation.wrapping_add(1);
        if let Some(c) = g.client.take() {
            c.disconnect();
        }
        if let Some(s) = g.shutdown.take() {
            s.cancel();
        }
        g.call_tx = None;
        if matches!(g.phase.as_str(), "ready" | "disconnected") {
            g.phase = "disconnected".into();
        }
        drop(g);
        CATCHUP_DONE.store(false, Ordering::SeqCst);
        self.log(format!("connection dropped: {reason}"));
    }

    fn session_exists() -> bool {
        Self::session_path().is_file()
    }

    fn allow_auto_reconnect(&self) -> bool {
        let g = self.inner.lock().unwrap();
        !g.suppress_reconnect && Self::session_exists()
    }

    fn is_msg_id_time_window(err: &str) -> bool {
        err.contains("MsgIdTimeWindow")
    }

    /// Clear persisted MTProto clock skew so the next connect re-derives it.
    /// Needed after network blips / NTP jumps: a stale `time_offset` makes decrypt
    /// fail with `MsgIdTimeWindow` and reconnect loops forever otherwise.
    fn reset_session_time_offsets() -> Result<bool, String> {
        let backend = BinaryFileBackend::new(Self::session_path());
        let Some(mut session) = backend.load().map_err(|e| e.to_string())? else {
            return Ok(false);
        };
        let mut changed = false;
        for dc in &mut session.dcs {
            if dc.time_offset != 0 {
                dc.time_offset = 0;
                changed = true;
            }
        }
        if changed {
            backend.save(&session).map_err(|e| e.to_string())?;
        }
        Ok(changed)
    }

    /// Background reconnect with exponential backoff after network drops.
    fn kick_reconnect(&self) {
        if !self.allow_auto_reconnect() {
            return;
        }
        if self.reconnecting.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("tg-reconnect".into())
            .spawn(|| {
                let mut delay = Duration::from_secs(1);
                let mut cleared_time_offset = false;
                for attempt in 1u32..=40 {
                    let tg = Tg::global();
                    if !tg.allow_auto_reconnect() {
                        break;
                    }
                    // Already healthy?
                    if let Ok(c) = tg.client() {
                        if tg.phase() == "ready" {
                            match tg.block_on(async { c.is_authorized().await }) {
                                Ok(true) => break,
                                Ok(false) => {
                                    tg.set_unauthorized();
                                    tg.log("reconnect: session not authorized; need login");
                                    break;
                                }
                                Err(_) => {}
                            }
                        }
                    }

                    tg.drop_connection(&format!("reconnect attempt {attempt}"));
                    std::thread::sleep(Duration::from_millis(250));

                    let connect = {
                        let _guard = tg.connect_lock.lock().unwrap();
                        if let Ok(c) = tg.client() {
                            Ok(c)
                        } else {
                            tg.block_on(tg.connect_async())
                        }
                    };
                    match connect {
                        Ok(client) => match tg.block_on(async { client.is_authorized().await }) {
                            Ok(true) => {
                                tg.set_phase("ready");
                                tg.log(format!("reconnected (attempt {attempt})"));
                                let n = tg.block_on(deliver_unread_catchup(&client));
                                if n > 0 {
                                    tg.log(format!("catch-up after reconnect: {n}"));
                                }
                                break;
                            }
                            Ok(false) => {
                                tg.set_unauthorized();
                                tg.log("reconnect: connected but not logged in");
                                break;
                            }
                            Err(e) => {
                                tg.log(format!("reconnect auth probe failed: {e}"));
                                tg.drop_connection("auth probe failed after connect");
                            }
                        },
                        Err(e) => {
                            tg.log(format!("reconnect connect failed: {e}"));
                            if !cleared_time_offset && Self::is_msg_id_time_window(&e) {
                                match Self::reset_session_time_offsets() {
                                    Ok(true) => {
                                        cleared_time_offset = true;
                                        tg.log(
                                            "reconnect: cleared stale session time_offset; retrying",
                                        );
                                        delay = Duration::from_secs(1);
                                        continue;
                                    }
                                    Ok(false) => {}
                                    Err(reset_err) => tg.log(format!(
                                        "reconnect: failed to clear time_offset: {reset_err}"
                                    )),
                                }
                            }
                        }
                    }
                    std::thread::sleep(delay);
                    delay = (delay.saturating_mul(2)).min(Duration::from_secs(60));
                }
                Tg::global().reconnecting.store(false, Ordering::SeqCst);
            });
    }

    fn ensure_health_supervisor(&self) {
        static STARTED: OnceLock<()> = OnceLock::new();
        STARTED.get_or_init(|| {
            let _ = std::thread::Builder::new()
                .name("tg-health".into())
                .spawn(|| loop {
                    std::thread::sleep(Duration::from_secs(15));
                    Tg::global().health_tick();
                });
        });
    }

    /// Probe a supposedly-live session; reconnect on transport death.
    fn health_tick(&self) {
        if !self.allow_auto_reconnect() {
            return;
        }
        let phase = self.phase();
        match (phase.as_str(), self.client().ok()) {
            ("ready", Some(c)) => match self.block_on(async { c.is_authorized().await }) {
                Ok(true) => {}
                Ok(false) => {
                    // Treat "ready but unauthorized" as a dead link worth one reconnect.
                    self.log("health: ready but not authorized; reconnecting");
                    self.kick_reconnect();
                }
                Err(e) => {
                    self.log(format!("health: transport error ({e}); reconnecting"));
                    self.kick_reconnect();
                }
            },
            ("ready", None) | ("disconnected", _) => self.kick_reconnect(),
            _ => {}
        }
    }

    /// Called by status/restore: heal without requiring the model to reconnect manually.
    pub fn heal_if_needed(&self) {
        self.ensure_health_supervisor();
        if !self.allow_auto_reconnect() {
            return;
        }
        match self.client() {
            Ok(c) => match self.block_on(async { c.is_authorized().await }) {
                Ok(true) => self.set_phase("ready"),
                Ok(false) if self.phase() == "ready" => self.kick_reconnect(),
                Err(_) => self.kick_reconnect(),
                _ => {}
            },
            Err(_) if matches!(self.phase().as_str(), "ready" | "disconnected") => {
                self.kick_reconnect();
            }
            Err(_) => {}
        }
    }

    async fn connect_async(&self) -> Result<Client, String> {
        if let Ok(c) = self.client() {
            return Ok(c);
        }
        match self.connect_async_once().await {
            Ok(c) => Ok(c),
            Err(e) if Self::is_msg_id_time_window(&e) => match Self::reset_session_time_offsets() {
                Ok(true) => {
                    self.log(
                            "connect: cleared stale session time_offset after MsgIdTimeWindow; retrying",
                        );
                    self.connect_async_once().await
                }
                Ok(false) => Err(e),
                Err(reset_err) => Err(format!(
                    "{e}; also failed to clear time_offset: {reset_err}"
                )),
            },
            Err(e) => Err(e),
        }
    }

    async fn connect_async_once(&self) -> Result<Client, String> {
        if let Ok(c) = self.client() {
            return Ok(c);
        }
        let path = Self::session_path();
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }

        let (client, shutdown) = Client::builder()
            .api_id(API_ID)
            .api_hash(API_HASH)
            .session(path.to_string_lossy().as_ref())
            .restart_policy(Arc::new(ExponentialBackoff::default()))
            .connect()
            .await
            .map_err(|e| format!("connect failed: {e}"))?;

        // Network errors must not look like "logged out".
        let authorized = match client.is_authorized().await {
            Ok(v) => v,
            Err(e) => {
                client.disconnect();
                return Err(format!("auth probe failed: {e}"));
            }
        };
        let (call_tx, call_rx) = mpsc::unbounded_channel();
        let generation = {
            let mut g = self.inner.lock().unwrap();
            g.generation = g.generation.wrapping_add(1);
            g.client = Some(client.clone());
            g.shutdown = Some(shutdown);
            g.call_tx = Some(call_tx);
            g.suppress_reconnect = false;
            g.phase = if authorized {
                "ready".into()
            } else if LOGIN_PHASES.contains(&g.phase.as_str()) {
                g.phase.clone()
            } else {
                "waiting_phone".into()
            };
            g.generation
        };

        // P2PCall/NTgCalls is Send but not Sync — keep the update+call loop on a
        // dedicated current-thread runtime (same pattern as tgcalls::Calls workers).
        let client_bg = client.clone();
        std::thread::Builder::new()
            .name("tg-updates".into())
            .spawn(move || {
                let local = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("tg update runtime");
                local.block_on(run_update_loop(client_bg, call_rx, generation));
            })
            .map_err(|e| format!("spawn update loop: {e}"))?;

        Ok(client)
    }

    /// Deliver one inbound message to the model. Returns `true` if it was pushed. `turn`
    /// is its place in its chat (see [`lanes`]): what is slow (looking the sender up,
    /// downloading media) runs alongside the chat's other messages, the delivery in turn.
    async fn handle_inbound_message(
        client: &Client,
        msg: ferogram::update::IncomingMessage,
        mut turn: bia_mcp::lanes::Turn,
    ) -> Result<bool, String> {
        if msg.outgoing() {
            return Ok(false);
        }
        let chat_id = marked_chat_id(msg.peer_id());
        if chat_id == 0 {
            return Ok(false);
        }
        let tg = Tg::global();
        if tg.is_banned(chat_id) {
            let _ = client
                .send_message(chat_id, InputMessage::text("I've banned you"))
                .await;
            // Still clear the unread badge so banned chats don't pile up.
            let _ = msg.mark_read_with(client).await;
            return Ok(false);
        }
        let uid = msg.sender_user_id().unwrap_or(0);
        // a join or a leave: for the agent's member list (queue ranking), not for the model
        if let Some(action) = msg.action() {
            if member_action(client, chat_id, uid, action).await {
                return Ok(false);
            }
        }
        let identity = if uid != 0 {
            user_label(client, uid).await
        } else {
            format!("telegram:{chat_id}")
        };
        // who wrote it, by id; a group (negative chat id) is not that person
        let from = bia_mcp::members::From::new(
            if uid != 0 {
                format!("telegram:{uid}")
            } else {
                String::new()
            },
            chat_id < 0,
        );
        if from.group && bia_mcp::members::tracker().due(&format!("telegram:{chat_id}")) {
            send_members(client, chat_id, msg.peer_id().cloned()).await;
        }
        let mut text = msg.text().unwrap_or("").to_string();
        let mid = msg.id();
        let msg_id = mid.to_string();
        tg.note_msg(mid, chat_id);
        let date = msg.date() as i64;
        // During an active voice call, ignore chat media (live STT covers speech).
        if calls::Calls::global().active_chat() == Some(chat_id) {
            if text.is_empty() {
                return Ok(false);
            }
            turn.wait().await;
            tg.inbound_by(&identity, chat_id, &msg_id, &text, date, &from);
            texts().put(&format!("{chat_id}:{mid}"), date, msg.text().unwrap_or(""));
            return Ok(true);
        }
        // Not read here: the agent marks it read when the model gets it (the `read` tool),
        // so a message waiting in bia's queue, or in an ignored chat, stays unread.
        let mut media = None;
        if let Some(tl::enums::MessageMedia::GeoLive(geo_live)) = msg.media() {
            // The first point of a share reaches the model; the moves come as edits.
            let Some((lat, lon, acc)) = geo_of(&geo_live.geo) else {
                return Ok(false);
            };
            let (until, _) = live_until(msg.date(), geo_live.period);
            let lk = bia_mcp::share::live_key(
                &chat_id.to_string(),
                &msg.sender_user_id().unwrap_or(0).to_string(),
                chat_id < 0,
            );
            let ev = live().seen(&lk, &identity, lat, lon, acc, until, false, now_secs());
            if ev != bia_mcp::share::LiveEvent::Started {
                return Ok(false);
            }
            let shared = shared_text(msg.media().unwrap()).unwrap_or_default();
            text = format!(
                "{}{shared}\n(the position updates by itself; telegram_live_location gives where they are now)",
                if text.is_empty() { String::new() } else { format!("{text}\n") }
            );
        } else if let Some(shared) = msg.media().and_then(shared_text) {
            // A location or contact: nothing to download, the text is the content.
            text = if text.is_empty() {
                shared
            } else {
                format!("{text}\n{shared}")
            };
        } else {
            use tl::enums::MessageMedia;
            match msg.media() {
                Some(m @ (MessageMedia::Photo(_) | MessageMedia::Document(_))) => {
                    media = Some(m.clone())
                }
                // a link preview: the link is in the text; nothing to download
                None | Some(MessageMedia::WebPage(_)) | Some(MessageMedia::Empty) => {}
                // a poll, dice, story…: say what it was instead of a failed download
                Some(m) => {
                    let note = format!("[{}]", media_kind(m));
                    text = if text.is_empty() {
                        note
                    } else {
                        format!("{text}\n{note}")
                    };
                }
            }
        }
        if text.is_empty() && media.is_none() {
            return Ok(false);
        }
        let mut voice = None;
        if let Some(media) = media {
            let note = match save_inbound_media(client, chat_id, &mid.to_string(), &media).await {
                Ok(rel) => {
                    if is_audio(&rel) {
                        voice = Some(rel.clone());
                    }
                    format!("file: {rel}")
                }
                Err(e) => {
                    tg.log(format!("media chat={chat_id} msg={mid}: {e}"));
                    format!(
                        "[{} not received: {e}; ask them to send it again if you need it]",
                        media_kind(&media)
                    )
                }
            };
            text = if text.is_empty() {
                note
            } else {
                format!("{text}\n{note}")
            };
        }
        if let Some(f) = forward_note(client, &msg.raw).await {
            text = format!("{f}\n{text}");
        }
        if let Some(r) = reply_note(client, &msg, chat_id).await {
            text = format!("{r}\n{text}");
        }
        if let Some(m) = mentions_note(client, &msg).await {
            text = format!("{m}\n{text}");
        }
        // Transcribed and delivered in turn: what this chat sent next reaches the model
        // after the transcript.
        turn.wait().await;
        if let Some(rel) = voice {
            let abs = Self::files_dir().join(&rel);
            let lang = bia_speech::contacts::lang_for(&format!("telegram:{chat_id}"));
            let heard = tokio::task::spawn_blocking(move || {
                bia_speech::transcribe_note_from(&abs, lang.as_deref())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r);
            text = with_transcript(heard, &text, &format!("telegram/{rel}"));
        }
        tg.inbound_by(&identity, chat_id, &msg_id, &text, date, &from);
        // The text as sent (no file notes), so an edit can show what it was.
        texts().put(&format!("{chat_id}:{mid}"), date, msg.text().unwrap_or(""));
        Ok(true)
    }

    pub fn inbound(&self, identity: &str, chat_id: i64, id: &str, text: &str) {
        self.inbound_at(identity, chat_id, id, text, 0);
    }

    /// [`Tg::inbound`] with when it was written (Telegram's date, Unix seconds; 0 = now).
    /// Returns what the chat's ignore rules made of it (an ignored one stays unread).
    pub fn inbound_at(
        &self,
        identity: &str,
        chat_id: i64,
        id: &str,
        text: &str,
        issued: i64,
    ) -> bia_mcp::ignore::Verdict {
        self.inbound_by(
            identity,
            chat_id,
            id,
            text,
            issued,
            &bia_mcp::members::From::default(),
        )
    }

    /// [`Tg::inbound_at`] with who wrote it (their id) and whether the chat is a group.
    pub fn inbound_by(
        &self,
        identity: &str,
        chat_id: i64,
        id: &str,
        text: &str,
        issued: i64,
        from: &bia_mcp::members::From,
    ) -> bia_mcp::ignore::Verdict {
        let channel = format!("telegram:{chat_id}");
        match self.ctx_clone() {
            Some(ctx) => ctx.inbound_by(identity, &channel, id, text, issued, from),
            None => {
                hold_inbound(identity, &channel, id, text, issued, from);
                if identity == "system" {
                    bia_mcp::ignore::Verdict::Deliver
                } else {
                    bia_mcp::ignore::check_from(&channel, text, &from.sender)
                }
            }
        }
    }

    /// Who is in a group, for the agent (dropped before the agent is attached).
    pub fn members(&self, snap: &bia_mcp::members::Snapshot) {
        if let Some(ctx) = self.ctx_clone() {
            ctx.members(snap);
        }
    }

    /// Someone joined or left a group, for the agent.
    pub fn member_event(&self, ev: &bia_mcp::members::Change) {
        if let Some(ctx) = self.ctx_clone() {
            ctx.member_event(ev);
        }
    }

    fn note_msg(&self, msg_id: i32, chat_id: i64) {
        if let Ok(mut ix) = self.msg_index.lock() {
            ix.note(msg_id, chat_id);
        }
    }

    fn remember_self_deletes(&self, ids: &[i32]) {
        let now = Instant::now();
        if let Ok(mut m) = self.self_deletes.lock() {
            m.retain(|_, t| now.duration_since(*t) < SELF_DELETE_SUPPRESS);
            for id in ids {
                m.insert(*id, now);
            }
        }
    }

    fn take_self_delete(&self, id: i32) -> bool {
        let now = Instant::now();
        let Ok(mut m) = self.self_deletes.lock() else {
            return false;
        };
        m.retain(|_, t| now.duration_since(*t) < SELF_DELETE_SUPPRESS);
        m.remove(&id).is_some()
    }

    pub fn log(&self, msg: impl Into<String>) {
        if let Some(ctx) = self.ctx_clone() {
            ctx.log(msg.into());
        } else {
            eprintln!("telegram: {}", msg.into());
        }
    }

    pub fn is_banned(&self, chat_id: i64) -> bool {
        self.inner.lock().unwrap().banned.contains(&chat_id)
    }

    pub fn banned_ids(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = self.inner.lock().unwrap().banned.iter().copied().collect();
        ids.sort_unstable();
        ids
    }

    pub fn set_banned(&self, chat_id: i64, on: bool) -> Result<bool, String> {
        let mut g = self.inner.lock().unwrap();
        let changed = if on {
            g.banned.insert(chat_id)
        } else {
            g.banned.remove(&chat_id)
        };
        let ids: Vec<i64> = g.banned.iter().copied().collect();
        let tx = g.call_tx.clone();
        drop(g);
        write_bans(&ids)?;
        if on {
            if let Some(tx) = tx {
                let _ = tx.send(CallCmd::RejectBanned { chat_id });
            }
        }
        Ok(changed)
    }

    pub fn login(&self, phone: &str) -> Result<String, String> {
        let mut c = Self::load_cfg();
        c.phone = phone.to_string();
        Self::save_cfg(&c)?;
        let client = self.ensure_connected()?;
        self.block_on(async {
            if client.is_authorized().await.unwrap_or(false) {
                self.set_phase("ready");
                return Ok("already logged in".into());
            }
            match client.request_login_code(phone).await {
                Ok(SendCodeOutcome::AlreadyAuthorized(name)) => {
                    self.set_phase("ready");
                    let _ = client.save_session().await;
                    Ok(format!("auth: ready — welcome back, {name}"))
                }
                Ok(SendCodeOutcome::CodeRequired(token)) => Ok(self.code_pending(token)),
                Err(e) => Err(format!("request_login_code: {e}")),
            }
        })
    }

    /// Keep the token and say where the code went, in words the model can pass on.
    fn code_pending(&self, token: LoginToken) -> String {
        let where_ = match &token.delivery {
            CodeDelivery::App => "as a message from \"Telegram\" in the Telegram app on another device signed in to this account (not by SMS)".to_string(),
            CodeDelivery::Sms => "by SMS".into(),
            CodeDelivery::Call => "by a phone call that reads it out".into(),
            CodeDelivery::FlashCall => "by a flash call: the code is in the caller's number".into(),
            CodeDelivery::MissedCall => "by a missed call: the code is the last digits of the caller's number".into(),
            CodeDelivery::FragmentSms { url } => format!("to the anonymous number on Fragment: it shows at {url}"),
            CodeDelivery::Email { pattern } => format!("by email to {pattern}"),
            CodeDelivery::SetUpEmailRequired => String::new(),
            CodeDelivery::Unknown | CodeDelivery::Other(_) => "(Telegram did not say how)".into(),
        };
        let setup = token.delivery == CodeDelivery::SetUpEmailRequired;
        let resend = match (&token.next, token.timeout) {
            (Some(n), Some(t)) => format!(
                " If it does not arrive, telegram_resend_code sends it again by {n} (after {t} s)."
            ),
            (Some(n), None) => {
                format!(" If it does not arrive, telegram_resend_code sends it again by {n}.")
            }
            _ => String::new(),
        };
        self.inner.lock().unwrap().auth.login = Some(token);
        if setup {
            self.set_phase("waiting_email");
            return "auth: waiting_email — Telegram sends no login code to this account until it has a login email. \
                    Choose the address (the account's own; you know whose account this is), then call \
                    telegram_submit_email(email=…): a verification code goes there first."
                .into();
        }
        self.set_phase("waiting_code");
        format!("auth: waiting_code — the login code was sent {where_}. Get it from there, then call telegram_submit_code.{resend} If no code arrives within a couple of minutes (Telegram often holds codes back for apps like this one, even when it says it sent them), stop waiting and log in by QR instead: telegram_login without a phone (the Telegram app on a signed-in phone scans it; no code at all).")
    }

    /// Log in by QR (Telegram app on a signed-in phone: Settings > Devices > Link Desktop
    /// Device), no code at all. The QR carries tg://login?token=…; tokens last ~30 s, so a
    /// thread shows a fresh one until it is scanned, then finishes the login (or asks for the
    /// 2FA password) and tells the agent.
    pub fn login_qr(&self) -> Result<String, String> {
        let client = self.ensure_connected()?;
        if self.block_on(client.is_authorized()).unwrap_or(false) {
            self.set_phase("ready");
            return Ok("already logged in".into());
        }
        let first = self
            .block_on(client.export_login_token())
            .map_err(|e| self.qr_error(&e))?;
        if first.0.is_empty() {
            return Ok(self.qr_done(&client, "logged in"));
        }
        self.set_phase("waiting_qr");
        let shown = Self::show_qr(&first.0, 1, first.1);
        std::thread::spawn(move || Tg::global().qr_loop(client, first.0, first.1));
        Ok(format!(
            "auth: waiting_qr — {shown}\nThe login finishes by itself once it is scanned (a system|telegram line says so); then telegram_status shows auth=ready. With a 2FA password, auth becomes waiting_password: call telegram_submit_password."
        ))
    }

    fn show_qr(token: &[u8], seq: u64, expires: i32) -> String {
        fn unix_now() -> i64 {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0)
        }
        use base64::Engine;
        let link = format!(
            "tg://login?token={}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(token)
        );
        let secs = (expires as i64 - unix_now()).max(5) as u64;
        match crate::qr_win::show(&link, "", seq, secs) {
            Ok(notice) => notice,
            Err(e) => format!(
                "[telegram qr #{seq}] PNG at {} (no window: {e}). Scan it in the Telegram app of that account: Settings > Devices > Link Desktop Device. qr-string: {link}",
                crate::qr_win::png_path().display()
            ),
        }
    }

    fn qr_error(&self, e: &ferogram::InvocationError) -> String {
        if e.is("SESSION_PASSWORD_NEEDED") {
            return "SESSION_PASSWORD_NEEDED".into();
        }
        format!("telegram QR login: {e}")
    }

    fn qr_done(&self, client: &Client, how: &str) -> String {
        crate::qr_win::close();
        self.set_phase("ready");
        let _ = self.block_on(client.save_session());
        format!("auth: ready — {how} by QR")
    }

    fn qr_notice(&self, text: &str) {
        if let Some(ctx) = self.ctx_clone() {
            ctx.inbound("system", "telegram", "", text);
        }
        self.log(text.to_string());
    }

    fn qr_password(&self, client: &Client) {
        crate::qr_win::close();
        match self.block_on(client.get_password_info()) {
            Ok(pw) => {
                self.inner.lock().unwrap().auth.password = Some(pw);
                self.set_phase("waiting_password");
                self.qr_notice("[telegram] the QR was scanned; this account has a 2FA password: auth=waiting_password, call telegram_submit_password with it");
            }
            Err(e) => {
                self.set_phase("waiting_phone");
                self.qr_notice(&format!("[telegram] the QR was scanned, but the 2FA step failed: {e}; start again with telegram_login"));
            }
        }
    }

    /// Wait for the scan: check the token every 2 s, a fresh one when it runs out; up to 5 min.
    fn qr_loop(&self, first: Client, mut token: Vec<u8>, mut expires: i32) {
        fn unix_now() -> i64 {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0)
        }
        let end = std::time::Instant::now() + std::time::Duration::from_secs(300);
        let mut seq = 1u64;
        while std::time::Instant::now() < end && self.phase() == "waiting_qr" {
            std::thread::sleep(std::time::Duration::from_secs(2));
            // the live connection: after a reconnect the first one is gone
            let client = self.client().unwrap_or_else(|_| first.clone());
            match self.block_on(client.check_qr_login(token.clone())) {
                Ok(Some(name)) => {
                    let msg = self.qr_done(&client, &format!("logged in as {name}"));
                    self.qr_notice(&format!("[telegram] {msg}"));
                    return;
                }
                Err(e) if e.is("SESSION_PASSWORD_NEEDED") => return self.qr_password(&client),
                _ => {}
            }
            if unix_now() + 3 >= expires as i64 {
                match self.block_on(client.export_login_token()) {
                    Ok((t, _)) if t.is_empty() => {
                        let msg = self.qr_done(&client, "logged in");
                        self.qr_notice(&format!("[telegram] {msg}"));
                        return;
                    }
                    Ok((t, exp)) => {
                        token = t;
                        expires = exp;
                        seq += 1;
                        let _ = Self::show_qr(&token, seq, expires);
                    }
                    Err(e) if e.is("SESSION_PASSWORD_NEEDED") => return self.qr_password(&client),
                    Err(e) => {
                        crate::qr_win::close();
                        self.set_phase("waiting_phone");
                        self.qr_notice(&format!(
                            "[telegram] QR login stopped: {e}; start again with telegram_login"
                        ));
                        return;
                    }
                }
            }
        }
        if self.phase() == "waiting_qr" {
            crate::qr_win::close();
            self.set_phase("waiting_phone");
            self.qr_notice("[telegram] the login QR was not scanned within 5 minutes; telegram_login shows a new one");
        }
    }

    /// Telegram asked for a login email: send its verification code there.
    pub fn submit_email(&self, email: &str) -> Result<String, String> {
        let client = self.ensure_connected()?;
        let token = self
            .inner
            .lock()
            .unwrap()
            .auth
            .login
            .clone()
            .ok_or_else(|| "no pending code login; telegram_login(phone) starts one".to_string())?;
        if token.delivery != CodeDelivery::SetUpEmailRequired {
            return Err("Telegram did not ask for a login email for this login; send the code with telegram_submit_code".into());
        }
        self.block_on(async {
            match client.setup_login_email(&token, email).await {
                Ok((pattern, len)) => {
                    self.inner.lock().unwrap().auth.email_setup = Some(pattern.clone());
                    self.set_phase("waiting_email_code");
                    Ok(format!("auth: waiting_email_code — a {len}-digit code went to {pattern} to confirm it as the login email. Get it from that mailbox, then call telegram_submit_code."))
                }
                Err(e) if e.is("EMAIL_INVALID") => Err("Telegram does not accept this email address; use another one".into()),
                Err(e) => Err(format!("setup_login_email: {e}")),
            }
        })
    }

    /// The code did not arrive: Telegram sends it again, by the next method it offers.
    pub fn resend_code(&self) -> Result<String, String> {
        let client = self.ensure_connected()?;
        let token = self
            .inner
            .lock()
            .unwrap()
            .auth
            .login
            .clone()
            .ok_or_else(|| "no pending code login; telegram_login(phone) starts one".to_string())?;
        self.block_on(async {
            match client.resend_code(&token, Some("the code did not arrive")).await {
                Ok(SendCodeOutcome::CodeRequired(t)) => Ok(self.code_pending(t)),
                Ok(SendCodeOutcome::AlreadyAuthorized(name)) => {
                    self.set_phase("ready");
                    let _ = client.save_session().await;
                    Ok(format!("auth: ready — welcome back, {name}"))
                }
                Err(e) if e.is("SEND_CODE_UNAVAILABLE") => Err("Telegram has no other way to send this code. Log in by QR instead: telegram_login without a phone (no code needed)".into()),
                Err(e) => Err(format!("resend_code: {e}")),
            }
        })
    }

    pub fn submit_code(&self, code: &str) -> Result<String, String> {
        let client = self.ensure_connected()?;
        let token = self
            .inner
            .lock()
            .unwrap()
            .auth
            .login
            .clone()
            .ok_or_else(|| "no pending login; call login(phone) first".to_string())?;
        // the code that confirms a new login email: then Telegram sends the login code itself
        if self.inner.lock().unwrap().auth.email_setup.is_some() {
            return self.block_on(async {
                match client.verify_login_email(&token, code).await {
                    Ok(SendCodeOutcome::CodeRequired(t)) => {
                        self.inner.lock().unwrap().auth.email_setup = None;
                        Ok(format!("login email confirmed. {}", self.code_pending(t)))
                    }
                    Ok(SendCodeOutcome::AlreadyAuthorized(name)) => {
                        self.inner.lock().unwrap().auth.email_setup = None;
                        self.set_phase("ready");
                        let _ = client.save_session().await;
                        Ok(format!("auth: ready — welcome, {name}"))
                    }
                    Err(e) if e.is("CODE_INVALID") || e.is("EMAIL_CODE_*") => {
                        Err("invalid or expired email code".into())
                    }
                    Err(e) => Err(format!("verify_login_email: {e}")),
                }
            });
        }
        let by_email = matches!(token.delivery, CodeDelivery::Email { .. });
        self.block_on(async {
            let signed = if by_email { client.sign_in_email(&token, code).await } else { client.sign_in(&token, code).await };
            match signed {
                Ok(name) => {
                    self.set_phase("ready");
                    self.inner.lock().unwrap().auth.login = None;
                    let _ = client.save_session().await;
                    Ok(format!("auth: ready — welcome, {name}"))
                }
                Err(SignInError::PasswordRequired(pw)) => {
                    self.inner.lock().unwrap().auth.password = Some(*pw);
                    self.set_phase("waiting_password");
                    Ok(
                        "auth: waiting_password — waiting for 2FA password (call submit_password)"
                            .into(),
                    )
                }
                Err(SignInError::InvalidCode) => Err("invalid or expired code: ask for it again (telegram_resend_code), or log in by QR without a code: telegram_login without a phone".into()),
                Err(SignInError::SignUpRequired) => {
                    Err("phone not registered; sign up in the official Telegram app first".into())
                }
                Err(SignInError::Other(e)) => Err(format!("sign_in: {e}")),
            }
        })
    }

    pub fn submit_password(&self, password: &str) -> Result<String, String> {
        let client = self.ensure_connected()?;
        let token = self
            .inner
            .lock()
            .unwrap()
            .auth
            .password
            .clone()
            .ok_or_else(|| "no pending 2FA; call submit_code first".to_string())?;
        self.block_on(async {
            match client.check_password(token, password.as_bytes()).await {
                Ok(name) => {
                    self.set_phase("ready");
                    self.inner.lock().unwrap().auth.password = None;
                    let _ = client.save_session().await;
                    Ok(format!("auth: ready — welcome, {name}"))
                }
                Err(e) => Err(format!("check_password: {e}")),
            }
        })
    }

    pub fn require_ready(&self) -> Result<Client, String> {
        self.inner.lock().unwrap().suppress_reconnect = false;
        for attempt in 0..4 {
            let client = match self.ensure_connected() {
                Ok(c) => c,
                Err(e) if attempt + 1 < 4 && Self::session_exists() => {
                    self.log(format!("require_ready connect failed ({e}); retrying"));
                    std::thread::sleep(Duration::from_millis(400 * (attempt + 1) as u64));
                    continue;
                }
                Err(e) => return Err(e),
            };
            match self.block_on(async { client.is_authorized().await }) {
                Ok(true) => {
                    self.set_phase("ready");
                    return Ok(client);
                }
                Ok(false) => {
                    return Err(format!("not logged in ({})", self.phase()));
                }
                Err(e) => {
                    self.log(format!(
                        "require_ready auth probe failed ({e}); reconnecting ({})",
                        attempt + 1
                    ));
                    self.drop_connection("require_ready transport failure");
                    if attempt + 1 >= 4 || !Self::session_exists() {
                        self.kick_reconnect();
                        return Err(format!("telegram disconnected ({e}); reconnecting"));
                    }
                    std::thread::sleep(Duration::from_millis(400 * (attempt + 1) as u64));
                }
            }
        }
        Err("telegram reconnect failed".into())
    }

    pub fn logout(&self) -> Result<String, String> {
        {
            let mut g = self.inner.lock().unwrap();
            g.suppress_reconnect = true;
        }
        if let Ok(client) = self.client() {
            let _ = self.block_on(async {
                let _ = client.sign_out().await;
                let _ = client.save_session().await;
                client.disconnect();
            });
        }
        {
            let mut g = self.inner.lock().unwrap();
            g.generation = g.generation.wrapping_add(1);
            if let Some(s) = g.shutdown.take() {
                s.cancel();
            }
            g.client = None;
            g.call_tx = None;
            g.phase = "disconnected".into();
            g.auth = AuthPending {
                login: None,
                password: None,
                email_setup: None,
            };
        }
        CATCHUP_DONE.store(false, Ordering::SeqCst);
        let _ = std::fs::remove_file(Self::session_path());
        unsafe { libc::sync() };
        Ok("logged out; call login(phone) to sign in again".into())
    }

    pub fn restore(&self) -> Result<String, String> {
        self.inner.lock().unwrap().suppress_reconnect = false;
        self.ensure_health_supervisor();

        // If a prior connection is half-dead, force a clean reconnect from session.
        if let Ok(c) = self.client() {
            match self.block_on(async { c.is_authorized().await }) {
                Ok(true) => {}
                Ok(false) => {}
                Err(e) => {
                    self.log(format!("restore: dropping dead client ({e})"));
                    self.drop_connection("restore transport failure");
                }
            }
        }

        let client = match self.ensure_connected() {
            Ok(c) => c,
            Err(e) => {
                if Self::session_exists() {
                    self.kick_reconnect();
                }
                return Err(e);
            }
        };
        match self.block_on(async { client.is_authorized().await }) {
            Ok(true) => {
                self.set_phase("ready");
                let n = self.block_on(deliver_unread_catchup(&client));
                if n > 0 {
                    Ok(format!("telegram connected; catch-up delivered {n} unread"))
                } else {
                    Ok("telegram connected".into())
                }
            }
            Ok(false) => {
                self.set_unauthorized();
                Ok(format!(
                    "telegram not logged in ({}); call telegram_login and scan the QR",
                    self.phase()
                ))
            }
            Err(e) => {
                self.drop_connection("restore auth probe failed");
                self.kick_reconnect();
                Err(format!("telegram reconnecting after network error: {e}"))
            }
        }
    }

    pub fn resolve_target(&self, target: &str) -> Result<(i64, String, String), String> {
        let client = self.require_ready()?;
        let t = normalize_target(target);
        self.block_on(resolve_target_async(&client, &t))
    }

    /// Async resolve for code already running on the telegram tokio runtime.
    pub async fn resolve_target_async(
        &self,
        target: &str,
    ) -> Result<(i64, String, String), String> {
        let client = self.client()?;
        let ok = client.is_authorized().await.unwrap_or(false);
        if !ok {
            return Err(format!("not logged in ({})", self.phase()));
        }
        resolve_target_async(&client, &normalize_target(target)).await
    }

    pub fn send(&self, target: &str, text: &str, files: &[String]) -> Result<String, String> {
        self.send_cancellable(target, text, files, &|| false)
    }

    /// `send` that stops (dropping an upload in progress) once `cancelled` turns true.
    pub fn send_cancellable(
        &self,
        target: &str,
        text: &str,
        files: &[String],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<String, String> {
        let client = self.require_ready()?;
        let (chat_id, title, username) = self.resolve_target(target)?;
        let work = async {
            let people = taggable(&client, chat_id, text).await;
            if files.is_empty() {
                let (msg, _) = formatted_tagged(text, &people);
                let m = match client.send_message(chat_id, msg).await {
                    Err(e) if entities_refused(&e.to_string()) => {
                        client.send_message(chat_id, InputMessage::text(text)).await
                    }
                    r => r,
                }
                .map_err(|e| format!("send: {e}"))?;
                return Ok(format!(
                    "sent{} → {}",
                    id_note(&[m.id()]),
                    Self::format_chat(chat_id, &title, &username)
                ));
            }
            let root = Self::files_dir();
            let mut n = 0;
            let mut voices = 0;
            let mut ids = Vec::new();
            for f in files {
                let path = resolve_file_path(&root, f)?;
                let uploaded = client
                    .upload_file(&path)
                    .await
                    .map_err(|e| format!("upload {}: {e}", path.display()))?;
                let caption = if n == 0 { text } else { "" };
                let (msg, _) = formatted_tagged(caption, if n == 0 { &people } else { &[] });
                // OGG/Opus goes out as a voice message, not as a file.
                let media = if is_voice_file(&path) {
                    let (secs, wave) = voice_meta(&path);
                    voices += 1;
                    voice_media(&uploaded, secs, wave)
                } else {
                    uploaded.into()
                };
                let m = match client.send_file(chat_id, media.clone(), &msg).await {
                    Err(e) if entities_refused(&e.to_string()) => {
                        client
                            .send_file(chat_id, media, &InputMessage::text(caption))
                            .await
                    }
                    r => r,
                }
                .map_err(|e| format!("send_file: {e}"))?;
                ids.push(m.id());
                n += 1;
            }
            let what = match (voices, n - voices) {
                (0, f) => format!("{f} file(s)"),
                (v, 0) => format!("{v} voice message(s)"),
                (v, f) => format!("{v} voice message(s) and {f} file(s)"),
            };
            Ok(format!(
                "sent {what}{} → {}",
                id_note(&ids),
                Self::format_chat(chat_id, &title, &username)
            ))
        };
        self.block_on(async {
            tokio::select! {
                r = work => r,
                _ = until_cancelled(cancelled) => Err("cancelled; messages already sent stay".into()),
            }
        })
    }

    /// Send a map pin; with a name or address it goes out as a venue (place card).
    pub fn send_location(
        &self,
        target: &str,
        lat: f64,
        lon: f64,
        name: &str,
        address: &str,
    ) -> Result<String, String> {
        bia_mcp::share::check_coords(lat, lon)?;
        let client = self.require_ready()?;
        let (chat_id, title, username) = self.resolve_target(target)?;
        let geo = tl::enums::InputGeoPoint::InputGeoPoint(tl::types::InputGeoPoint {
            lat,
            long: lon,
            accuracy_radius: None,
        });
        let media = if name.trim().is_empty() && address.trim().is_empty() {
            tl::enums::InputMedia::GeoPoint(tl::types::InputMediaGeoPoint { geo_point: geo })
        } else {
            tl::enums::InputMedia::Venue(tl::types::InputMediaVenue {
                geo_point: geo,
                title: if name.trim().is_empty() {
                    address.trim().into()
                } else {
                    name.trim().into()
                },
                address: address.trim().into(),
                provider: String::new(),
                venue_id: String::new(),
                venue_type: String::new(),
            })
        };
        self.block_on(async {
            let m = client
                .send_file(chat_id, media, &InputMessage::text(""))
                .await
                .map_err(|e| format!("send location: {e}"))?;
            Ok(format!(
                "sent location {lat:.6}, {lon:.6}{} → {}",
                id_note(&[m.id()]),
                Self::format_chat(chat_id, &title, &username)
            ))
        })
    }

    /// Send a contact card (name + phone, optional e-mail in its vCard).
    pub fn send_contact(
        &self,
        target: &str,
        name: &str,
        phone: &str,
        email: &str,
    ) -> Result<String, String> {
        if name.trim().is_empty() || phone.trim().is_empty() {
            return Err("a contact needs a name and a phone number".into());
        }
        let client = self.require_ready()?;
        let (chat_id, title, username) = self.resolve_target(target)?;
        let vcard = if email.trim().is_empty() {
            String::new()
        } else {
            bia_mcp::share::build_vcard(name, phone, email, false)
        };
        let media = tl::enums::InputMedia::Contact(tl::types::InputMediaContact {
            phone_number: phone.trim().into(),
            first_name: name.trim().into(),
            last_name: String::new(),
            vcard,
        });
        self.block_on(async {
            let m = client
                .send_file(chat_id, media, &InputMessage::text(""))
                .await
                .map_err(|e| format!("send contact: {e}"))?;
            Ok(format!(
                "sent contact {}{} → {}",
                name.trim(),
                id_note(&[m.id()]),
                Self::format_chat(chat_id, &title, &username)
            ))
        })
    }

    /// Speak `text` (in `lang`) and send it as a voice message (OGG/Opus voice note with
    /// duration and waveform, shown as a voice bubble).
    pub fn send_voice(&self, target: &str, text: &str, lang: &str) -> Result<String, String> {
        let client = self.require_ready()?;
        let (chat_id, title, username) = self.resolve_target(target)?;
        let lang = &bia_speech::contacts::lang_or(lang, &format!("telegram:{chat_id}"));
        let dir = Self::files_dir().join("voice-out");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let out = dir.join(format!("voice-{}.ogg", bia_speech::paths::stamp()));
        let (secs, samples) = bia_speech::tts::voice_note(text, lang, &out)?;
        let waveform = bia_speech::audio::telegram_waveform(&samples);
        let res = self.block_on(async {
            let uploaded = client
                .upload_file(&out)
                .await
                .map_err(|e| format!("upload voice: {e}"))?;
            let media = voice_media(&uploaded, secs, waveform);
            let m = client
                .send_file(chat_id, media, &InputMessage::text(""))
                .await
                .map_err(|e| format!("send voice: {e}"))?;
            Ok(format!(
                "sent voice message ({secs:.1}s){} → {}",
                id_note(&[m.id()]),
                Self::format_chat(chat_id, &title, &username)
            ))
        });
        let _ = std::fs::remove_file(&out);
        res
    }

    /// Update this account's display name and/or bio. Unset fields are left unchanged.
    pub fn set_profile(
        &self,
        first_name: Option<&str>,
        last_name: Option<&str>,
        bio: Option<&str>,
    ) -> Result<String, String> {
        if first_name.is_none() && last_name.is_none() && bio.is_none() {
            return Err("pass first_name, last_name, and/or bio".into());
        }
        let client = self.require_ready()?;
        self.block_on(async {
            let mut b = client.set_profile("me");
            if first_name.is_some() || last_name.is_some() {
                b = b.name(first_name.unwrap_or(""), last_name.unwrap_or(""));
            }
            if let Some(bio) = bio {
                b = b.bio(bio);
            }
            b.send().await.map_err(|e| format!("set_profile: {e}"))?;
            let mut parts = Vec::new();
            if let Some(f) = first_name {
                parts.push(format!("first_name={f:?}"));
            }
            if let Some(l) = last_name {
                parts.push(format!("last_name={l:?}"));
            }
            if let Some(bio) = bio {
                parts.push(format!("bio={bio:?}"));
            }
            Ok(format!("profile updated ({})", parts.join(", ")))
        })
    }

    /// Set this account's profile photo from a file under /home/bia/files.
    pub fn set_photo(&self, path: &str) -> Result<String, String> {
        let client = self.require_ready()?;
        let abs = resolve_file_path(&Self::files_dir(), path)?;
        self.block_on(async {
            client
                .set_profile("me")
                .photo_path(abs.clone())
                .send()
                .await
                .map_err(|e| format!("set_photo: {e}"))?;
            Ok(format!("profile photo set from {}", abs.display()))
        })
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<(i64, String, String)>, String> {
        let client = self.require_ready()?;
        self.block_on(async {
            let peers = client
                .search_contacts(query, limit as i32)
                .await
                .map_err(|e| format!("search: {e}"))?;
            let mut rows = Vec::new();
            for p in peers.into_iter().take(limit) {
                let id = encode_bot_api_id(&p);
                let (title, un) = peer_label(&client, &p).await;
                rows.push((id, title, un));
            }
            Ok(rows)
        })
    }

    pub fn chats(&self) -> Result<Vec<(i64, String, bool)>, String> {
        let client = self.require_ready()?;
        self.block_on(async {
            let dialogs = client
                .get_dialogs(50)
                .await
                .map_err(|e| format!("dialogs: {e}"))?;
            let mut rows = Vec::new();
            for d in dialogs {
                let Some(peer) = d.peer().cloned() else {
                    continue;
                };
                let id = encode_bot_api_id(&peer);
                rows.push((id, d.title(), self.is_banned(id)));
            }
            Ok(rows)
        })
    }

    pub fn history(
        &self,
        target: &str,
        limit: usize,
        before: i64,
    ) -> Result<(i64, String, String, Vec<String>), String> {
        let client = self.require_ready()?;
        let (chat_id, title, username) = self.resolve_target(target)?;
        self.block_on(async {
            let page = client
                .get_message_history(chat_id, limit as i32, before as i32, 0)
                .await
                .map_err(|e| format!("history: {e}"))?;
            let mut lines = Vec::new();
            for m in page.messages {
                let id = m.id();
                let body = match (
                    m.text().filter(|t| !t.is_empty()),
                    m.media().and_then(shared_text),
                ) {
                    (Some(t), Some(sh)) => format!("{t} {sh}"),
                    (Some(t), None) => t.to_string(),
                    (None, Some(sh)) => sh,
                    (None, None) => "(media)".into(),
                }
                .replace('\n', " ");
                let body = match forward_note(&client, &m.raw).await {
                    Some(f) => format!("{f} {body}"),
                    None => body,
                };
                let who = if m.outgoing() {
                    "me".into()
                } else {
                    m.sender_user_id()
                        .map(|u| u.to_string())
                        .unwrap_or_else(|| "?".into())
                };
                lines.push(format!(
                    "{id}  {}  [{who}]  {body}",
                    bia_mcp::share::rfc3339(m.date() as i64)
                ));
            }
            Ok((chat_id, title, username, lines))
        })
    }

    /// Replace the text (or caption) of a message this account sent.
    pub fn edit(&self, target: &str, message_id: i64, text: &str) -> Result<String, String> {
        if text.trim().is_empty() {
            return Err("new text is empty".into());
        }
        let client = self.require_ready()?;
        let (chat_id, title, username) = self.resolve_target(target)?;
        let msg_id = i32::try_from(message_id)
            .ok()
            .filter(|i| *i > 0)
            .ok_or_else(|| format!("bad message id: {message_id}"))?;
        self.block_on(async {
            match client.edit_message(chat_id, msg_id, formatted(text)).await {
                Err(e) if entities_refused(&e.to_string()) => {
                    client
                        .edit_message(chat_id, msg_id, InputMessage::text(text))
                        .await
                }
                r => r,
            }
            .map_err(|e| format!("edit: {e}"))?;
            Ok(format!(
                "edited message {msg_id} → {}",
                Self::format_chat(chat_id, &title, &username)
            ))
        })
    }

    /// React to a message. Empty `emoji` removes this account's reaction.
    pub fn react(
        &self,
        target: &str,
        message_id: i64,
        emoji: &str,
    ) -> Result<(i64, String, String), String> {
        if message_id == 0 {
            return Err("message id 0 is not valid".into());
        }
        let client = self.require_ready()?;
        let (chat_id, title, username) = self.resolve_target(target)?;
        let msg_id =
            i32::try_from(message_id).map_err(|_| format!("bad message id: {message_id}"))?;
        let emoji = emoji.trim();
        self.block_on(async {
            let reaction = if emoji.is_empty() {
                InputReactions::remove()
            } else {
                InputReactions::emoticon(emoji)
            };
            client
                .send_reaction(chat_id, msg_id, reaction)
                .await
                .map_err(|e| format!("react: {e}"))?;
            Ok((chat_id, title, username))
        })
    }

    pub fn delete_messages(
        &self,
        target: &str,
        ids: &[i64],
        revoke: bool,
    ) -> Result<(usize, i64, String, String), String> {
        let client = self.require_ready()?;
        let (chat_id, title, username) = self.resolve_target(target)?;
        let id32: Vec<i32> = ids.iter().map(|i| *i as i32).collect();
        self.block_on(async {
            let peer = client
                .resolve(chat_id)
                .await
                .map_err(|e| format!("resolve: {e}"))?;
            match peer {
                tl::enums::Peer::Channel(ref c) => {
                    let input = client
                        .resolve_to_input_peer(&peer)
                        .await
                        .map_err(|e| format!("input peer: {e}"))?;
                    let (channel_id, access_hash) = match input {
                        tl::enums::InputPeer::Channel(ch) => (ch.channel_id, ch.access_hash),
                        _ => (c.channel_id, 0),
                    };
                    let req = tl::functions::channels::DeleteMessages {
                        channel: tl::enums::InputChannel::InputChannel(tl::types::InputChannel {
                            channel_id,
                            access_hash,
                        }),
                        id: id32.clone(),
                    };
                    client
                        .invoke(&req)
                        .await
                        .map_err(|e| format!("delete: {e}"))?;
                }
                _ => {
                    client
                        .delete_messages(&id32, revoke)
                        .await
                        .map_err(|e| format!("delete: {e}"))?;
                }
            }
            // Tool already reported success; ignore the matching Update::MessageDeleted echo.
            self.remember_self_deletes(&id32);
            if let Ok(mut ix) = self.msg_index.lock() {
                ix.forget(&id32);
            }
            Ok((ids.len(), chat_id, title, username))
        })
    }

    pub fn delete_history(
        &self,
        target: &str,
        revoke: bool,
        remove: bool,
    ) -> Result<(i64, String, String), String> {
        let client = self.require_ready()?;
        let (chat_id, title, username) = self.resolve_target(target)?;
        self.block_on(async {
            client
                .delete_chat_history(chat_id, 0, revoke)
                .await
                .map_err(|e| format!("delete_history: {e}"))?;
            if remove {
                let _ = client.delete_dialog(chat_id).await;
            }
            Ok((chat_id, title, username))
        })
    }

    /// Read receipts the agent sends once the model got these messages: the chat is read up
    /// to the newest of them. Sent in the background; a failure goes to the log.
    pub fn mark_read_ids(&self, chat_id: i64, ids: &[String]) {
        let Some(max_id) = ids.iter().filter_map(|i| i.parse::<i32>().ok()).max() else {
            return;
        };
        let Ok(client) = self.client() else {
            return;
        };
        self.rt.spawn(async move {
            if let Err(e) = read_up_to(&client, chat_id, max_id).await {
                Tg::global().log(format!("mark_read chat={chat_id} up to {max_id}: {e}"));
            }
        });
    }

    pub fn set_typing(&self, chat_id: i64, on: bool) {
        let Ok(client) = self.client() else {
            return;
        };
        self.rt.spawn(async move {
            let action = if on {
                tl::enums::SendMessageAction::SendMessageTypingAction
            } else {
                tl::enums::SendMessageAction::SendMessageCancelAction
            };
            let _ = client.send_chat_action(chat_id, action).await;
        });
    }
}

/// Mark a chat read up to `max_id` (and everything before it); later messages stay unread.
async fn read_up_to(client: &Client, chat_id: i64, max_id: i32) -> Result<(), String> {
    let peer = client
        .resolve(chat_id)
        .await
        .map_err(|e| format!("resolve: {e}"))?;
    let input = client
        .resolve_to_input_peer(&peer)
        .await
        .map_err(|e| format!("peer: {e}"))?;
    let res = match input {
        tl::enums::InputPeer::Channel(c) => client
            .invoke(&tl::functions::channels::ReadHistory {
                channel: tl::enums::InputChannel::InputChannel(tl::types::InputChannel {
                    channel_id: c.channel_id,
                    access_hash: c.access_hash,
                }),
                max_id,
            })
            .await
            .map(|_| ()),
        peer => client
            .invoke(&tl::functions::messages::ReadHistory { peer, max_id })
            .await
            .map(|_| ()),
    };
    res.map_err(|e| e.to_string())
}

/// When bia last had every incoming message: `since`, moved to a few seconds ago whenever
/// it is connected, caught up and no message is still on its way to the model. Catch-up
/// after a restart, an update or a dropped connection delivers every incoming message
/// written after it, by date alone: whether it was read meanwhile (on the owner's phone, or
/// any other client logged in to this account) does not matter.
mod watermark {
    use super::Tg;
    use serde::{Deserialize, Serialize};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, OnceLock};

    /// Seconds kept behind `now`: a message Telegram dated just before is still reaching us.
    const SLACK: i64 = 5;

    #[derive(Default, Serialize, Deserialize)]
    struct Mark {
        #[serde(default)]
        since: i64,
    }

    fn path() -> std::path::PathBuf {
        Tg::files_dir().join("telegram").join("catchup.json")
    }

    fn mark() -> &'static Mutex<Mark> {
        static M: OnceLock<Mutex<Mark>> = OnceLock::new();
        M.get_or_init(|| Mutex::new(bia_mcp::statefile::read_or_default(&path())))
    }

    fn save(m: &Mark) {
        let _ = bia_mcp::statefile::write_json(&path(), m);
    }

    pub fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    }

    /// 0 when nothing was recorded yet (first start).
    pub fn since() -> i64 {
        mark().lock().map(|m| m.since).unwrap_or(0)
    }

    /// Everything written up to `t` has been delivered.
    pub fn advance(t: i64) {
        if let Ok(mut m) = mark().lock() {
            if t > m.since {
                m.since = t;
                save(&m);
            }
        }
    }

    static INFLIGHT: AtomicUsize = AtomicUsize::new(0);

    /// Held while an incoming message is on its way to the model: `since` stays put, so a
    /// restart meanwhile delivers it again rather than losing it.
    pub struct Busy;

    pub fn busy() -> Busy {
        INFLIGHT.fetch_add(1, Ordering::SeqCst);
        Busy
    }

    impl Drop for Busy {
        fn drop(&mut self) {
            if INFLIGHT.fetch_sub(1, Ordering::SeqCst) == 1 {
                settle();
            }
        }
    }

    fn caught_up() -> bool {
        super::CATCHUP_DONE.load(Ordering::SeqCst) && Tg::global().client().is_ok()
    }

    /// Move `since` up when connected, caught up and nothing is in flight.
    fn settle() {
        if INFLIGHT.load(Ordering::SeqCst) == 0 && caught_up() {
            advance(now() - SLACK);
        }
    }

    /// Once a minute: settle, or run the catch-up a reconnect did not run (a stale `since`
    /// would otherwise stay stale until the next restart).
    pub fn heartbeat() {
        static STARTED: OnceLock<()> = OnceLock::new();
        STARTED.get_or_init(|| {
            std::thread::spawn(|| loop {
                std::thread::sleep(std::time::Duration::from_secs(60));
                let tg = Tg::global();
                if super::CATCHUP_DONE.load(Ordering::SeqCst) {
                    settle();
                } else if let Ok(client) = tg.client() {
                    if tg.phase() == "ready" {
                        tg.block_on(super::deliver_unread_catchup(&client));
                    }
                }
            });
        });
    }
}

fn message_date(m: &tl::enums::Message) -> i64 {
    match m {
        tl::enums::Message::Message(x) => x.date as i64,
        tl::enums::Message::Service(x) => x.date as i64,
        _ => 0,
    }
}

/// After reconnect/boot: deliver every incoming message that arrived since bia was last
/// connected and caught up (read or unread), oldest first, then mark the chats read.
/// Runs at most once per healthy connection (reset when the connection drops).
/// Skips broadcast channels and banned chats. The first start ever (no watermark yet)
/// delivers unread messages only.
async fn deliver_unread_catchup(client: &Client) -> usize {
    watermark::heartbeat();
    if CATCHUP_DONE.swap(true, Ordering::SeqCst) {
        return 0;
    }
    // Don't mark chats read if we can't push to the model yet.
    if Tg::global().ctx_clone().is_none() {
        CATCHUP_DONE.store(false, Ordering::SeqCst);
        return 0;
    }
    match client.is_authorized().await {
        Ok(true) => {}
        Ok(false) | Err(_) => {
            CATCHUP_DONE.store(false, Ordering::SeqCst);
            return 0;
        }
    }
    // live messages finishing meanwhile must not move `since` past the backlog
    let _busy = watermark::busy();
    let started = watermark::now() - 5;
    let since = watermark::since();

    let dialogs = match client.get_dialogs(CATCHUP_MAX_DIALOGS).await {
        Ok(d) => d,
        Err(e) => {
            Tg::global().log(format!("catch-up dialogs: {e}"));
            CATCHUP_DONE.store(false, Ordering::SeqCst);
            return 0;
        }
    };

    let mut delivered = 0usize;
    let mut announced = false;
    let mut more: Vec<String> = Vec::new();
    for d in dialogs {
        let unread = d.unread_count();
        // Nothing new in this chat since we were last online (or, first start: unread).
        let newest = d.message.as_ref().map(message_date).unwrap_or(0);
        if since > 0 && newest <= since {
            continue;
        }
        if since == 0 && unread <= 0 {
            continue;
        }
        let Some(peer) = d.peer().cloned() else {
            continue;
        };
        // Skip broadcast channels (noise); keep DMs, groups, megagroups.
        if let Some(tl::enums::Chat::Channel(c)) = &d.chat {
            if c.broadcast {
                continue;
            }
        }
        let chat_id = encode_bot_api_id(&peer);
        if chat_id == 0 || Tg::global().is_banned(chat_id) {
            if chat_id != 0 && Tg::global().is_banned(chat_id) {
                let _ = client.mark_read(chat_id).await;
            }
            continue;
        }
        if delivered >= CATCHUP_MAX_TOTAL {
            more.push(format!("telegram:{chat_id} ({})", d.title()));
            continue;
        }

        let page = match client
            .get_message_history(chat_id, CATCHUP_MAX_PER_CHAT, 0, 0)
            .await
        {
            Ok(p) => p,
            Err(e) => {
                Tg::global().log(format!("catch-up history chat={chat_id}: {e}"));
                continue;
            }
        };
        // Newest-first → incoming since we were offline → deliver oldest-first.
        let mut batch: Vec<_> = page
            .messages
            .into_iter()
            .filter(|m| !m.outgoing())
            .filter(|m| {
                if since > 0 {
                    m.date() as i64 > since
                } else {
                    true
                }
            })
            .collect();
        if since == 0 {
            batch.truncate(unread.clamp(0, CATCHUP_MAX_PER_CHAT) as usize);
        }
        if batch.len() >= CATCHUP_MAX_PER_CHAT as usize {
            more.push(format!("telegram:{chat_id} ({}, older ones)", d.title()));
        }
        batch.reverse();

        // an ignored chat does not use up the catch-up budget
        let ignoring = bia_mcp::ignore::ignoring(&format!("telegram:{chat_id}"));
        for msg in batch {
            if delivered >= CATCHUP_MAX_TOTAL {
                more.push(format!("telegram:{chat_id} ({})", d.title()));
                break;
            }
            if !announced && since > 0 {
                announced = true;
                Tg::global().inbound(
                    "system",
                    chat_id,
                    "",
                    &format!(
                        "[catch-up: Telegram messages that arrived while you were offline (since {}) follow, oldest first]",
                        crate::client::utc_hm(since)
                    ),
                );
            }
            let turn = lanes().reserve(&chat_id.to_string());
            match Tg::handle_inbound_message(client, msg, turn).await {
                Ok(true) if !ignoring => delivered += 1,
                Ok(_) => {}
                Err(e) => Tg::global().log(format!("catch-up deliver chat={chat_id}: {e}")),
            }
        }
        // no mark_read here: the agent sends read receipts as the model gets each message
    }
    if !more.is_empty() {
        more.dedup();
        if let Some(first) = more
            .first()
            .and_then(|m| m.split_whitespace().next())
            .and_then(|c| c.strip_prefix("telegram:"))
            .and_then(|c| c.parse::<i64>().ok())
        {
            Tg::global().inbound(
                "system",
                first,
                "",
                &format!("[catch-up: more messages from while you were offline were not shown, in {}; telegram_history(chat_id) shows them]", more.join(", ")),
            );
        }
    }
    watermark::advance(started);

    if delivered > 0 {
        Tg::global().log(format!(
            "catch-up: delivered {delivered} message(s) from while offline"
        ));
    }
    delivered
}

/// `HH:MM UTC` (with the date when it is not today).
pub fn utc_hm(t: i64) -> String {
    let now = watermark::now();
    let (h, m) = ((t / 3600) % 24, (t / 60) % 60);
    if now / 86_400 == t / 86_400 {
        format!("{h:02}:{m:02} UTC")
    } else {
        let days = t / 86_400;
        // civil date from days since 1970-01-01 (Howard Hinnant's algorithm)
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        format!("{year}-{month:02}-{day:02} {h:02}:{m:02} UTC")
    }
}

async fn run_update_loop(
    client: Client,
    mut call_rx: mpsc::UnboundedReceiver<CallCmd>,
    generation: u64,
) {
    let mut stream = client.stream_updates();
    // Outbound call audio (TTS + silence) is paced on per-call threads; see audio_out.
    let mut call_state = calls::CallLoopState::new();
    // Live locations that ran out or went quiet: checked twice a minute.
    let mut live_tick = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            biased;
            cmd = call_rx.recv() => {
                let Some(cmd) = cmd else { break; };
                call_state.handle_cmd(&client, &mut stream, cmd).await;
            }
            _ = live_tick.tick() => {
                live_sweep();
                texts().flush();
            }
            maybe = stream.next() => {
                let Some(upd) = maybe else { break; };
                match upd {
                    // Each message in a task of its own, like WhatsApp's: a slow one (a
                    // download, a transcription) holds up only what its chat sent after
                    // it, never other chats, edits or calls. Its turn is taken here, in
                    // arrival order.
                    Update::NewMessage(msg) => {
                        let turn = lanes().reserve(&marked_chat_id(msg.peer_id()).to_string());
                        let busy = watermark::busy();
                        let client = client.clone();
                        Tg::global().rt.spawn(async move {
                            let _busy = busy;
                            if let Err(e) = Tg::handle_inbound_message(&client, msg, turn).await {
                                Tg::global().log(format!("inbound error: {e}"));
                            }
                        });
                    }
                    Update::MessageEdited(msg) => {
                        // Live locations move by editing their message; real edits are
                        // reported with the old and new text, after the message itself.
                        let mut turn = lanes().reserve(&marked_chat_id(msg.peer_id()).to_string());
                        let client = client.clone();
                        Tg::global().rt.spawn(async move {
                            turn.wait().await;
                            handle_edit(&client, msg).await;
                        });
                    }
                    Update::MessageDeleted(del) => {
                        handle_message_deleted(del);
                    }
                    Update::Raw(raw) => {
                        if matches!(&raw.inner, tl::enums::Update::MessageReactions(_)) {
                            let (client, upd) = (client.clone(), raw.inner.clone());
                            Tg::global().rt.spawn(async move { handle_reaction_update(&client, &upd).await });
                        }
                        call_state.on_raw(&client, *raw).await;
                    }
                    _ => {}
                }
            }
        }
    }
    // Clear only if this loop still owns the global client, then auto-reconnect.
    let should_reconnect = {
        let mut g = Tg::global().inner.lock().unwrap();
        if g.generation != generation {
            false
        } else {
            if let Some(c) = g.client.take() {
                c.disconnect();
            }
            if let Some(s) = g.shutdown.take() {
                s.cancel();
            }
            g.call_tx = None;
            g.phase = "disconnected".into();
            !g.suppress_reconnect && Tg::session_exists()
        }
    };
    if should_reconnect {
        CATCHUP_DONE.store(false, Ordering::SeqCst);
        Tg::global().log("update loop ended; reconnecting");
        Tg::global().kick_reconnect();
    } else if Tg::global().inner.lock().unwrap().generation == generation {
        Tg::global().set_phase("disconnected");
    }
}

// Reserve a unique directory atomically, even for concurrent re-delivery.
fn reserve_album_dir(inbox: &std::path::Path, mid: &str) -> std::io::Result<String> {
    for i in 0..10000 {
        let dir = if i == 0 { format!("msg-{mid}") } else { format!("msg-{mid}-{i}") };
        match std::fs::create_dir(inbox.join(&dir)) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

async fn save_inbound_media(
    client: &Client,
    chat_id: i64,
    mid: &str,
    media: &tl::enums::MessageMedia,
) -> Result<String, String> {
    let inbox = Tg::files_dir()
        .join("inbox")
        .join("telegram")
        .join(chat_id.to_string());
    std::fs::create_dir_all(&inbox).map_err(|e| e.to_string())?;
    let stamp = chrono_stamp();
    // Named from Telegram's metadata (voice notes → .ogg, original file names kept);
    // a bare .bin hid voice notes from transcription.
    let dir = reserve_album_dir(&inbox, mid).map_err(|e| e.to_string())?;
    let name = format!("{dir}/{stamp}-{}", media_file_name(media));
    let dest = inbox.join(&name);
    // download_file, not download_media: that one takes documents only and failed every
    // photo with "media has no downloadable document for the requested quality"
    if let Err(e) = client.download_file(media, &dest).await {
        // nothing half-received stays behind
        let _ = std::fs::remove_file(&dest);
        let _ = std::fs::remove_dir(inbox.join(&dir));
        return Err(format!("download: {e}"));
    }
    Ok(format!("inbox/telegram/{chat_id}/{name}"))
}

/// Folders of downloads that were cut off by a stop or restart. Runs before the first download;
/// remove_dir leaves any folder that holds something.
pub fn sweep_inbox() {
    sweep_empty(&Tg::files_dir().join("inbox").join("telegram"));
}

fn sweep_empty(inbox: &std::path::Path) {
    for chat in std::fs::read_dir(inbox).into_iter().flatten().flatten() {
        for m in std::fs::read_dir(chat.path()).into_iter().flatten().flatten() {
            if m.file_name().to_string_lossy().starts_with("msg-") {
                let _ = std::fs::remove_dir(m.path());
            }
        }
    }
}

/// What a message that could not be downloaded carried, for the model's note.
fn media_kind(media: &tl::enums::MessageMedia) -> &'static str {
    use tl::enums::{Document, DocumentAttribute, MessageMedia};
    match media {
        MessageMedia::Photo(_) => "photo",
        MessageMedia::Document(md) => {
            if md.voice {
                return "voice message";
            }
            let Some(Document::Document(d)) = &md.document else {
                return "file";
            };
            for a in &d.attributes {
                match a {
                    DocumentAttribute::Audio(x) if x.voice => return "voice message",
                    DocumentAttribute::Audio(_) => return "audio file",
                    DocumentAttribute::Video(_) => return "video",
                    DocumentAttribute::Sticker(_) => return "sticker",
                    _ => {}
                }
            }
            "file"
        }
        MessageMedia::Poll(_) => "poll",
        MessageMedia::Dice(_) => "dice",
        MessageMedia::Game(_) => "game",
        MessageMedia::Story(_) => "story",
        MessageMedia::Invoice(_) => "invoice",
        MessageMedia::WebPage(_) => "link preview",
        _ => "attachment",
    }
}

/// `[reply to <id> from <who>: "…"]` for a message that answers another one: the quoted
/// part when the sender picked one, else the replied message's text (fetched; the text
/// cache when that fails). Topic roots in forum groups are not replies.
async fn reply_note(
    client: &Client,
    msg: &ferogram::update::IncomingMessage,
    chat_id: i64,
) -> Option<String> {
    let tl::enums::Message::Message(m) = &msg.raw else {
        return None;
    };
    let Some(tl::enums::MessageReplyHeader::MessageReplyHeader(h)) = &m.reply_to else {
        return None;
    };
    let id = h.reply_to_msg_id?;
    if h.forum_topic && h.reply_to_top_id.is_none() {
        return None;
    }
    let quote = h.quote_text.clone().unwrap_or_default();
    let (from, text) = match msg.get_reply_with(client).await {
        Ok(Some(r)) => {
            let from = if r.outgoing() {
                "you".to_string()
            } else {
                match r.sender_user_id().unwrap_or(0) {
                    0 => String::new(),
                    uid => user_label(client, uid).await,
                }
            };
            let text = match (r.text().unwrap_or(""), r.media()) {
                ("", Some(media)) => {
                    shared_text(media).unwrap_or_else(|| format!("[{}]", media_kind(media)))
                }
                (t, _) => t.to_string(),
            };
            (from, text)
        }
        _ => (
            String::new(),
            texts()
                .get(&format!("{chat_id}:{id}"))
                .map(|(_, t)| t)
                .unwrap_or_default(),
        ),
    };
    Some(bia_mcp::share::reply_text(
        &id.to_string(),
        &from,
        &text,
        &quote,
    ))
}

/// `[forwarded from <who>, sent <time>]` for a forwarded message: the original author
/// (a user, a channel or group and its signature, or the name a hidden account shows),
/// and when they wrote it.
async fn forward_note(client: &Client, raw: &tl::enums::Message) -> Option<String> {
    let tl::enums::Message::Message(m) = raw else {
        return None;
    };
    let tl::enums::MessageFwdHeader::MessageFwdHeader(h) = m.fwd_from.as_ref()?;
    let mut from = match &h.from_id {
        Some(p) => fwd_peer_label(client, p).await,
        None => h.from_name.clone().unwrap_or_default(),
    };
    if let Some(a) = h.post_author.as_deref().filter(|a| !a.trim().is_empty()) {
        from = if from.is_empty() {
            a.to_string()
        } else {
            format!("{from} ({a})")
        };
    }
    Some(bia_mcp::share::forward_text(&from, h.date as i64, false))
}

/// Who a forward came from: "you" for bia's own, a user's name, a channel or group title.
async fn fwd_peer_label(client: &Client, peer: &tl::enums::Peer) -> String {
    match peer {
        tl::enums::Peer::User(u) => {
            if my_user_id(client).await == Some(u.user_id) {
                "you".into()
            } else {
                user_label(client, u.user_id).await
            }
        }
        tl::enums::Peer::Channel(c) => {
            let access_hash = match client.resolve_to_input_peer(peer).await {
                Ok(tl::enums::InputPeer::Channel(ch)) => ch.access_hash,
                _ => 0,
            };
            let req = tl::functions::channels::GetChannels {
                id: vec![tl::enums::InputChannel::InputChannel(
                    tl::types::InputChannel {
                        channel_id: c.channel_id,
                        access_hash,
                    },
                )],
            };
            let chats = match client.invoke(&req).await {
                Ok(tl::enums::messages::Chats::Chats(x)) => x.chats,
                Ok(tl::enums::messages::Chats::Slice(x)) => x.chats,
                Err(_) => vec![],
            };
            chats
                .into_iter()
                .find_map(|ch| match ch {
                    tl::enums::Chat::Channel(x) if x.id == c.channel_id => {
                        Some(match x.username.as_deref().filter(|u| !u.is_empty()) {
                            Some(un) => format!("channel \"{}\" (@{un})", x.title),
                            None => format!("channel \"{}\"", x.title),
                        })
                    }
                    _ => None,
                })
                .unwrap_or_else(|| format!("channel:{}", c.channel_id))
        }
        tl::enums::Peer::Chat(c) => format!("chat:{}", c.chat_id),
    }
}

/// This account's username, lowercase ("" without one), cached after the first lookup.
async fn my_username(client: &Client) -> String {
    static ME: OnceLock<String> = OnceLock::new();
    if let Some(u) = ME.get() {
        return u.clone();
    }
    let Ok(me) = client.get_me().await else {
        return String::new();
    };
    ME.get_or_init(|| me.username.clone().unwrap_or_default().to_lowercase())
        .clone()
}

/// `[mentions: you, Ann (@ann, 123)]` for a message that tags people: a tag by name
/// carries the user id, an `@username` the name; Telegram also flags a tag of bia.
async fn mentions_note(client: &Client, msg: &ferogram::update::IncomingMessage) -> Option<String> {
    let text = msg.text().unwrap_or("");
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let span = |o: i32, l: i32| -> String {
        let (o, l) = (o.max(0) as usize, l.max(0) as usize);
        String::from_utf16_lossy(utf16.get(o..(o + l).min(utf16.len())).unwrap_or(&[]))
    };
    let me_id = my_user_id(client).await.unwrap_or(0);
    let me_name = my_username(client).await;
    let mut who: Vec<String> = Vec::new();
    if msg.mentioned() {
        who.push("you".into());
    }
    for e in msg.entities().into_iter().flatten() {
        match e {
            tl::enums::MessageEntity::MentionName(m) => {
                who.push(if m.user_id == me_id {
                    "you".into()
                } else {
                    user_label(client, m.user_id).await
                });
            }
            tl::enums::MessageEntity::Mention(m) => {
                let un = span(m.offset, m.length).trim_start_matches('@').to_string();
                if !me_name.is_empty() && un.to_lowercase() == me_name {
                    who.push("you".into());
                } else if !un.is_empty() {
                    who.push(format!("@{un}"));
                }
            }
            _ => {}
        }
    }
    bia_mcp::share::mentions_text(&who)
}

/// The members of a group bia can tag by name (`@Ann`): Telegram needs the user and its
/// access hash. A direct chat or a failed lookup gives none.
async fn taggable(
    client: &Client,
    chat_id: i64,
    text: &str,
) -> Vec<(tl::types::User, bia_mcp::share::Taggable)> {
    if chat_id >= 0 || !text.contains('@') {
        return vec![];
    }
    let list = match client.get_participants(chat_id, 200).await {
        Ok(l) => l,
        Err(e) => {
            Tg::global().log(format!("tags telegram:{chat_id}: {e}"));
            return vec![];
        }
    };
    let me = my_user_id(client).await.unwrap_or(0);
    list.into_iter()
        .filter(|p| p.user.id != me)
        .map(|p| {
            let u = p.user;
            let full = [u.first_name.as_deref(), u.last_name.as_deref()]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let mut names = vec![full.clone()];
            if let Some(f) = u
                .first_name
                .as_deref()
                .filter(|f| !f.is_empty() && *f != full)
            {
                names.push(f.to_string());
            }
            if let Some(un) = u.username.as_deref().filter(|s| !s.is_empty()) {
                names.push(un.to_string());
            }
            let number = u.phone.clone().unwrap_or_default();
            (u, bia_mcp::share::Taggable { names, number })
        })
        .collect()
}

/// [`formatted`] plus tags: `@Ann` or `@+number` of a member becomes a tag by name
/// (Telegram links an `@username` by itself, so that stays text).
fn formatted_tagged(
    md: &str,
    people: &[(tl::types::User, bia_mcp::share::Taggable)],
) -> (InputMessage, usize) {
    if people.is_empty() {
        return (formatted(md), 0);
    }
    let r = bia_mcp::md::rich(md);
    let members: Vec<bia_mcp::share::Taggable> = people.iter().map(|(_, t)| t.clone()).collect();
    let mut tags = Vec::new();
    for t in bia_mcp::share::find_tags(&r.text, &members) {
        let u = &people[t.who].0;
        let said = r.text[t.start + 1..t.end].to_lowercase();
        if u.username
            .as_deref()
            .is_some_and(|un| un.to_lowercase() == said)
        {
            continue;
        }
        let Some(hash) = u.access_hash else { continue };
        let offset = r.text[..t.start].encode_utf16().count() as i32;
        let length = r.text[t.start..t.end].encode_utf16().count() as i32;
        tags.push(tl::enums::MessageEntity::InputMessageEntityMentionName(
            tl::types::InputMessageEntityMentionName {
                offset,
                length,
                user_id: tl::enums::InputUser::InputUser(tl::types::InputUser {
                    user_id: u.id,
                    access_hash: hash,
                }),
            },
        ));
    }
    if tags.is_empty() {
        return (formatted(md), 0);
    }
    let n = tags.len();
    let mut ents = formatted_entities(&r);
    ents.extend(tags);
    (InputMessage::text(r.text).entities(ents), n)
}

/// This account's user id (cached after the first lookup).
async fn my_user_id(client: &Client) -> Option<i64> {
    static ME: OnceLock<i64> = OnceLock::new();
    if let Some(id) = ME.get() {
        return Some(*id);
    }
    let id = client.get_me().await.ok()?.id;
    Some(*ME.get_or_init(|| id))
}

/// Inbound messages to the model, in order per chat (see [`bia_mcp::lanes`]).
fn lanes() -> &'static bia_mcp::lanes::Lanes {
    static L: std::sync::LazyLock<bia_mcp::lanes::Lanes> =
        std::sync::LazyLock::new(Default::default);
    &L
}

/// Live locations per chat (`files/state/telegram-live.json`).
fn live() -> &'static bia_mcp::share::LiveTracker {
    static T: OnceLock<bia_mcp::share::LiveTracker> = OnceLock::new();
    T.get_or_init(|| {
        bia_mcp::share::LiveTracker::open(Tg::files_dir().join("state").join("telegram-live.json"))
    })
}

/// The model's markdown as Telegram shows it: plain text with formatting entities.
fn formatted(md: &str) -> InputMessage {
    let r = bia_mcp::md::rich(md);
    let ents = formatted_entities(&r);
    let m = InputMessage::text(r.text);
    if ents.is_empty() {
        m
    } else {
        m.entities(ents)
    }
}

fn formatted_entities(r: &bia_mcp::md::Rich) -> Vec<tl::enums::MessageEntity> {
    use bia_mcp::md::Style;
    r.spans
        .iter()
        .map(|sp| {
            let (offset, length) = (sp.offset as i32, sp.len as i32);
            match &sp.style {
                Style::Bold => {
                    tl::enums::MessageEntity::Bold(tl::types::MessageEntityBold { offset, length })
                }
                Style::Italic => tl::enums::MessageEntity::Italic(tl::types::MessageEntityItalic {
                    offset,
                    length,
                }),
                Style::Strike => tl::enums::MessageEntity::Strike(tl::types::MessageEntityStrike {
                    offset,
                    length,
                }),
                Style::Code => {
                    tl::enums::MessageEntity::Code(tl::types::MessageEntityCode { offset, length })
                }
                Style::Pre(language) => {
                    tl::enums::MessageEntity::Pre(tl::types::MessageEntityPre {
                        offset,
                        length,
                        language: language.clone(),
                    })
                }
                Style::Link(url) => {
                    tl::enums::MessageEntity::TextUrl(tl::types::MessageEntityTextUrl {
                        offset,
                        length,
                        url: url.clone(),
                    })
                }
                Style::Quote => {
                    tl::enums::MessageEntity::Blockquote(tl::types::MessageEntityBlockquote {
                        collapsed: false,
                        offset,
                        length,
                    })
                }
            }
        })
        .collect()
}

/// Telegram refused the formatting (ENTITY_BOUNDS_INVALID, ENTITY_TEXTURL_INVALID, …):
/// the message goes again as the markdown it was, so it is never lost over formatting.
fn entities_refused(err: &str) -> bool {
    err.contains("ENTIT")
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn geo_of(g: &tl::enums::GeoPoint) -> Option<(f64, f64, Option<u32>)> {
    match g {
        tl::enums::GeoPoint::GeoPoint(p) => {
            Some((p.lat, p.long, p.accuracy_radius.map(|a| a.max(0) as u32)))
        }
        tl::enums::GeoPoint::Empty => None,
    }
}

/// End of a live share (None: "until I stop") and whether it is already over. When the
/// sender stops early, Telegram shortens `period` to the time it ran.
fn live_until(date: i32, period: i32) -> (Option<u64>, bool) {
    if period == i32::MAX {
        return (None, false);
    }
    let until = (date.max(0) as u64).saturating_add(period.max(0) as u64);
    (Some(until), until <= now_secs())
}

/// Last known text of recent messages. A root-only cache, so as root it lives in
/// `/var/cache/bia/telegram-texts.json`, outside /home/bia (user bia's backups cannot read a
/// 0600 file); else `files/state/telegram-texts.json` (dev, tests). Moves the old one over.
fn texts() -> &'static bia_mcp::share::TextMemory {
    static T: OnceLock<bia_mcp::share::TextMemory> = OnceLock::new();
    T.get_or_init(|| {
        let old = Tg::files_dir().join("state").join("telegram-texts.json");
        let path = if unsafe { libc::geteuid() } == 0 && std::path::Path::new("/var/cache").is_dir()
        {
            let dir = PathBuf::from("/var/cache/bia");
            let _ = std::fs::create_dir_all(&dir);
            let new = dir.join("telegram-texts.json");
            if old.exists() {
                if !new.exists() && std::fs::rename(&old, &new).is_err() {
                    let _ = std::fs::copy(&old, &new);
                }
                let _ = std::fs::remove_file(&old);
            }
            new
        } else {
            old
        };
        bia_mcp::share::TextMemory::open(path, 5000)
    })
}

/// An edited message. Live locations: record the point (see `handle_live_edit`).
/// Otherwise a real edit by someone else reaches the model with when it was sent, when
/// it was edited, the old text and the new one. Hidden edits (link previews), edits that
/// do not change the text, and our own edits are not reported.
async fn handle_edit(client: &Client, msg: ferogram::update::IncomingMessage) {
    if msg.outgoing() {
        return;
    }
    if matches!(msg.media(), Some(tl::enums::MessageMedia::GeoLive(_))) {
        return handle_live_edit(client, msg).await;
    }
    if msg.edit_hide() {
        return;
    }
    let Some(edited) = msg.edit_date() else {
        return;
    };
    let chat_id = marked_chat_id(msg.peer_id());
    if chat_id == 0 || Tg::global().is_banned(chat_id) {
        return;
    }
    let mid = msg.id();
    let key = format!("{chat_id}:{mid}");
    let new = msg.text().unwrap_or("").to_string();
    let old = texts().get(&key);
    if old.as_ref().is_some_and(|(_, t)| *t == new) {
        return;
    }
    let uid = msg.sender_user_id().unwrap_or(0);
    let who = match uid {
        0 => format!("telegram:{chat_id}"),
        uid => user_label(client, uid).await,
    };
    let from = bia_mcp::members::From::new(
        if uid != 0 {
            format!("telegram:{uid}")
        } else {
            String::new()
        },
        chat_id < 0,
    );
    let sent = old.as_ref().map(|(s, _)| *s).or(Some(msg.date() as i64));
    let text = bia_mcp::share::edit_text(
        &mid.to_string(),
        sent,
        edited as i64,
        old.as_ref().map(|(_, t)| t.as_str()),
        &new,
    );
    texts().put(&key, msg.date() as i64, &new);
    Tg::global().inbound_by(
        &who,
        chat_id,
        &format!("{mid}-edit-{edited}"),
        &text,
        edited as i64,
        &from,
    );
}

/// A live location moved: record the point; tell the model only when the share was
/// stopped (or one started while bia was away).
async fn handle_live_edit(client: &Client, msg: ferogram::update::IncomingMessage) {
    let Some(tl::enums::MessageMedia::GeoLive(live_media)) = msg.media() else {
        return;
    };
    let Some((lat, lon, acc)) = geo_of(&live_media.geo) else {
        return;
    };
    let chat_id = marked_chat_id(msg.peer_id());
    if chat_id == 0 || Tg::global().is_banned(chat_id) {
        return;
    }
    let (until, stopped) = live_until(msg.date(), live_media.period);
    let chat = bia_mcp::share::live_key(
        &chat_id.to_string(),
        &msg.sender_user_id().unwrap_or(0).to_string(),
        chat_id < 0,
    );
    let who = match live().get(&chat) {
        Some(l) => l.who,
        None => match msg.sender_user_id().unwrap_or(0) {
            0 => format!("telegram:{chat_id}"),
            uid => user_label(client, uid).await,
        },
    };
    let now = now_secs();
    let id = format!("{}-live-{now}", msg.id());
    match live().seen(&chat, &who, lat, lon, acc, until, stopped, now) {
        bia_mcp::share::LiveEvent::Stopped => {
            if let Some(l) = live().get(&chat) {
                Tg::global().inbound(
                    &who,
                    chat_id,
                    &id,
                    &bia_mcp::share::live_ended_text(&l, now),
                );
            }
        }
        bia_mcp::share::LiveEvent::Started if !stopped => {
            if let Some(text) = shared_text(msg.media().unwrap()) {
                Tg::global().inbound(&who, chat_id, &id, &text);
            }
        }
        _ => {}
    }
}

/// Shares that ran out or went quiet: one line each to the model.
fn live_sweep() {
    let now = now_secs();
    for (chat, l) in live().sweep(now) {
        if let Ok(chat_id) = bia_mcp::share::live_chat(&chat).parse::<i64>() {
            Tg::global().inbound(
                &l.who,
                chat_id,
                &format!("live-end-{chat}-{now}"),
                &bia_mcp::share::live_ended_text(&l, now),
            );
        }
    }
}

/// Where someone sharing a live location in `target` is now.
impl Tg {
    pub fn live_location(&self, target: &str) -> Result<String, String> {
        let (chat_id, title, username) = self.resolve_target(target)?;
        match live().status_for_chat(&chat_id.to_string(), now_secs()) {
            Some(s) => Ok(s),
            None => Err(format!(
                "no live location from {} (ask them to share one)",
                Self::format_chat(chat_id, &title, &username)
            )),
        }
    }
}

/// Text for a shared location, venue, live location or contact (None for files).
fn shared_text(media: &tl::enums::MessageMedia) -> Option<String> {
    use bia_mcp::share;
    use tl::enums::{GeoPoint, MessageMedia};
    let point = |g: &GeoPoint| match g {
        GeoPoint::GeoPoint(p) => Some((p.lat, p.long, p.accuracy_radius.map(|a| a.max(0) as u32))),
        GeoPoint::Empty => None,
    };
    match media {
        MessageMedia::Geo(m) => {
            let (lat, lon, acc) = point(&m.geo)?;
            Some(share::location_text(lat, lon, "", "", acc, None, ""))
        }
        MessageMedia::GeoLive(m) => {
            let (lat, lon, acc) = point(&m.geo)?;
            Some(share::location_text(
                lat,
                lon,
                "",
                "",
                acc,
                Some(m.period.max(0) as u32),
                "",
            ))
        }
        MessageMedia::Venue(m) => {
            let (lat, lon, acc) = point(&m.geo)?;
            Some(share::location_text(
                lat, lon, &m.title, &m.address, acc, None, "",
            ))
        }
        MessageMedia::Contact(m) => {
            let mut card = if m.vcard.trim().is_empty() {
                share::Card::default()
            } else {
                share::parse_vcard(&m.vcard)
            };
            let name = format!("{} {}", m.first_name.trim(), m.last_name.trim())
                .trim()
                .to_string();
            if !name.is_empty() {
                card.name = name;
            }
            let phone = m.phone_number.trim();
            if !phone.is_empty() {
                let phone = if phone.starts_with('+') {
                    phone.to_string()
                } else {
                    format!("+{phone}")
                };
                let digits = |p: &str| p.chars().filter(|c| c.is_ascii_digit()).collect::<String>();
                if !card.phones.iter().any(|p| digits(p) == digits(&phone)) {
                    card.phones.insert(0, phone);
                }
            }
            let extra = if m.user_id != 0 {
                format!("on Telegram as chat {}", m.user_id)
            } else {
                String::new()
            };
            Some(share::contact_text(&card, &extra))
        }
        _ => None,
    }
}

/// File name for downloaded media: `voice.ogg`, the sender's file name, or `media.<ext>`.
fn media_file_name(media: &tl::enums::MessageMedia) -> String {
    use tl::enums::{Document, DocumentAttribute, MessageMedia};
    match media {
        MessageMedia::Photo(_) => "photo.jpg".into(),
        MessageMedia::Document(md) => {
            let Some(Document::Document(d)) = &md.document else {
                return "media.bin".into();
            };
            let mut voice = md.voice;
            let mut file_name = None;
            for a in &d.attributes {
                match a {
                    DocumentAttribute::Audio(x) => voice |= x.voice,
                    DocumentAttribute::Filename(f) => file_name = Some(f.file_name.clone()),
                    _ => {}
                }
            }
            let ext = ext_for_mime(&d.mime_type);
            if voice {
                return format!("voice.{}", if ext == "bin" { "ogg" } else { ext });
            }
            match file_name
                .map(|n| safe_file_name(&n))
                .filter(|n| !n.is_empty())
            {
                Some(n) if n.contains('.') => n,
                Some(n) => format!("{n}.{ext}"),
                None => format!("media.{ext}"),
            }
        }
        _ => "media.bin".into(),
    }
}

fn ext_for_mime(mime: &str) -> &'static str {
    match mime.split(';').next().unwrap_or("").trim() {
        "audio/ogg" | "audio/opus" | "application/ogg" => "ogg",
        "audio/mpeg" | "audio/mp3" => "mp3",
        "audio/mp4" | "audio/x-m4a" | "audio/aac" | "audio/m4a" => "m4a",
        "audio/wav" | "audio/x-wav" | "audio/wave" => "wav",
        "audio/flac" | "audio/x-flac" => "flac",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "text/plain" => "txt",
        _ => "bin",
    }
}

/// Keep letters, digits, `.`, `-`, `_`; no leading dots; at most 80 characters.
fn safe_file_name(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    s.trim_start_matches('.').chars().take(80).collect()
}

/// Notify the model that messages were deleted in a chat (`system|telegram:…|[deleted] …`).
fn handle_message_deleted(del: ferogram::update::MessageDeletion) {
    let tg = Tg::global();
    let ids = del.message_ids;
    if ids.is_empty() {
        return;
    }
    // Channel / supergroup deletes carry the channel id; private deletes do not.
    let chat_hint = del.channel_id.map(|c| -(c + 1_000_000_000_000));
    let mut keep = Vec::new();
    for id in &ids {
        if !tg.take_self_delete(*id) {
            keep.push(*id);
        }
    }
    let mut by_chat: HashMap<i64, Vec<i32>> = HashMap::new();
    {
        let ix = tg.msg_index.lock().unwrap();
        for id in &keep {
            let chat = chat_hint.or_else(|| ix.chat_of(*id));
            let Some(chat) = chat else {
                continue;
            };
            if tg.is_banned(chat) {
                continue;
            }
            by_chat.entry(chat).or_default().push(*id);
        }
    }
    if let Ok(mut ix) = tg.msg_index.lock() {
        ix.forget(&ids);
    }
    for (chat_id, mids) in by_chat {
        let list = mids
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let first = mids.first().map(|i| i.to_string()).unwrap_or_default();
        let body = if mids.len() == 1 {
            format!("[deleted] {list}")
        } else {
            format!("[deleted] {} messages: {list}", mids.len())
        };
        tg.inbound("system", chat_id, &first, &body);
    }
}

/// Deliver an inbound reaction update to the model (skip own-reaction echoes).
async fn handle_reaction_update(client: &Client, upd: &tl::enums::Update) {
    let tl::enums::Update::MessageReactions(u) = upd else {
        return;
    };
    let chat_id = encode_bot_api_id(&u.peer);
    if chat_id == 0 {
        return;
    }
    let tg = Tg::global();
    if tg.is_banned(chat_id) {
        return;
    }

    let reactions = match &u.reactions {
        tl::enums::MessageReactions::MessageReactions(r) => r,
    };

    // Skip updates that only reflect our own reaction (tool echo).
    if let Some(recent) = &reactions.recent_reactions {
        let mut saw_unread = false;
        let mut only_mine = true;
        for rr in recent {
            let tl::enums::MessagePeerReaction::MessagePeerReaction(p) = rr;
            if p.unread {
                saw_unread = true;
                if !p.my {
                    only_mine = false;
                }
            }
        }
        if saw_unread && only_mine {
            return;
        }
    }

    let summary = format_reaction_summary(reactions);
    let body = if summary.is_empty() {
        "[reaction] cleared".to_string()
    } else {
        format!("[reaction] {summary}")
    };

    // Prefer a non-my unread reactor as the identity; else the chat.
    let identity = {
        let mut uid = 0i64;
        if let Some(recent) = &reactions.recent_reactions {
            for rr in recent {
                let tl::enums::MessagePeerReaction::MessagePeerReaction(p) = rr;
                if p.unread && !p.my {
                    if let tl::enums::Peer::User(user) = &p.peer_id {
                        uid = user.user_id;
                        break;
                    }
                }
            }
        }
        if uid != 0 {
            user_label(client, uid).await
        } else {
            format!("telegram:{chat_id}")
        }
    };
    tg.inbound(&identity, chat_id, &u.msg_id.to_string(), &body);
}

fn format_reaction_emoji(r: &tl::enums::Reaction) -> String {
    match r {
        tl::enums::Reaction::Emoji(e) => e.emoticon.clone(),
        tl::enums::Reaction::CustomEmoji(c) => format!("custom:{}", c.document_id),
        tl::enums::Reaction::Paid => "⭐".into(),
        tl::enums::Reaction::Empty => String::new(),
    }
}

fn format_reaction_summary(r: &tl::types::MessageReactions) -> String {
    let mut parts = Vec::new();
    for res in &r.results {
        let tl::enums::ReactionCount::ReactionCount(c) = res;
        let emoji = format_reaction_emoji(&c.reaction);
        if emoji.is_empty() || c.count <= 0 {
            continue;
        }
        if c.count == 1 {
            parts.push(emoji);
        } else {
            parts.push(format!("{emoji}×{}", c.count));
        }
    }
    parts.join(" ")
}

/// Name and id of a Telegram user as a member: (telegram:<id>, name).
fn member_of(u: &tl::types::User) -> bia_mcp::members::Member {
    let name = [u.first_name.as_deref(), u.last_name.as_deref()]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let name = match u.username.as_deref().filter(|s| !s.is_empty()) {
        Some(un) if name.is_empty() => format!("@{un}"),
        Some(un) => format!("{name} (@{un})"),
        None => name,
    };
    bia_mcp::members::Member {
        id: format!("telegram:{}", u.id),
        name,
    }
}

/// Tell the agent who is in a group (bia left out; a big group only as partial).
async fn send_members(client: &Client, chat_id: i64, peer: Option<tl::enums::Peer>) {
    let Some(peer) = peer else { return };
    let limit = bia_mcp::members::MAX_LISTED + 2;
    let list = match client.get_participants(peer, limit as i32).await {
        Ok(l) => l,
        Err(e) => {
            Tg::global().log(format!("members telegram:{chat_id}: {e}"));
            return;
        }
    };
    let me = my_user_id(client)
        .await
        .map(|i| format!("telegram:{i}"))
        .unwrap_or_default();
    let full = list.len() >= limit;
    let members: Vec<bia_mcp::members::Member> = list.iter().map(|p| member_of(&p.user)).collect();
    let snap = bia_mcp::members::Snapshot::new(
        &format!("telegram:{chat_id}"),
        "",
        members,
        &me,
        if full {
            bia_mcp::members::MAX_LISTED + 1
        } else {
            0
        },
    );
    Tg::global().members(&snap);
}

/// A service message that adds or removes members: tell the agent. Returns whether it was one.
async fn member_action(
    client: &Client,
    chat_id: i64,
    actor: i64,
    action: &tl::enums::MessageAction,
) -> bool {
    use tl::enums::MessageAction as A;
    let (op, ids): (&str, Vec<i64>) = match action {
        A::ChatAddUser(a) => ("join", a.users.clone()),
        A::ChatJoinedByLink(_) | A::ChatJoinedByRequest => ("join", vec![actor]),
        A::ChatDeleteUser(a) => ("leave", vec![a.user_id]),
        _ => return false,
    };
    let channel = format!("telegram:{chat_id}");
    let me = my_user_id(client).await.unwrap_or(0);
    let by = if actor != 0 {
        format!("telegram:{actor}")
    } else {
        String::new()
    };
    for id in ids.into_iter().filter(|&i| i != 0) {
        if id == me {
            // bia itself was added or removed: list the group again at its next message
            bia_mcp::members::tracker().forget(&channel);
            continue;
        }
        let name = match client
            .get_users_by_id(&[id])
            .await
            .ok()
            .and_then(|u| u.into_iter().flatten().next())
        {
            Some(u) => match &u.raw {
                tl::enums::User::User(x) => member_of(x).name,
                _ => String::new(),
            },
            None => String::new(),
        };
        let who = format!("telegram:{id}");
        let ev = if op == "join" {
            bia_mcp::members::Change::join(&channel, "", &who, &name, &by)
        } else {
            bia_mcp::members::Change::leave(&channel, "", &who, &name, &by)
        };
        Tg::global().member_event(&ev);
    }
    true
}

async fn user_label(client: &Client, user_id: i64) -> String {
    match client.get_users_by_id(&[user_id]).await {
        Ok(users) => users
            .into_iter()
            .flatten()
            .next()
            .map(|u| {
                // the id too: the model finds them by it (contacts, chat levels, joins)
                let name = u.full_name();
                if let Some(un) = u.username() {
                    if !un.is_empty() {
                        return format!("{name} (@{un}, {user_id})");
                    }
                }
                if name.is_empty() {
                    format!("user:{user_id}")
                } else {
                    format!("{name} ({user_id})")
                }
            })
            .unwrap_or_else(|| format!("user:{user_id}")),
        Err(_) => format!("user:{user_id}"),
    }
}

async fn resolve_target_async(
    client: &Client,
    target: &str,
) -> Result<(i64, String, String), String> {
    let peer = client
        .resolve(target)
        .await
        .map_err(|e| format!("resolve: {e}"))?;
    let chat_id = encode_bot_api_id(&peer);
    ensure_access(client, &peer, chat_id).await?;
    let (title, username) = peer_label(client, &peer).await;
    Ok((chat_id, title, username))
}

/// A user or channel known only by id needs its access hash, which Telegram hands out
/// with messages, dialogs, contacts and resolves. When it is missing, the contact list
/// and the recent dialogs are loaded (they carry it); if it is still missing, the model
/// is told how to get it.
async fn ensure_access(
    client: &Client,
    peer: &tl::enums::Peer,
    chat_id: i64,
) -> Result<(), String> {
    if matches!(peer, tl::enums::Peer::Chat(_)) || client.resolve_to_input_peer(peer).await.is_ok()
    {
        return Ok(());
    }
    let _ = client.get_contacts().await;
    let _ = client.get_dialogs(200).await;
    if client.resolve_to_input_peer(peer).await.is_ok() {
        return Ok(());
    }
    Err(match peer {
        tl::enums::Peer::User(_) => format!(
            "Telegram has not given bia access to user {chat_id} yet (they never wrote to bia, are not in its contacts and share no chat it has loaded). \
             Find them with telegram_resolve by @username or phone number (that gives access), or ask them to write to bia first, then try again"
        ),
        _ => format!(
            "Telegram has not given bia access to chat {chat_id} yet: find it with telegram_resolve by @username or invite link, or open it once from a message in it, then try again"
        ),
    })
}

fn normalize_target(target: &str) -> String {
    let t = target.trim();
    t.strip_prefix("telegram:")
        .or_else(|| t.strip_prefix("telegram-"))
        .unwrap_or(t)
        .trim()
        .to_string()
}

fn encode_bot_api_id(peer: &tl::enums::Peer) -> i64 {
    match peer {
        tl::enums::Peer::User(u) => u.user_id,
        tl::enums::Peer::Chat(c) => -c.chat_id,
        tl::enums::Peer::Channel(c) => -(c.channel_id + 1_000_000_000_000),
    }
}

fn marked_chat_id(peer: Option<&tl::enums::Peer>) -> i64 {
    peer.map(encode_bot_api_id).unwrap_or(0)
}

async fn peer_label(client: &Client, peer: &tl::enums::Peer) -> (String, String) {
    match peer {
        tl::enums::Peer::User(u) => match client.get_users_by_id(&[u.user_id]).await {
            Ok(users) => match users.into_iter().flatten().next() {
                Some(u) => {
                    let name = u.full_name();
                    let un = u.username().unwrap_or("").to_string();
                    (
                        if name.is_empty() {
                            format!("user:{}", u.id())
                        } else {
                            name
                        },
                        un,
                    )
                }
                None => (format!("user:{}", u.user_id), String::new()),
            },
            Err(_) => (format!("user:{}", u.user_id), String::new()),
        },
        tl::enums::Peer::Chat(c) => (format!("chat:{}", c.chat_id), String::new()),
        tl::enums::Peer::Channel(c) => (format!("channel:{}", c.channel_id), String::new()),
    }
}

fn is_voice_file(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "ogg" | "oga" | "opus"))
}

/// Duration and waveform of an audio file (zero and none if it cannot be decoded).
fn voice_meta(p: &Path) -> (f32, Vec<u8>) {
    match bia_speech::audio::decode_file(p) {
        Ok(x) if !x.is_empty() => (
            x.len() as f32 / 16_000.0,
            bia_speech::audio::telegram_waveform(&x),
        ),
        _ => (0.0, vec![]),
    }
}

/// An uploaded OGG/Opus file as a Telegram voice message (voice bubble, not a file).
fn voice_media(
    uploaded: &ferogram::media::UploadedFile,
    secs: f32,
    waveform: Vec<u8>,
) -> tl::enums::InputMedia {
    let mut media = uploaded.as_auto_media();
    if let tl::enums::InputMedia::UploadedDocument(d) = &mut media {
        d.mime_type = "audio/ogg".into();
        d.force_file = false;
        // Same attributes as Telethon's voice_note: the voice-flagged audio attribute
        // plus the file name.
        d.attributes = vec![
            tl::enums::DocumentAttribute::Audio(tl::types::DocumentAttributeAudio {
                voice: true,
                duration: secs.ceil() as i32,
                title: None,
                performer: None,
                waveform: (!waveform.is_empty()).then_some(waveform),
            }),
            tl::enums::DocumentAttribute::Filename(tl::types::DocumentAttributeFilename {
                file_name: "voice.ogg".into(),
            }),
        ];
    }
    media
}

fn is_audio(rel: &str) -> bool {
    let l = rel.to_ascii_lowercase();
    [
        ".ogg", ".oga", ".opus", ".wav", ".mp3", ".m4a", ".aac", ".flac", ".webm",
    ]
    .iter()
    .any(|e| l.ends_with(e))
}

/// A received voice/audio message for the model: `[voice message, 4.2s, whisper-base 1.3s] [speech ru] …`, then
/// the message's own lines (file: …), then a notice if a language was just learned.
fn with_transcript(heard: Result<bia_speech::Heard, String>, text: &str, _file: &str) -> String {
    match heard {
        Ok(h) => {
            let mut out = format!("{}\n{text}", h.voice_head());
            if let Some(n) = h.notice {
                out.push('\n');
                out.push_str(&n);
            }
            out
        }
        Err(e) => format!("[voice message, transcription failed: {e}]\n{text}"),
    }
}

pub(crate) fn resolve_file_path(root: &Path, f: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(f);
    let abs = if p.is_absolute() {
        p
    } else {
        root.join(f.trim_start_matches('/'))
    };
    if !abs.exists() {
        return Err(format!("file not found: {}", abs.display()));
    }
    Ok(abs)
}

fn bans_path() -> PathBuf {
    Tg::files_dir().join("state").join("telegram-bans.json")
}

fn read_bans() -> HashSet<i64> {
    let Some(v) = bia_mcp::statefile::read::<serde_json::Value>(&bans_path()) else {
        return HashSet::new();
    };
    v.get("chats")
        .and_then(|c| c.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_i64()).collect::<HashSet<_>>())
        .unwrap_or_default()
}

fn write_bans(ids: &[i64]) -> Result<(), String> {
    let v = serde_json::json!({ "chats": ids });
    bia_mcp::statefile::write_json(&bans_path(), &v).map_err(|e| e.to_string())?;
    unsafe { libc::sync() };
    Ok(())
}

fn chrono_stamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86400;
    let tod = secs % 86400;
    let h = tod / 3600;
    let m = (tod % 3600) / 60;
    let s = tod % 60;
    let z = days + 719468;
    let era = z / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}{mo:02}{d:02}-{h:02}{m:02}{s:02}")
}

// Keep Arc import used if we add shared state later.
#[allow(dead_code)]
fn _keep_arc() {
    let _ = Arc::new(());
}

/// Inbound messages that arrived before the agent link (`set_ctx`) existed; delivered
/// when it is set instead of being lost (at most 500 kept).
type Held = (String, String, String, String, i64, bia_mcp::members::From);

fn held_inbound() -> &'static Mutex<Vec<Held>> {
    static H: OnceLock<Mutex<Vec<Held>>> = OnceLock::new();
    H.get_or_init(|| Mutex::new(Vec::new()))
}

fn hold_inbound(
    identity: &str,
    channel: &str,
    id: &str,
    text: &str,
    issued: i64,
    from: &bia_mcp::members::From,
) {
    // held ones reach the agent later: keep when they came even without Telegram's date
    let issued = if issued > 0 {
        issued
    } else {
        now_secs() as i64
    };
    if let Ok(mut h) = held_inbound().lock() {
        if h.len() < 500 {
            h.push((
                identity.to_string(),
                channel.to_string(),
                id.to_string(),
                text.to_string(),
                issued,
                from.clone(),
            ));
        }
    }
}

/// `, message id N` (or `ids N, M`) for a send result; empty when Telegram returned no id.
/// Resolves once `cancelled` turns true (checked every 250 ms).
pub(crate) async fn until_cancelled(cancelled: &dyn Fn() -> bool) {
    while !cancelled() {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

fn id_note(ids: &[i32]) -> String {
    let ids: Vec<String> = ids
        .iter()
        .filter(|i| **i > 0)
        .map(|i| i.to_string())
        .collect();
    if ids.is_empty() {
        String::new()
    } else {
        format!(", message id {}", ids.join(", "))
    }
}

#[cfg(test)]
mod shared_tests {
    use super::*;

    #[test]
    fn one_folder_per_message_and_only_empty_ones_are_swept() {
        let d = std::env::temp_dir().join(format!("bia-tg-inbox-{}", std::process::id()));
        let chat = d.join("-100");
        std::fs::create_dir_all(chat.join("other")).unwrap();
        assert_eq!(reserve_album_dir(&chat, "7").unwrap(), "msg-7");
        assert_eq!(reserve_album_dir(&chat, "7").unwrap(), "msg-7-1");
        std::fs::write(chat.join("msg-7/photo.jpg"), "x").unwrap();
        sweep_empty(&d);
        assert!(chat.join("msg-7/photo.jpg").exists() && chat.join("other").exists());
        assert!(!chat.join("msg-7-1").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    fn geo(lat: f64, long: f64) -> tl::enums::GeoPoint {
        tl::enums::GeoPoint::GeoPoint(tl::types::GeoPoint {
            long,
            lat,
            access_hash: 0,
            accuracy_radius: Some(15),
        })
    }

    #[test]
    fn locations_and_contacts_become_text() {
        use tl::enums::MessageMedia as M;
        let pin = M::Geo(tl::types::MessageMediaGeo {
            geo: geo(52.520008, 13.404954),
        });
        assert_eq!(
            shared_text(&pin).unwrap(),
            "[location] 52.520008, 13.404954 (±15 m) https://maps.google.com/?q=52.520008,13.404954"
        );
        let venue = M::Venue(tl::types::MessageMediaVenue {
            geo: geo(48.8584, 2.2945),
            title: "Eiffel Tower".into(),
            address: "Champ de Mars".into(),
            provider: String::new(),
            venue_id: String::new(),
            venue_type: String::new(),
        });
        assert!(shared_text(&venue)
            .unwrap()
            .starts_with("[location] Eiffel Tower, Champ de Mars — 48.858400, 2.294500"));
        let live = M::GeoLive(tl::types::MessageMediaGeoLive {
            geo: geo(1.0, 2.0),
            heading: None,
            period: 3600,
            proximity_notification_radius: None,
        });
        assert!(shared_text(&live)
            .unwrap()
            .contains("[live location] 1.000000, 2.000000 (±15 m) (sharing live for 1 h)"));
        let contact = M::Contact(tl::types::MessageMediaContact {
            phone_number: "491701234567".into(),
            first_name: "Jane".into(),
            last_name: "Doe".into(),
            vcard: "BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Jane Doe\r\nTEL:+49 170 1234567\r\nEMAIL:jane@example.com\r\nEND:VCARD".into(),
            user_id: 42,
        });
        assert_eq!(
            shared_text(&contact).unwrap(),
            "[contact] Jane Doe, +49 170 1234567, jane@example.com; on Telegram as chat 42"
        );
        let bare = M::Contact(tl::types::MessageMediaContact {
            phone_number: "15551234567".into(),
            first_name: "Bob".into(),
            last_name: String::new(),
            vcard: String::new(),
            user_id: 0,
        });
        assert_eq!(shared_text(&bare).unwrap(), "[contact] Bob, +15551234567");
        assert!(shared_text(&M::Geo(tl::types::MessageMediaGeo {
            geo: tl::enums::GeoPoint::Empty
        }))
        .is_none());
    }

    #[test]
    fn live_share_timing() {
        let now = now_secs() as i32;
        assert_eq!(
            live_until(now - 60, i32::MAX),
            (None, false),
            "until I stop"
        );
        let (until, over) = live_until(now - 60, 3600);
        assert_eq!((until, over), (Some((now - 60 + 3600) as u64), false));
        // stopped early: Telegram shortens period to the time it ran
        assert!(live_until(now - 600, 300).1);
    }
}
