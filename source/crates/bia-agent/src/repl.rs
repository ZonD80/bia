//! The prompt loop: commands, chat turns, tool rounds, streaming output, persistence.
use crate::console::{
    Console, Inbound, BCYAN, BGREEN, BOLD, CYAN, GRAY, GREEN, RED, RESET, YELLOW,
};
use crate::llm::{Llm, LocalSpec};
use crate::remote::{Entry, Models, Remote};
use crate::state;
use crate::tools::{
    envelope, human, normalize_history, Msg, Role, ToolCall, ToolFormat, Tools, CH_CONSOLE,
    ID_SYSTEM,
};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

/// A profile note (`system|profile`): what holds now, kept in profiles.rs. It is never
/// reflected; a reflection drops it with the span, and the newest text comes back before the
/// next step (refresh_profiles).
fn is_profile_note(m: &Msg) -> bool {
    m.role == Role::User
        && m.content
            .strip_prefix(ID_SYSTEM)
            .and_then(|r| r.strip_prefix('|'))
            .and_then(|r| r.strip_prefix(crate::profiles::CH_PROFILE))
            .is_some_and(|r| r.starts_with('|'))
}

/// Keep of the profile notes only the newest of each subject in `here`.
fn stale_profiles(history: &mut Vec<Msg>, here: &std::collections::HashSet<String>) {
    let subject = |m: &Msg| -> Option<String> {
        let rest = m.content.split_once("[profile ")?.1;
        Some(rest[..rest.find(']')?].rsplit_once(" v")?.0.to_string())
    };
    let mut newest = std::collections::HashSet::new();
    let mut keep: Vec<bool> = history
        .iter()
        .rev()
        .map(|m| {
            !is_profile_note(m)
                || subject(m).is_none_or(|s| here.contains(&s) && newest.insert(s))
        })
        .collect();
    keep.reverse();
    let mut k = keep.into_iter();
    history.retain(|_| k.next().unwrap_or(true));
}

/// Whether folding these reflections can free anything: the parts of one single reflection
/// would only be written again, as many as before (an overfull context went round and round
/// on that).
fn worth_folding(spine: &[Msg]) -> bool {
    let bundle = |m: &Msg| crate::memory::stub_field(&m.content, "bundle").filter(|b| b != "calendar");
    let first = spine.first().and_then(bundle);
    first.is_none() || spine.iter().any(|m| bundle(m) != first)
}

/// The reflections at the start of the context take more room than the work after them.
fn spine_outweighs(spine: &[Msg], tail: &[Msg]) -> bool {
    est_tokens(spine) >= est_tokens(tail)
}

/// char/4 of messages: a rough token count, scaled by `Repl::scaled` to the brain's own.
fn est_tokens(msgs: &[Msg]) -> usize {
    msgs.iter()
        .map(|m| {
            let calls: usize = m
                .tool_calls
                .iter()
                .map(|c| c.name.len() + c.args.to_string().chars().count() + 16)
                .sum();
            (m.content.chars().count() + calls).div_ceil(4)
        })
        .sum()
}

/// The rate (tokens per char/4) after the brain counted `tokens` for a history of `est`, `last`
/// being its previous count and the history then (0: none). It comes from the growth, but a
/// small growth can be off by much: the whole history at that rate, with `overhead` (system
/// prompt and tools), is never more than what the brain has just counted.
fn learned_rate(rate: f64, last: (u64, usize), tokens: u64, est: usize, overhead: usize) -> f64 {
    let (t0, h0) = last;
    let rate = if t0 > 0 && est >= h0 + 500 && tokens > t0 {
        ((tokens - t0) as f64 / (est - h0) as f64).clamp(0.8, 3.0)
    } else {
        rate
    };
    if est == 0 {
        return rate;
    }
    let most = (tokens as usize).saturating_sub(overhead) as f64 / est as f64;
    rate.min(most.max(0.5))
}

/// Language of the first `[speech xx]` tag in a message (`?` = not learned yet).
fn speech_lang(text: &str) -> Option<String> {
    let i = text.find("[speech ")?;
    let rest = &text[i + 8..];
    let code = rest[..rest.find(']')?].trim().trim_end_matches('?');
    (!code.is_empty() && code.len() <= 4 && code.chars().all(|c| c.is_ascii_lowercase()))
        .then(|| code.to_string())
}

/// The physical console (screen, serial). Every other channel — web included — is a bus.
fn local_channel(ch: &str) -> bool {
    ch == CH_CONSOLE
}

/// Run `bia-update <args>` and stream stderr lines to `on_line`. Blocks until exit/reboot.
fn run_bia_update(args: &[&str], mut on_line: impl FnMut(&str)) -> Result<(), String> {
    let mut child = Command::new("/usr/local/sbin/bia-update")
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("bia-update: {e}"))?;
    if let Some(err) = child.stderr.take() {
        for line in BufReader::new(err).lines().flatten() {
            if !line.is_empty() {
                on_line(&line);
            }
        }
    }
    let status = child.wait().map_err(|e| format!("bia-update: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("exit {}", status.code().unwrap_or(-1)))
    }
}

/// MCP functions that change models.json; the agent reloads (and tests) the brain after them.
fn is_model_tool(name: &str) -> bool {
    matches!(
        name,
        "system_model_use"
            | "system_model_chatgpt"
            | "system_model_back"
            | "system_model_pick"
            | "system_model_delete"
    )
}

/// system_model_use with only voice_* fields: how bia hears and speaks changes, the brain
/// does not, so there is nothing to test.
fn voice_only(name: &str, args: &Value) -> bool {
    name == "system_model_use"
        && ["api_key", "model", "base_url", "provider", "api", "ctx"]
            .iter()
            .all(|k| args.get(*k).is_none_or(|v| v.is_null() || v.as_str() == Some("")))
        && args
            .as_object()
            .is_some_and(|o| o.keys().any(|k| k.starts_with("voice_")))
}

/// bia's own GGUF (`spec`) gets a models.json entry the first time it is seen: the brain
/// when the list is empty, else the last fallback. One that was removed on purpose is not
/// added back (models.json remembers the files it has seen). Returns a boot line when added.
pub fn offer_local(models_path: &std::path::Path, spec: &crate::llm::LocalSpec) -> Option<String> {
    let mut m = Models::load(models_path).unwrap_or_default();
    let gguf = spec.path.to_string_lossy().to_string();
    if m.gguf_seen.contains(&gguf) {
        return None;
    }
    m.gguf_seen.push(gguf.clone());
    let name = spec
        .path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "local".into());
    let e = Entry {
        provider: "local".into(),
        api: "openai".into(),
        base_url: bia_models::local_url(),
        model: name,
        gguf,
        ..Default::default()
    };
    let label = e.label();
    let first = m.models.is_empty();
    if first {
        m.put_first(e);
    } else if !m.push_last(e) {
        let _ = m.save(models_path);
        return None;
    }
    if let Some(files) = models_path.parent().and_then(std::path::Path::parent) {
        let _ = m.save(models_path);
        own_like_files(models_path, files);
    }
    unsafe { libc::sync() };
    Some(format!(
        "models.json: bia's own model {label} added {}",
        if first { "as the brain" } else { "as the last fallback" }
    ))
}

/// Sampling of bia's own local model, as llama-server takes it in a chat request.
fn sampling_json(s: &crate::config::SamplingCfg) -> Value {
    serde_json::json!({
        "temperature": s.temperature,
        "top_k": s.top_k,
        "top_p": s.top_p,
        "min_p": s.min_p,
        "repeat_penalty": s.repeat_penalty,
        "repeat_last_n": s.repeat_last_n,
    })
}

/// Pause before the failing cloud brain gets its one more try (repl `fall_back`).
const FALLBACK_PAUSE_SECS: u64 = 10;
/// Rounds of the fallback (main brain, then every earlier one) before a turn gives up.
const FALLBACK_ROUNDS: u32 = 3;
/// Pause between the fallback's rounds.
const FALLBACK_ROUND_PAUSE_SECS: u64 = 30;
/// How long the fallback waits for a job that is changing models.json (a ChatGPT sign-in
/// may wait for a person much longer).
const MODEL_JOB_WAIT_SECS: u64 = 180;

/// System notice after the brain failed and another entry of models.json (`kind`: `#n label`)
/// took over; `tried` are entries before it that failed too.
fn fallback_notice(
    kind: &str,
    main: &str,
    err: &str,
    tried: &[String],
    now: &str,
    stale: &[(usize, String, u64, String)],
) -> String {
    let flat =
        |s: &str| trunc_bytes(&s.split_whitespace().collect::<Vec<_>>().join(" "), 600).to_string();
    let also = if tried.is_empty() {
        String::new()
    } else {
        format!(
            " Also failed: {}.",
            tried.iter().map(|t| flat(t)).collect::<Vec<_>>().join("; ")
        )
    };
    format!(
        "Brain switched to {kind}: the brain {main} stopped working with error: {}.{also} Now answering: {now}. \
Tell root right away on the channel where root last wrote to you (web if unsure), in their language: which brain failed, the error in plain words, and which brain answers now. \
model_back (mcp/system) switches back to {main} once it works again (a new key, credit or plan); model_use sets another one.{} Then carry on with the conversation.",
        flat(err),
        stale_offer(stale)
    )
}

/// The part of a switch notice about saved brains that keep failing: offer root to delete them.
fn stale_offer(stale: &[(usize, String, u64, String)]) -> String {
    if stale.is_empty() {
        return String::new();
    }
    let flat =
        |s: &str| trunc_bytes(&s.split_whitespace().collect::<Vec<_>>().join(" "), 200).to_string();
    let list = stale
        .iter()
        .map(|(n, label, fails, e)| format!("#{n} {label} ({fails} failures in a row, last: {})", flat(e)))
        .collect::<Vec<_>>()
        .join("; ");
    format!(
        " Brains that keep failing: {list}. In the same message, ask root whether to delete them; on a yes call model_delete (mcp/system) with their numbers. \
You may delete one without asking when its error shows it can never work again (a revoked or deleted key, a model that no longer exists)."
    )
}

/// The agent's own words to root when no brain answers at all (no model to write them).
fn no_brain_message(main: &str, err: &str, tried: &[String]) -> String {
    let flat =
        |s: &str| trunc_bytes(&s.split_whitespace().collect::<Vec<_>>().join(" "), 300).to_string();
    let also = if tried.is_empty() {
        String::new()
    } else {
        format!(
            " Saved brains tried as well: {}.",
            tried.iter().map(|t| flat(t)).collect::<Vec<_>>().join("; ")
        )
    };
    format!(
        "bia: no brain answers, so I cannot reply to anyone. My brain {main} fails: {}.{also} \
I keep trying at every new message. To fix it, top up or renew that brain's key, or pick a working one with /model on the console.",
        flat(err)
    )
}

/// Argument names whose values are never echoed or written to the conversation.
fn secret_arg(name: &str) -> bool {
    let n = name.to_lowercase();
    ["key", "token", "password", "secret", "passphrase"]
        .iter()
        .any(|w| n.contains(w))
}

/// `args` as JSON with secret values masked, for the console and the conversation.
fn masked_args(args: &Value) -> String {
    let mut a = args.clone();
    if let Some(o) = a.as_object_mut() {
        for (k, v) in o.iter_mut() {
            if secret_arg(k) {
                *v = Value::String("…".into());
            }
        }
    }
    a.to_string()
}

/// Parse one typed answer for a schema property. `Ok(None)` = left out.
fn parse_arg(line: &str, prop: &Value) -> Result<Option<Value>, String> {
    let t = line.trim();
    if t.is_empty() {
        return Ok(None);
    }
    let ty = prop["type"].as_str().unwrap_or("string");
    let v = match ty {
        "integer" => Value::from(
            t.parse::<i64>()
                .map_err(|_| "a whole number, please".to_string())?,
        ),
        "number" => Value::from(
            t.parse::<f64>()
                .map_err(|_| "a number, please".to_string())?,
        ),
        "boolean" => match t.to_lowercase().as_str() {
            "y" | "yes" | "true" | "1" | "on" => Value::Bool(true),
            "n" | "no" | "false" | "0" | "off" => Value::Bool(false),
            _ => return Err("yes or no, please".into()),
        },
        "array" | "object" => serde_json::from_str(t)
            .ok()
            .filter(|v: &Value| {
                if ty == "array" {
                    v.is_array()
                } else {
                    v.is_object()
                }
            })
            .or_else(|| {
                (ty == "array")
                    .then(|| Value::from(t.split(',').map(|x| x.trim()).collect::<Vec<_>>()))
            })
            .ok_or_else(|| format!("JSON {ty}, please"))?,
        _ => Value::String(line.to_string()),
    };
    if let Some(choices) = prop["enum"].as_array() {
        if !choices.contains(&v) {
            return Err(format!("one of {}", Value::Array(choices.clone())));
        }
    }
    Ok(Some(v))
}

/// Slash command typed on the physical console, without the leading `/`.
pub fn console_command(ib: &Inbound) -> Option<&str> {
    if !local_channel(&ib.channel) {
        return None;
    }
    ib.text.trim().strip_prefix('/')
}

/// How one generation by the brain ended.
enum Step {
    Done,
    /// the reply needs another try, and why
    Again(String),
    /// the console stopped it before the brain said anything
    Unheard,
}

/// How `fall_back` ended.
enum Fall {
    /// a brain answers: run the turn again
    Answers,
    /// none does
    NoBrain,
    /// stopped for the console (`Repl::cut_waiting`); models.json is as it was
    Cut,
}

/// Function names close to a mistyped `name`: those that contain it, else those that share
/// the most of its words (model_set → system_model_use).
fn near_names<'a>(name: &str, all: &[&'a str]) -> Vec<&'a str> {
    let hit: Vec<&str> = all.iter().copied().filter(|n| n.contains(name)).take(12).collect();
    if !hit.is_empty() {
        return hit;
    }
    let words: Vec<&str> = name.split('_').filter(|w| !w.is_empty()).collect();
    let score = |n: &str| n.split('_').filter(|w| words.contains(w)).count();
    let best = all.iter().map(|n| score(n)).max().unwrap_or(0);
    if best == 0 {
        return vec![];
    }
    let mut v: Vec<&str> = all.iter().copied().filter(|n| score(n) == best).collect();
    // the same beginning (the same MCP) first
    let start = |n: &str| n.chars().zip(name.chars()).take_while(|(a, b)| a == b).count();
    v.sort_by_key(|n| std::cmp::Reverse(start(n)));
    v.truncate(12);
    v
}

/// Who the work of a turn is for (see Repl::turn_for).
#[derive(Clone, Debug)]
pub enum TurnFor {
    /// a person wrote: their open messages in that chat
    Chat { identity: String, channel: String },
    /// a job's result came in: the messages that job worked for
    Msgs(Vec<crate::jobs::ForMsg>),
}

/// Remove the agent's `for_ids` argument from a call's arguments (also inside a wrapped
/// `arguments` object); returns it.
fn take_for_ids(args: &mut Value) -> Option<Value> {
    let obj = args.as_object_mut()?;
    let top = obj.remove("for_ids");
    let inner = obj
        .get_mut("arguments")
        .and_then(|a| a.as_object_mut())
        .and_then(|a| a.remove("for_ids"));
    top.or(inner)
}

/// "m12 (Anna on telegram:-100), m15 (Ben on telegram:-100)"
fn for_label(msgs: &[crate::jobs::ForMsg]) -> String {
    msgs.iter()
        .map(|m| format!("{} ({} on {})", m.id, m.identity, m.channel))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The open messages a call works for: its for_ids (resolved on the turn's chat first),
/// else the turn's (the last writer's open messages, or the finished job's). An explicit
/// empty list is bia's own work.
fn resolve_for(
    open: &crate::unanswered::Set,
    turn: Option<&TurnFor>,
    arg: Option<&Value>,
) -> Vec<crate::jobs::ForMsg> {
    let to_msg = |e: crate::unanswered::Entry| crate::jobs::ForMsg {
        id: e.id,
        channel: e.channel,
        identity: e.identity,
    };
    let still_open = |m: &crate::jobs::ForMsg| {
        open.find(&m.id, &m.channel)
            .is_some_and(|e| e.channel == m.channel)
    };
    let prefer = match turn {
        Some(TurnFor::Chat { channel, .. }) => channel.clone(),
        Some(TurnFor::Msgs(m)) => m.first().map(|m| m.channel.clone()).unwrap_or_default(),
        None => String::new(),
    };
    if let Some(v) = arg {
        let ids: Vec<String> = match v {
            Value::Array(a) => a
                .iter()
                .filter_map(|x| {
                    x.as_str()
                        .map(String::from)
                        .or_else(|| x.as_u64().map(|n| n.to_string()))
                })
                .collect(),
            Value::String(s) => s.split([',', ' ']).map(String::from).collect(),
            Value::Number(n) => vec![n.to_string()],
            _ => vec![],
        };
        let mut out: Vec<crate::jobs::ForMsg> = vec![];
        for id in ids.iter().map(|i| i.trim()).filter(|i| !i.is_empty()) {
            if let Some(e) = open.find(id, &prefer) {
                let m = to_msg(e);
                if !out.contains(&m) {
                    out.push(m);
                }
            }
        }
        return out;
    }
    match turn {
        Some(TurnFor::Chat { identity, channel }) => open
            .open_of(identity, channel)
            .into_iter()
            .map(to_msg)
            .collect(),
        Some(TurnFor::Msgs(m)) => m.iter().filter(|m| still_open(m)).cloned().collect(),
        None => vec![],
    }
}

/// The line added to a job result: who it works for and, per chat whose status is due
/// (the same schedule as the unanswered reminders, so several results ask once), the status
/// to send before the next step. Never while bia speaks into that call.
fn for_note(open: &mut crate::unanswered::Set, msgs: Vec<crate::jobs::ForMsg>, now: u64) -> String {
    let msgs: Vec<crate::jobs::ForMsg> = msgs
        .into_iter()
        .filter(|m| {
            open.find(&m.id, &m.channel)
                .is_some_and(|e| e.channel == m.channel)
        })
        .collect();
    if msgs.is_empty() {
        return String::new();
    }
    let mut chans: Vec<String> = vec![];
    for m in &msgs {
        if !chans.contains(&m.channel) {
            chans.push(m.channel.clone());
        }
    }
    let mut late: Vec<String> = vec![];
    let mut busy: Vec<String> = vec![];
    // their rules want no statuses
    let mut quiet: Vec<String> = vec![];
    // speech and the console cannot be edited
    let mut editable = false;
    for ch in chans {
        let silent = msgs
            .iter()
            .filter(|m| m.channel == ch)
            .filter_map(|m| open.find(&m.id, &m.channel))
            .all(|e| open.wants_silence(&e));
        if open.is_speaking(&ch, now) {
            busy.push(ch);
        } else if silent {
            quiet.push(ch);
        } else if let Some(waited) = open.claim_status(&ch, now) {
            let call = open.in_call(&ch);
            editable |= !call && ch != "console";
            late.push(format!(
                "{ch} has heard nothing for {waited}s{}",
                if call { " (in a voice call)" } else { "" }
            ));
        }
    }
    let mut note = format!("\n[for {}]", for_label(&msgs));
    if !late.is_empty() {
        note.push_str(&format!(
            " {}: before the next step, say a short status there (or the answer, with answered=[…], if this finishes it).{}",
            late.join("; "),
            if editable {
                " If you already sent a status for this task, update it with edit=<its id> instead of sending another."
            } else {
                ""
            }
        ));
    }
    if !quiet.is_empty() {
        note.push_str(&format!(
            " No statuses on {} (their rules): send only the result.",
            quiet.join(", ")
        ));
    }
    if !busy.is_empty() {
        note.push_str(&format!(
            " You are still speaking into the call on {}: wait for [you finished speaking] before you say more there.",
            busy.join(", ")
        ));
    }
    note
}

/// The room a call needs in the context: a quarter of it, at least 8k tokens.
fn call_reserve(budget: usize) -> usize {
    (budget / 4).max(8_192).min(budget)
}

/// What bia said into a call has played, was cut, or could not be made.
fn speech_done(text: &str) -> bool {
    let t = text.trim_start();
    [
        "[you finished speaking]",
        "[voice cancelled]",
        "[voice failed",
        "[interrupted",
    ]
    .iter()
    .any(|p| t.starts_with(p))
}

/// A voice call on the envelope's chat started (true) or ended (false).
fn call_state(text: &str) -> Option<bool> {
    let t = text.trim_start();
    if t.starts_with("[call ready]") || t.starts_with("[call started]") {
        Some(true)
    } else if [
        "[call ended]",
        "[call rejected]",
        "[call declined]",
        "[missed call]",
    ]
    .iter()
    .any(|p| t.starts_with(p))
    {
        Some(false)
    } else {
        None
    }
}

/// A human message that the model must eventually close with answered=[ids].
/// The physical console is not tracked: the person there watches the model work.
fn needs_answer(ib: &Inbound) -> bool {
    if ib.identity == ID_SYSTEM
        || ib.channel == CH_CONSOLE
        || ib.channel.starts_with(crate::jobs::PREFIX)
        || ib.channel == crate::tools::CH_SCHEDULE
        || console_command(ib).is_some()
    {
        return false;
    }
    let t = ib.text.trim_start();
    // call state events ([call ready], [call ended], …); [incoming call] still needs a response
    let call_event = ["[call ", "[voice "].iter().any(|p| t.starts_with(p));
    !t.is_empty()
        && !t.starts_with("[reaction]")
        && !t.starts_with("[deleted]")
        && !t.starts_with("[live location ended]")
        && !call_event
}

/// What an MCP tells the agent program itself: group members, and frames of other bias.
fn internal(ib: &Inbound) -> bool {
    ib.identity == ID_SYSTEM
        && (ib.channel == crate::authority::CH_PEER_DATA
            || (ib.channel == crate::groups::CH_MEMBERS && ib.text.starts_with('{')))
}

/// `false` stops generation. A slash command is queued and stops. Other input is queued and the model continues. A blank Enter stops when `stop_on_blank` is set.
fn keep_generating(
    con: &Console,
    queued: &std::cell::RefCell<Vec<Inbound>>,
    stop_on_blank: bool,
) -> bool {
    match con.try_read_inbound() {
        None => true,
        Some(ib) if local_channel(&ib.channel) && ib.text.trim().is_empty() => {
            !stop_on_blank
        }
        Some(ib) if console_command(&ib).is_some() => {
            con.write(&con.c(GRAY, &format!("\n  (stopping for {})\n", ib.text.trim())));
            queued.borrow_mut().push(ib);
            false
        }
        // for the program, not for the model: stash_busy takes it in
        Some(ib) if internal(&ib) => {
            queued.borrow_mut().push(ib);
            true
        }
        Some(ib) => {
            con.write(&con.c(
                GRAY,
                &format!(
                    "\n  (queued: {}@{} {})\n",
                    ib.identity,
                    ib.channel,
                    ib.text.trim()
                ),
            ));
            queued.borrow_mut().push(ib);
            true
        }
    }
}

pub struct Repl {
    pub con: Arc<Console>,
    pub llm: Option<Llm>,
    pub local_spec: Option<LocalSpec>,
    pub tools: Tools,
    pub format: ToolFormat,
    pub system: String,
    /// The system prompt without its first line (who this bia is, crate::me), so self_set
    /// can put a new one in front.
    pub system_base: String,
    /// The last person who wrote is root (identity root or a contact with root trust): only
    /// then may self_set rename this bia.
    pub asker_root: bool,
    /// The last message was a system notice (boot, update): self_set may then fill a name or
    /// gender that is still empty (the update to 2.1.0 has bias save the ones they use).
    pub asker_system: bool,
    pub history: Vec<Msg>,
    pub max_tool_rounds: usize,
    /// messages from people so far: a new one gives the turn a fresh round budget
    pub human_seq: u64,
    pub session_log: Option<PathBuf>,
    pub state_path: PathBuf,
    /// messages that arrived while the model was busy
    pub pending: Vec<Inbound>,
    /// job results that arrived during a reply; delivered into the same turn
    pub job_ready: Vec<Inbound>,
    /// calls the last reply wrote as text: its passphrase as the next reply runs them (textcalls.rs)
    pub text_calls: Option<crate::textcalls::Waiting>,
    /// history ids of messages delivered since the model's last step: a reflection never
    /// takes them (the model would reflect on what it never answered)
    pub unworked: std::collections::HashSet<String>,
    /// model steps since the last reflection
    pub steps_since_reflect: u32,
    /// reflections in a row with at most one model step between them while messages waited
    pub tight_reflects: u32,
    /// the loop guard is on: queue::LOOP_RESERVE_PCT of the context stays free while messages wait
    pub queue_reserve: bool,
    /// chats the model was already told are waiting (this busy spell), and when it was last told
    pub queue_told: std::collections::HashSet<String>,
    pub queue_noticed_at: u64,
    /// messages queue_take took: they follow the round's tool results
    pub taken: Vec<Inbound>,
    /// what other bias still wrote on a closed decision: read with the next turn, wakes nobody
    pub late: Vec<Inbound>,
    /// chat messages handed to the model since the last read receipts: (channel, id, sender)
    pub to_read: Vec<(String, String, String)>,
    pub show_thinking: bool,
    /// The brain: the first entry of models.json that loaded (bia's own local model too)
    pub remote: Option<Remote>,
    pub models_path: PathBuf,
    pub memory: crate::memory::Store,
    /// last known prompt+completion tokens (header ctx meter; 0 until the first remote reply)
    pub api_ctx_used: usize,
    /// history messages `api_ctx_used` covers (what came after is estimated on top)
    pub api_ctx_len: usize,
    /// the brain's tokens per char/4 estimate of the history, learned from how its count grew
    /// between two requests (logs and code run near 1.3: counting 4 characters a token, a
    /// context the server saw full looked 15% free, 2026-12-20)
    pub tok_ratio: f64,
    /// what the brain counts beyond the history (system prompt, tool list, its template), and
    /// its last prompt count with the history's char/4 then (0: none since a reset)
    pub tok_fixed: Option<usize>,
    pub tok_last: (u64, usize),
    pub models_backups: std::collections::HashMap<String, Vec<u8>>,
    /// Who the work of this turn is for, when a call leaves out for_ids: the person who
    /// wrote last, or the messages of the job whose result came in.
    pub turn_for: Option<TurnFor>,
    /// The last people's messages delivered: who wrote each, for the profile entries made
    /// from them (a group's envelope does not carry the sender's id).
    pub said: std::collections::VecDeque<Said>,
    /// subject → how many steps tried to write to them without a profile, and the last one
    pub unmet: std::cell::RefCell<std::collections::HashMap<String, (u32, usize)>>,
    /// models.json from before the last switch, kept until the new brain's first real
    /// reply succeeds; if that reply fails they are restored and the turn runs again.
    pub probation: Option<Vec<u8>>,
    /// Root was told that no brain answers (once per outage; cleared when one answers).
    pub told_root_no_brain: bool,
    /// Why the last load check of the cloud brain failed (cleared when one loads).
    pub load_error: Option<String>,
    /// Jobs root started with /call: their results end a wait for the brain, like a command.
    pub console_jobs: std::collections::HashSet<String>,
    /// A command ended the turn before any brain answered it: it runs again after the command.
    pub resume: bool,
    /// A command may stop the local model while it loads (boot and fallback, not a switch
    /// root asked for).
    pub yielding: bool,
}

/// The words of a say.
fn g_text(args: &Value) -> &str {
    args.get("message").and_then(|v| v.as_str()).unwrap_or("")
}

/// Who wrote a delivered message.
#[derive(Clone, Debug)]
pub struct Said {
    pub id: String,
    pub channel: String,
    pub identity: String,
    pub sender: String,
    pub group: bool,
    pub at: u64,
}
const SAID_KEEP: usize = 2000;

/// How often an idle bia looks for MCPs that died.
const MCP_CHECK: std::time::Duration = std::time::Duration::from_secs(3);

/// The colleagues an entry is shared with, by CA key (empty: all of them).
fn only_for(p: &crate::profiles::Profiles, share: &[String], peers: &Peers) -> anyhow::Result<Vec<String>> {
    let all = p.authority.colleague_names();
    if all.is_empty() {
        anyhow::bail!("nothing saved yet: there is nobody to share with, no colleagues are named (colleagues_set, when root says who). Without share it is saved for you alone");
    }
    if share.iter().any(|s| s == crate::decisions::ANYONE) {
        return Ok(vec![]);
    }
    share
        .iter()
        .map(|s| {
            all.iter()
                .find(|n| n.eq_ignore_ascii_case(s))
                .and_then(|n| peers.of.get(n).cloned())
                .ok_or_else(|| anyhow::anyhow!("nothing saved yet: {s} is no colleague. They are: {}", all.join(", ")))
        })
        .collect()
}

/// Bias trusted both ways: name → the fingerprint of their CA; and this one's own.
#[derive(Default)]
struct Peers {
    me: String,
    of: std::collections::BTreeMap<String, String>,
}

pub enum Exit {
    Reboot,
    Poweroff,
    Quit,
}

fn or_dash(s: &str) -> &str {
    if s.is_empty() {
        "-"
    } else {
        s
    }
}

impl Repl {
    pub fn run(&mut self) -> Exit {
        self.con.writeln("");
        self.con.writeln(&self.con.c(GRAY, "Type a message. Commands: /help /tools /status /forget /reboot /poweroff. Press Enter while the agent is writing to interrupt it. A /command stops the model and runs immediately."));
        self.set_state("idle");
        loop {
            self.tools.reap_dead_mcps();
            if !self.job_ready.is_empty() {
                let jobs = std::mem::take(&mut self.job_ready);
                self.pending.splice(0..0, jobs);
            }
            // green prompt; the kernel echoes the typed line in the same color
            // deliver messages that arrived while we were busy
            if !self.pending.is_empty() || self.resume_due() {
                let batch = std::mem::take(&mut self.pending);
                let (cmds, batch): (Vec<_>, Vec<_>) = batch
                    .into_iter()
                    .partition(|ib| console_command(ib).is_some());
                self.pending = batch;
                for ib in cmds {
                    let cmd = console_command(&ib).unwrap_or("");
                    self.con
                        .writeln(&self.con.c(GRAY, &format!("  running /{cmd}")));
                    if let Some(e) = self.command(cmd) {
                        return e;
                    }
                }
                let batch = std::mem::take(&mut self.pending);
                if batch.is_empty() {
                    if !self.resume_due() {
                        continue;
                    }
                } else {
                    self.con.writeln(&self.con.c(
                        GRAY,
                        &format!("  delivering {} queued message(s)", batch.len()),
                    ));
                }
                self.turn(batch);
                if let Some(e) = self.run_pending_commands() {
                    return e;
                }
                self.after_turn();
                if let Some(p) = self.tools.pending_exit.take() {
                    self.save_state(true);
                    return if p.poweroff {
                        Exit::Poweroff
                    } else {
                        Exit::Reboot
                    };
                }
                continue;
            }
            self.after_dream_calls();
            self.dream_spine();
            self.con.write(&format!(
                "\n{}{} ",
                self.con.c(BGREEN, "->"),
                if self.con.color { GREEN } else { "" }
            ));
            let ib = loop {
                let now = crate::clock::unix(crate::clock::now());
                // a nudge already due goes first: inbound that never makes a turn (member
                // events, empty lines) must not keep the timeout below from ever firing
                if self.secs_until_due(now) == Some(0) {
                    if let Some(n) = self.reminder_due() {
                        break Some(n);
                    }
                }
                // wake now and then also for the night's work: a task closed or the calendar
                // spine waiting since the scheduler ended the night while bia sat idle
                let wait = self
                    .secs_until_due(now)
                    .map_or(DREAM_IDLE_SECS, |s| {
                        s.clamp(1, crate::unanswered::TICK_SECS)
                            .min(DREAM_IDLE_SECS)
                    });
                // meanwhile an MCP that died comes back: with the web server down nobody could
                // write to bia to wake it
                let until = std::time::Instant::now() + std::time::Duration::from_secs(wait);
                let got = loop {
                    let left = until.saturating_duration_since(std::time::Instant::now());
                    match self.con.read_inbound_timeout(left.min(MCP_CHECK)) {
                        Err(()) if std::time::Instant::now() < until => {
                            self.tools.reap_dead_mcps()
                        }
                        r => break r,
                    }
                };
                match got {
                    // no new prompt for what never becomes a message
                    Ok(Some(ib)) if internal(&ib) => match self.intake(ib) {
                        Some(ib) => break Some(ib),
                        None => continue,
                    },
                    Ok(ib) => break ib,
                    Err(()) => {
                        if let Some(n) = self.reminder_due() {
                            break Some(n);
                        }
                        self.after_dream_calls();
                        self.dream_spine();
                        self.authority_tick();
                    }
                }
            };
            self.con.write(RESET);
            let Some(ib) = ib else { return Exit::Quit };
            let Some(ib) = self.intake(ib) else { continue };
            if local_channel(&ib.channel) {
                let line = ib.text.trim().to_string();
                if line.is_empty() {
                    continue;
                }
                if let Some(cmd) = console_command(&ib) {
                    match self.command(cmd) {
                        Some(e) => return e,
                        None => continue,
                    }
                }
                self.turn(vec![Inbound { text: line, ..ib }]);
            } else {
                if ib.text.trim().is_empty() {
                    continue;
                }
                self.turn(vec![ib]);
            }
            if let Some(e) = self.run_pending_commands() {
                return e;
            }
            self.after_turn();
            if let Some(p) = self.tools.pending_exit.take() {
                self.save_state(true);
                return if p.poweroff {
                    Exit::Poweroff
                } else {
                    Exit::Reboot
                };
            }
        }
    }

    /// The turn a command cut short runs again, unless a model change is on its way (its
    /// result opens the turn).
    fn resume_due(&self) -> bool {
        self.resume && self.models_backups.is_empty() && !self.history.is_empty()
    }

    /// Is `ib` the result of a job that changes the brain, or that root started with /call?
    fn awaited_job(&self, ib: &Inbound) -> bool {
        ib.channel.strip_prefix(crate::jobs::PREFIX).is_some_and(|id| {
            !ib.text.starts_with("stale?")
                && (self.models_backups.contains_key(id) || self.console_jobs.contains(id))
        })
    }

    /// Something that goes before waiting for a brain: a command typed on the console, or
    /// the result of a job it started.
    fn cut_waiting(&self) -> bool {
        let f = |ib: &Inbound| console_command(ib).is_some() || self.awaited_job(ib);
        self.pending.iter().any(f) || self.job_ready.iter().any(f) || self.con.any_waiting(f)
    }

    /// Run `f` on its own thread and wait for it; `None` as soon as `cut_waiting` (`f` is
    /// left to end by itself).
    pub fn unless_cut<T: Send + 'static>(
        &self,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        loop {
            match rx.recv_timeout(crate::remote::POLL) {
                Ok(v) => return Some(v),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return None,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if self.cut_waiting() {
                        return None;
                    }
                }
            }
        }
    }

    /// Sleep `secs`; false when `cut_waiting` ended it.
    pub fn pause(&self, secs: u64) -> bool {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
        while std::time::Instant::now() < end {
            if self.cut_waiting() {
                return false;
            }
            std::thread::sleep(crate::remote::POLL);
        }
        !self.cut_waiting()
    }

    fn set_state(&self, st: &str) {
        let msgs = self.history.len();
        let total = self.ctx_budget();
        let used = if self.remote.is_some() {
            self.live_tokens().min(total)
        } else {
            0
        };
        self.con.update_status(|s| {
            s.state = st.to_string();
            s.ctx_used = used;
            s.ctx_total = total;
            s.messages = msgs;
        });
    }

    fn history_token_estimate(&self) -> usize {
        est_tokens(&self.history)
    }

    /// models.json as it is now (empty when missing or unreadable).
    fn models(&self) -> Models {
        Models::load(&self.models_path).unwrap_or_default()
    }

    fn save_models(&self, m: &Models) {
        if m.save(&self.models_path).is_ok() {
            if let Some(files) = self.models_path.parent().and_then(std::path::Path::parent) {
                own_like_files(&self.models_path, files);
            }
        }
        unsafe { libc::sync() };
    }

    /// Put models.json back as it was before a switch (whole-file bytes) and reload it,
    /// tested. A ChatGPT sign-in renewed since is kept (see `Models::save`).
    fn restore_models(&mut self, backup: &[u8]) -> String {
        match Models::parse(backup) {
            Ok(p) => self.save_models(&p.models),
            Err(_) => {
                let _ = std::fs::write(&self.models_path, backup);
                unsafe { libc::sync() };
            }
        }
        self.reload_models(true)
    }

    /// The brain answered this step: its entry counts no failures and when it last worked
    /// (written at most hourly while all is well).
    fn note_working_brain(&self) {
        let Some(r) = &self.remote else {
            return;
        };
        let mut m = self.models();
        let Some(e) = m.first() else {
            return;
        };
        let now = crate::clock::unix(crate::clock::now());
        if e.label() == r.label() && (e.fails > 0 || now.saturating_sub(e.worked_at) > 3600) {
            m.note_worked(0, now);
            self.save_models(&m);
        }
    }

    /// One more failure in a row for each brain in `failed` (settings, error) still listed.
    fn note_brains_failed(&self, failed: &[(Entry, String)]) {
        if failed.is_empty() {
            return;
        }
        let mut m = self.models();
        let now = crate::clock::unix(crate::clock::now());
        for (e, err) in failed {
            if let Some(i) = m.find(e) {
                m.note_failed(i, err, now);
            }
        }
        self.save_models(&m);
    }

    /// files/state/root_chat.json: the direct chat root last wrote from, where the agent's own
    /// messages to root go when no brain can (kept across restarts).
    fn root_chat_path(&self) -> PathBuf {
        self.models_path.with_file_name("root_chat.json")
    }

    fn note_root_chat(&self, identity: &str, channel: &str) {
        if channel.starts_with(crate::jobs::PREFIX) || channel == "console" {
            return;
        }
        let p = self.root_chat_path();
        let v = serde_json::json!({"identity": identity, "channel": channel});
        if std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) == Some(v.clone()) {
            return;
        }
        if std::fs::write(&p, v.to_string()).is_ok() {
            if let Some(files) = p.parent().and_then(std::path::Path::parent) {
                own_like_files(&p, files);
            }
        }
    }

    /// No brain answered in any round: the agent itself tells root (on the console and in the
    /// chat root last wrote from), once per outage, as no model can.
    fn tell_root_no_brain(&mut self, main: &str, err: &str, tried: &[String]) {
        if self.told_root_no_brain {
            return;
        }
        let text = no_brain_message(main, err, tried);
        self.con.writeln(&self.con.c(RED, &format!("  [{text}]")));
        self.log("system", &text);
        // root counts as told once it reached root's chat (not yet known: the next try sends)
        let Some((identity, channel)) = std::fs::read(self.root_chat_path())
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| Some((v["identity"].as_str()?.to_string(), v["channel"].as_str()?.to_string())))
        else {
            return;
        };
        let line = match self.tools.send_plain(&identity, &channel, &text) {
            Ok(r) => {
                self.told_root_no_brain = true;
                format!("no-brain notice sent to root at {channel} ({r})")
            }
            Err(e) => format!("no-brain notice to root at {channel} failed: {e:#}"),
        };
        self.con.writeln(&self.con.c(GRAY, &format!("  {line}")));
        self.log("system", &line);
    }

    /// The brain failed a reply, or none is loaded at all (`err`). In rounds of
    /// [`FALLBACK_ROUNDS`]: the brain gets one more try after a pause (a dropped connection,
    /// a busy server), then each other entry of models.json in order is moved to the top,
    /// loaded and must answer with this conversation. The first that does stays first (the
    /// failed one is now second, so model_back returns to it); the model gets a system notice
    /// naming the error and is told to tell root, and the caller runs the turn again. When no
    /// round finds a brain, models.json stays as it was. A command on the console ends it at
    /// any point (`Fall::Cut`).
    fn fall_back(&mut self, err: &str) -> Fall {
        // a job is changing models.json right now (/call system_model_use): let it finish,
        // the rounds below would write the old list over its result
        let t0 = std::time::Instant::now();
        while !self.models_backups.is_empty() && t0.elapsed().as_secs() < MODEL_JOB_WAIT_SECS {
            if !self.pause(1) {
                return Fall::Cut;
            }
        }
        let cur = std::fs::read(&self.models_path).ok();
        self.yielding = true;
        let r = self.fall_back_rounds(err, &cur);
        self.yielding = false;
        if matches!(r, Fall::Cut) {
            self.con
                .writeln(&self.con.c(GRAY, "  brain: the search waits for the console"));
            if let Some(b) = &cur {
                let _ = std::fs::write(&self.models_path, b);
                unsafe { libc::sync() };
            }
            if self.models().first().is_some_and(|e| !e.gguf.is_empty()) {
                // loading the local model again takes long: the next turn does it
                self.remote = None;
                self.load_error = Some(err.to_string());
            } else {
                self.reload_models(false);
            }
        }
        r
    }

    fn fall_back_rounds(&mut self, err: &str, cur: &Option<Vec<u8>>) -> Fall {
        let models = self.models();
        let Some(main_entry) = models.first().cloned() else {
            return Fall::NoBrain;
        };
        let main = self
            .remote
            .as_ref()
            .map(|r| r.label())
            .unwrap_or_else(|| main_entry.label());
        let mut tried = vec![];
        // every brain that failed in this fallback, once: (settings, last error)
        let mut failed: Vec<(Entry, String)> = vec![];
        fn fail(failed: &mut Vec<(Entry, String)>, e: &Entry, err: String) {
            match failed.iter_mut().find(|(x, _)| x.same(e)) {
                Some(f) => f.1 = err,
                None => failed.push((e.settings(), err)),
            }
        }
        fail(&mut failed, &main_entry, err.to_string());
        for round in 1..=FALLBACK_ROUNDS {
            let pause = if round == 1 {
                self.con.writeln(&self.con.c(GRAY, &format!("  brain: {main} failed; one more try in {FALLBACK_PAUSE_SECS}s before switching brains")));
                FALLBACK_PAUSE_SECS
            } else {
                self.con.writeln(&self.con.c(GRAY, &format!("  brain: none answered; round {round}/{FALLBACK_ROUNDS} in {FALLBACK_ROUND_PAUSE_SECS}s")));
                FALLBACK_ROUND_PAUSE_SECS
            };
            if !self.pause(pause) {
                return Fall::Cut;
            }
            // the brain first, loaded as it is (a failed load test is tried again)
            if round > 1 || self.remote.is_none() {
                if let Some(b) = cur {
                    let _ = std::fs::write(&self.models_path, b);
                    unsafe { libc::sync() };
                }
                self.reload_models(false);
            }
            let answers = self.remote.is_some() && self.probe_remote().is_ok();
            if self.cut_waiting() {
                return Fall::Cut;
            }
            if answers {
                self.con
                    .writeln(&self.con.c(GRAY, &format!("  brain: {main} answers again")));
                failed.retain(|(e, _)| !e.same(&main_entry));
                self.note_brains_failed(&failed);
                return Fall::Answers;
            }
            tried.clear();
            for i in 1..models.models.len() {
                let cand = models.models[i].clone();
                let kind = format!("#{} {}", i + 1, cand.label());
                let mut m = models.clone();
                m.promote(i);
                self.save_models(&m);
                let loaded = self.reload_models(true);
                let works = match &self.remote {
                    Some(_) => match self.probe_remote() {
                        Ok(()) => true,
                        Err(e) => {
                            tried.push(format!("{kind}: fails with this conversation ({e:#})"));
                            false
                        }
                    },
                    None => {
                        tried.push(format!("{kind}: {loaded}"));
                        false
                    }
                };
                if self.cut_waiting() {
                    return Fall::Cut;
                }
                if !works {
                    self.con.writeln(&self.con.c(
                        GRAY,
                        &format!("  brain: {}", tried.last().map(String::as_str).unwrap_or(&kind)),
                    ));
                    fail(&mut failed, &cand, tried.last().cloned().unwrap_or_default());
                    continue;
                }
                self.note_brains_failed(&failed);
                let stale = crate::remote::failing_brains(&self.models(), crate::remote::FAILS_TO_OFFER);
                self.probation = None;
                let now = self.remote.as_ref().map(|r| r.label()).unwrap_or_default();
                self.con.writeln(&self.con.c(
                    GRAY,
                    &format!("  brain: {main} failed ({err}); switched to {kind}"),
                ));
                self.system_message(&fallback_notice(&kind, &main, err, &tried, &now, &stale));
                return Fall::Answers;
            }
        }
        match cur {
            Some(b) => {
                let _ = std::fs::write(&self.models_path, b);
            }
            None => {
                let _ = std::fs::remove_file(&self.models_path);
            }
        }
        unsafe { libc::sync() };
        let back = self.reload_models(false);
        self.con.writeln(&self.con.c(
            GRAY,
            &format!("  brain: none answered in {FALLBACK_ROUNDS} rounds; kept {main} ({back})"),
        ));
        self.note_brains_failed(&failed);
        self.tell_root_no_brain(&main, err, &tried);
        Fall::NoBrain
    }

    /// Send the new remote what the next turn would send (the conversation's tail that fits
    /// half its window, from a user message on) plus a check message. A command on the
    /// console ends the check unfinished: Ok, and `cut_waiting` says so.
    fn probe_remote(&self) -> anyhow::Result<()> {
        let Some(r) = &self.remote else {
            return Ok(());
        };
        let history = self
            .tools
            .fold_invoke_for_remote(normalize_history(self.format, &self.history));
        let budget = (r.ctx as usize / 2).max(1);
        let mut used = 0;
        let mut start = history.len();
        while start > 0 {
            let n = history[start - 1].content.chars().count().div_ceil(4);
            if used + n > budget {
                break;
            }
            used += n;
            start -= 1;
        }
        while start < history.len() && history[start].role != Role::User {
            start += 1;
        }
        let (r, system, specs) = (r.clone(), self.system.clone(), self.tools.prompt_specs());
        let tail = history[start..].to_vec();
        self.unless_cut(move || r.probe(&system, &specs, &tail))
            .unwrap_or(Ok(()))
    }

    /// Start bia's own llama-server for the GGUF of entry `e` (or keep the one running for
    /// it). Returns its address and context window.
    fn ensure_engine(&mut self, e: &Entry) -> Result<(String, u32), String> {
        let path = PathBuf::from(&e.gguf);
        if let Some(l) = &self.llm {
            if l.path == path {
                return Ok((l.url(), l.n_ctx as u32));
            }
        }
        // one local model at a time: its RAM goes first
        self.llm = None;
        if !path.is_file() {
            return Err(format!("{} is missing", path.display()));
        }
        let mut spec = match self.local_spec.clone() {
            Some(s) if s.path == path => s,
            Some(s) => {
                let plan = crate::tune::plan(&s.cfg, &path);
                crate::llm::LocalSpec { path: path.clone(), plan, ..s }
            }
            None => return Err("no local model settings".into()),
        };
        if e.ctx > 0 {
            spec.cfg.ctx = e.ctx;
        }
        self.con.writeln(&self.con.c(
            GRAY,
            &format!("  starting local model {}…", path.file_name().unwrap_or_default().to_string_lossy()),
        ));
        let (con, yielding) = (self.con.clone(), self.yielding);
        let go_on =
            move |_| !(yielding && con.any_waiting(|ib| console_command(ib).is_some()));
        let llm = Llm::load(&spec.path, &spec.cfg, &spec.sampling, &spec.plan, go_on)
            .map_err(|e| format!("{e:#}"))?;
        for n in &llm.notes {
            self.con.writeln(&self.con.c(GRAY, &format!("  {n}")));
        }
        self.con.writeln(&self.con.c(
            GRAY,
            &format!(
                "  local model {} on {} ({} gen / {} prefill threads{}), context {}, at {}",
                llm.info.name,
                llm.device,
                llm.threads,
                llm.threads_batch,
                if llm.mlock { ", weights locked in RAM" } else { "" },
                llm.n_ctx,
                llm.url()
            ),
        ));
        let out = (llm.url(), llm.n_ctx as u32);
        self.llm = Some(llm);
        Ok(out)
    }

    /// Read files/state/models.json and think with its first entry. Returns a status line.
    /// A command on the console ends the `test` unfinished; the brain is then loaded unchecked
    /// (its first reply tells).
    pub fn reload_models(&mut self, test: bool) -> String {
        let m = self.models();
        let Some(e) = m.first().cloned() else {
            self.remote = None;
            self.llm = None;
            self.con.update_status(|st| {
                st.model = "none".into();
                st.model_detail = String::new();
                st.ctx_total = 0;
            });
            return "brain: none (models.json lists no model). Give bia an API key, or set one with /call system_model_use".into();
        };
        let mut live = e.clone();
        if e.gguf.is_empty() {
            self.llm = None;
        } else {
            match self.ensure_engine(&e) {
                Ok((url, n_ctx)) => {
                    live.base_url = url;
                    live.ctx = n_ctx;
                }
                Err(err) => {
                    self.remote = None;
                    self.load_error = Some(err.clone());
                    return format!("brain: {} did not start ({err})", e.label());
                }
            }
        }
        let line = match Remote::from_entry(&live, &m).map(|r| r.with_store(&self.models_path)) {
            Err(err) => {
                self.remote = None;
                self.load_error = Some(format!("{err:#}"));
                format!("brain: {} is invalid ({err:#})", e.label())
            }
            Ok(mut r) => {
                if !e.gguf.is_empty() {
                    r.extra = self.local_spec.as_ref().map(|s| sampling_json(&s.sampling));
                }
                if test {
                    let t = r.clone();
                    match self.unless_cut(move || t.test()) {
                        None => {
                            let l = format!("brain: {} ctx {} (check stopped for the console)", r.label(), r.ctx);
                            self.load_error = None;
                            self.remote = Some(r);
                            l
                        }
                        Some(Ok(msg)) => {
                            let l = format!("brain: {} ctx {} ({msg})", r.label(), r.ctx);
                            self.load_error = None;
                            let mut m = m.clone();
                            m.note_worked(0, crate::clock::unix(crate::clock::now()));
                            self.save_models(&m);
                            self.remote = Some(r);
                            l
                        }
                        Some(Err(err)) => {
                            self.remote = None;
                            self.load_error = Some(format!("{err:#}"));
                            format!("brain: {} unreachable ({err:#})", r.label())
                        }
                    }
                } else {
                    let l = format!("brain: {} ctx {}", r.label(), r.ctx);
                    self.remote = Some(r);
                    l
                }
            }
        };
        let model = self.remote.as_ref().map(|r| r.label()).unwrap_or_else(|| "none".into());
        let detail = match &self.llm {
            Some(l) if self.remote.is_some() => format!("{} {}", human_count(l.info.n_params), l.info.arch),
            _ => String::new(),
        };
        let ctx_total = self.ctx_budget();
        self.con.update_status(|st| {
            st.model = model;
            st.model_detail = detail;
            st.ctx_total = ctx_total;
        });
        line
    }

    fn ctx_budget(&self) -> usize {
        self.remote.as_ref().map(|r| r.ctx as usize).unwrap_or(0)
    }

    fn push_history(&mut self, mut m: crate::tools::Msg) {
        if m.id.is_empty() {
            m.id = self.memory.next_msg_id();
        }
        let role = match m.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        };
        let _ = self
            .memory
            .journal(&m.id, role, &m.name, &m.content, &m.call_id);
        self.history.push(m);
    }

    /// Tokens the next request holds, the system prompt and tool list included: the brain's
    /// last count plus what came since, else the whole estimate, scaled to the brain's counting.
    fn live_tokens(&self) -> usize {
        let est = self.scaled(self.history_token_estimate())
            + self.tok_fixed.unwrap_or_else(|| self.scaled(self.overhead_estimate()));
        let measured = if self.api_ctx_used > 0 && self.history.len() >= self.api_ctx_len {
            self.api_ctx_used + self.scaled(est_tokens(&self.history[self.api_ctx_len..]))
        } else {
            0
        };
        est.max(measured)
    }

    /// char/4 of the system prompt and the tool list.
    fn overhead_estimate(&self) -> usize {
        (self.system.chars().count()
            + self
                .tools
                .prompt_specs()
                .iter()
                .map(|t| t.name.len() + t.description.len() + t.parameters.to_string().len())
                .sum::<usize>())
        .div_ceil(4)
    }

    /// A char/4 estimate in the brain's tokens.
    fn scaled(&self, est: usize) -> usize {
        (est as f64 * self.tok_ratio).ceil() as usize
    }

    /// The brain counted `tokens` for a prompt whose history was `history_est` (char/4). The
    /// rate comes from the growth since its previous count (what it adds to every prompt
    /// cancels out); the fixed part is what is left.
    fn learn_ratio(&mut self, tokens: u64, history_est: usize) {
        if tokens == 0 {
            return;
        }
        self.tok_ratio = learned_rate(
            self.tok_ratio,
            self.tok_last,
            tokens,
            history_est,
            self.overhead_estimate(),
        );
        self.tok_last = (tokens, history_est);
        self.tok_fixed = Some((tokens as usize).saturating_sub(self.scaled(history_est)));
    }

    /// The brain refused a prompt of `n` tokens (0: size not given) as too big for its
    /// context: learn its counting and reflect. False when no room could be made.
    fn make_room_after_overflow(&mut self, n: u64) -> bool {
        let lim = self.ctx_budget();
        let counted = self.live_tokens();
        let est = self.history_token_estimate();
        if n > 0 {
            // one count is all there is: the history takes what the fixed part leaves
            let fixed = self.tok_fixed.unwrap_or_else(|| self.overhead_estimate());
            if est > 0 && n as usize > fixed {
                let r = (n as usize - fixed) as f64 / est as f64;
                self.tok_ratio = r.clamp(self.tok_ratio, 3.0);
            }
            self.learn_ratio(n, est);
        } else {
            self.tok_ratio = (self.tok_ratio * 1.2).min(3.0);
        }
        self.api_ctx_used = (n as usize).max(lim);
        self.api_ctx_len = self.history.len();
        let theirs = if n > 0 { n.to_string() } else { "more".into() };
        self.con.writeln(&self.con.c(
            GRAY,
            &format!("  [context full: the brain counts {theirs} tokens, bia counted {counted}; reflecting]"),
        ));
        self.tools.pending_reflect.set(true);
        let before = self.history.len();
        self.ensure_room();
        self.history.len() < before
    }

    /// What a reflection is asked on: the whole context when it fits with room for the
    /// answer; else without what came after the span, then with long messages shortened (head
    /// and tail). A full context must still be reflected in words, not only as a list of names.
    fn reflect_source(&self, end: usize) -> Vec<Msg> {
        let lim = self.ctx_budget();
        let room = 4096.min(lim / 4);
        let fits = |v: &[Msg]| {
            lim == 0 || self.scaled(est_tokens(v) + self.overhead_estimate()) + room <= lim
        };
        if fits(&self.history) {
            return self.history.clone();
        }
        let mut v: Vec<Msg> = self.history[..end.min(self.history.len())].to_vec();
        // the cache is lost anyway: here the profiles need not go along
        v.retain(|m| !is_profile_note(m));
        if let Some(instr) = self.history.last() {
            v.push(instr.clone());
        }
        let mut keep = 8000usize;
        while !fits(&v) && keep >= 250 {
            let n = v.len();
            for m in v.iter_mut().take(n.saturating_sub(1)) {
                let chars = m.content.chars().count();
                if chars > keep {
                    let head: String = m.content.chars().take(keep / 2).collect();
                    let tail: String = m.content.chars().skip(chars - keep / 2).collect();
                    m.content = format!("{head}\n…[{} characters left out]…\n{tail}", chars - keep);
                }
            }
            keep /= 2;
        }
        v
    }

    /// A waiting message's size in the brain's tokens (queue.rs counts 3 characters a token;
    /// a brain that counts more gets its own rate).
    fn queue_tokens(&self, ib: &Inbound) -> usize {
        let t = crate::queue::tokens(ib);
        t.max(self.scaled(t * 3 / 4))
    }

    /// The profiles that enter the context with each of these messages, in tokens (each
    /// profile once).
    fn profile_tokens(&self, msgs: &[&Inbound]) -> Vec<usize> {
        let mut seen = std::collections::HashSet::new();
        msgs.iter()
            .map(|ib| {
                if ib.identity == ID_SYSTEM || ib.channel.starts_with(crate::jobs::PREFIX) {
                    return 0;
                }
                let who = self
                    .contact_of(&ib.identity, &ib.channel, &ib.sender, ib.group)
                    .unwrap_or_default();
                Self::subjects(&self.tools.contacts, &who, &ib.channel)
                    .into_iter()
                    .filter(|s| seen.insert(s.clone()))
                    .filter_map(|s| self.missing_profile(&s))
                    .map(|t| self.scaled(t.chars().count().div_ceil(4)))
                    .sum()
            })
            .collect()
    }

    /// The stored count no longer matches the history (a reflection, a cut): estimate again.
    fn forget_usage(&mut self) {
        self.api_ctx_used = 0;
        self.api_ctx_len = 0;
        // the next count's growth is not comparable with the last one; rate and fixed part stay
        self.tok_last = (0, 0);
    }

    fn spine_len(&self) -> usize {
        let mut i = self.history.len();
        while i > 0
            && !crate::memory::is_stub(&self.history[i - 1].name, &self.history[i - 1].content)
        {
            i -= 1;
        }
        i
    }

    fn ensure_room(&mut self) {
        if self.need_watermark() {
            if let Some(key) = self.tools.dream.reset_open() {
                // reading the journal filled the window: no reflection of that reading; the
                // task is posted again with the model's notes
                self.prune_dream(
                    &key,
                    "the context filled up; this task comes again with your notes",
                );
                if !self.need_watermark() {
                    return;
                }
            }
        }
        for _ in 0..4 {
            let lim = self.ctx_budget();
            if lim == 0 {
                return;
            }
            // Must match need_watermark / compact_once — the old `+ 16` gate returned
            // before compact whenever we were in the watermark band (lim-2048 .. lim-16).
            if !self.tools.pending_reflect.get() && !self.need_watermark() {
                return;
            }
            if !self.compact_once() {
                return;
            }
        }
    }

    fn compact_once(&mut self) -> bool {
        self.compact_once_with(false)
    }

    /// Where the messages the model has not had a step with yet begin (history.len() if none).
    fn fresh_from(&self) -> usize {
        if self.unworked.is_empty() {
            return self.history.len();
        }
        self.history
            .iter()
            .position(|m| self.unworked.contains(&m.id))
            .unwrap_or(self.history.len())
    }

    /// One reflection. `want`: room is wanted for waiting messages (queue planning), so it
    /// runs below the watermark too. Messages the model has not had a step with stay as they are.
    fn compact_once_with(&mut self, want: bool) -> bool {
        let spine = self.spine_len();
        let fresh = self.fresh_from().max(spine);
        // profiles alone are nothing to reflect: they would only come back
        let tail = self.history[spine..fresh].iter().filter(|m| !is_profile_note(m)).count();
        let forced = want || self.tools.pending_reflect.get();
        if !forced && !self.need_watermark() {
            return false;
        }
        const SPINE_STUB_LIMIT: usize = 8;
        let foldable = worth_folding(&self.history[..spine]);
        // Many reflections that outweigh the new work are folded first: reflecting a small
        // tail frees nearly nothing when the reflections fill the context, and the next step
        // only reflects again (Dima, 2026-12-20: 151 stubs, ~100k tokens, five reflections
        // of a few messages each before the stubs were folded by chance).
        if spine > SPINE_STUB_LIMIT
            && foldable
            && (tail == 0 || spine_outweighs(&self.history[..spine], &self.history[spine..fresh]))
        {
            return self.compact_range(0, spine, true);
        }
        if tail > 0 {
            return self.compact_range(spine, fresh, false);
        }
        if spine > 0 && foldable {
            return self.compact_range(0, spine, true);
        }
        self.tools.pending_reflect.set(false);
        false
    }

    fn compact_range(&mut self, start: usize, end: usize, rollup: bool) -> bool {
        if start >= end || end > self.history.len() {
            return false;
        }
        // a reflection takes a while (seconds, a slow brain much longer): someone in a call
        // with bia hears why it is quiet instead of silence
        for (channel, lang) in self.tools.unanswered.calls_now() {
            let text = crate::unanswered::think_text(&lang);
            if self.tools.speak_in_call(&channel, text, &lang) {
                self.con.writeln(&self.con.c(
                    GRAY,
                    &format!("  [{channel}: \"{text}\" while bia reflects]"),
                ));
            }
        }
        let span: Vec<Msg> = self.history[start..end]
            .iter()
            .filter(|m| !is_profile_note(m))
            .cloned()
            .collect();
        if span.is_empty() {
            return false;
        }
        let t_start = span
            .iter()
            .find_map(|m| crate::memory::issued_of(&m.content))
            .unwrap_or_else(crate::clock::rfc3339_now);
        let t_end = span
            .iter()
            .rev()
            .find_map(|m| crate::memory::issued_of(&m.content))
            .unwrap_or_else(|| t_start.clone());
        let msg_ids: Vec<String> = span
            .iter()
            .map(|m| m.id.clone())
            .filter(|s| !s.is_empty())
            .collect();
        let child_ids: Vec<String> = if rollup {
            span.iter()
                .filter_map(|m| crate::memory::stub_id(&m.content))
                .collect()
        } else {
            vec![]
        };
        let depth = if rollup {
            1 + span
                .iter()
                .map(|m| crate::memory::stub_depth(&m.content))
                .max()
                .unwrap_or(0)
        } else {
            0
        };
        self.set_state("reflecting");
        self.con.writeln(&self.con.c(
            GRAY,
            &format!(
                "  [reflecting {} .. {} ({} {}, depth {})]",
                t_start,
                t_end,
                span.len(),
                if rollup { "stubs" } else { "messages" },
                depth
            ),
        ));
        let known = self.memory.category_names();
        let instr = crate::memory::instruction(&t_start, &t_end, &known, rollup);
        self.history.push(Msg::user(envelope(
            ID_SYSTEM,
            CH_CONSOLE,
            crate::clock::now(),
            &crate::console::mint_msg_id(),
            &instr,
        )));
        let Some(text) = self.generate_reflect(end) else {
            self.history.pop();
            self.set_state("idle");
            return false;
        };
        self.history.pop();
        let mut parsed = crate::memory::parse_blocks(&text, &t_start, &t_end);
        if parsed.len() < 2 {
            let idents = span_identities(&span);
            let tools = span_tools(&span);
            let cats: Vec<String> = span
                .iter()
                .filter_map(|m| crate::memory::stub_field(&m.content, "category"))
                .collect();
            for extra in
                crate::memory::mechanical(&t_start, &t_end, span.len(), &idents, &tools, &cats)
            {
                let cat = crate::memory::normalize_category(&extra.category);
                if !parsed
                    .iter()
                    .any(|p| crate::memory::normalize_category(&p.category) == cat)
                {
                    parsed.push(extra);
                }
            }
        }
        if parsed.is_empty() {
            parsed = crate::memory::mechanical(
                &t_start,
                &t_end,
                span.len(),
                &span_identities(&span),
                &span_tools(&span),
                &[],
            );
        }
        let recs = self.memory.build_records(
            parsed,
            depth,
            if rollup { vec![] } else { msg_ids },
            child_ids,
            &t_start,
            &t_end,
        );
        if let Err(e) = self.memory.save_records(&recs) {
            self.con.writeln(
                &self
                    .con
                    .c(RED, &format!("  [could not save reflections: {e:#}]")),
            );
            return false;
        }
        let tail = self.history.split_off(end);
        let _gone = self.history.split_off(start);
        for rec in &recs {
            let mut m = Msg::user(envelope(
                ID_SYSTEM,
                CH_CONSOLE,
                crate::clock::now(),
                &crate::console::mint_msg_id(),
                &crate::memory::stub_body(rec),
            ));
            m.name = crate::memory::stub_name().into();
            self.push_history(m);
            let preview: String = rec.text.chars().take(120).collect();
            self.con.writeln(&self.con.c(
                GRAY,
                &format!(
                    "  [{}] {} .. {}  {}",
                    rec.category,
                    rec.t_start,
                    rec.t_end,
                    preview.replace('\n', " ")
                ),
            ));
        }
        self.history.extend(tail);
        self.sweep_profiles();
        // function schemas sent in the compacted span are gone from the model's view
        self.tools.forget_schemas();
        // Drop stale API usage so the next watermark check sees the compacted window.
        self.forget_usage();
        self.tools.pending_reflect.set(false);
        self.note_reflection();
        self.save_state(false);
        true
    }

    /// The loop guard: reflections that keep coming with at most one model step between them
    /// while messages wait mean the queue fills the context as fast as it is reflected; from
    /// then on a share of it stays free until the queue is empty.
    fn note_reflection(&mut self) {
        if !self.pending.is_empty() && self.steps_since_reflect <= 1 {
            self.tight_reflects += 1;
        } else {
            self.tight_reflects = 0;
        }
        self.steps_since_reflect = 0;
        if self.tight_reflects >= 2 && !self.queue_reserve && !self.pending.is_empty() {
            self.queue_reserve = true;
            self.queue_noticed_at = 0; // the model hears of it with the next delivery
            self.con.writeln(&self.con.c(
                GRAY,
                &format!(
                    "  [queue: reflections keep coming while {} message(s) wait; {}% of the context stays free until the queue is empty]",
                    self.pending.len(),
                    crate::queue::LOOP_RESERVE_PCT
                ),
            ));
        }
    }

    /// The model had a step with what was delivered.
    fn after_step(&mut self) {
        self.unworked.clear();
        self.steps_since_reflect = self.steps_since_reflect.saturating_add(1);
    }

    /// Tokens the context holds now, the system prompt and tool list included.
    fn used_tokens(&self) -> usize {
        if self.remote.is_some() {
            return self.live_tokens();
        }
        self.live_tokens()
    }

    /// Room kept free for the model's own work when deciding what to deliver.
    fn queue_reserve_tokens(&self, lim: usize) -> usize {
        if self.queue_reserve {
            lim * crate::queue::LOOP_RESERVE_PCT / 100
        } else {
            4096.min(lim / 4)
        }
    }

    /// Tokens of what the model already worked on and is not reflected yet (between the last
    /// reflection and the first message it has not had a step with).
    fn worked_tail_tokens(&self) -> usize {
        let spine = self.spine_len();
        let fresh = self.fresh_from().max(spine);
        let work: Vec<Msg> = self.history[spine..fresh]
            .iter()
            .filter(|m| !is_profile_note(m))
            .cloned()
            .collect();
        self.scaled(est_tokens(&work))
    }

    /// One reflection of what the model already worked on, to make room for waiting messages.
    fn compact_worked(&mut self) -> bool {
        let spine = self.spine_len();
        let fresh = self.fresh_from().max(spine);
        fresh > spine && self.compact_range(spine, fresh, false)
    }

    /// The queue is empty: the busy spell is over.
    fn queue_idle(&mut self) {
        if self.queue_reserve {
            self.con.writeln(
                &self
                    .con
                    .c(GRAY, "  [queue: empty again; the context is used whole]"),
            );
        }
        self.queue_reserve = false;
        self.tight_reflects = 0;
        self.queue_told.clear();
    }

    /// A group message counts as unanswered only when it is meant for bia (queue.rs).
    fn wants_answer(&self, ib: &Inbound) -> bool {
        let me = crate::me::Me::load(&self.tools.files_dir).name;
        crate::queue::Ranker {
            book: &self.tools.contacts,
            groups: &self.tools.chat_groups,
            me: &me,
        }
        .wants_answer(ib)
    }

    fn ranker_tiers(&self, msgs: &[Inbound]) -> Vec<crate::queue::Tier> {
        let me = crate::me::Me::load(&self.tools.files_dir).name;
        let rk = crate::queue::Ranker {
            book: &self.tools.contacts,
            groups: &self.tools.chat_groups,
            me: &me,
        };
        msgs.iter().map(|ib| rk.tier(ib)).collect()
    }

    /// The waiting messages that go to the model now (queue.rs), in the order they enter the
    /// conversation, with a `[queue]` notice last when some still wait. Not recorded yet.
    /// Room is made first by reflecting what the model already worked on; the first message
    /// always goes when the model has nothing new, so the queue keeps moving.
    fn admit(&mut self) -> Vec<Inbound> {
        if !self.pending.iter().any(|ib| console_command(ib).is_none()) {
            self.queue_idle();
            return vec![];
        }
        let lim = self.ctx_budget();
        if lim > 0 {
            let files = self.tools.files_dir.clone();
            let long_dir = files.join("inbox").join("long");
            let mut cut = vec![];
            for ib in self
                .pending
                .iter_mut()
                .filter(|ib| console_command(ib).is_none())
            {
                let n = ib.text.chars().count();
                if crate::queue::cut_long(ib, lim, &long_dir, &files) {
                    cut.push(format!("  [queue: a {n}-character message from {}@{} was cut to fit the context; whole in files/inbox/long]", ib.identity, ib.channel));
                }
            }
            for l in cut {
                self.con.writeln(&self.con.c(GRAY, &l));
            }
            // plan before delivering: when what waits does not fit, reflect what the model has
            // already worked on (once, and only when that is worth a reflection); the waiting
            // messages are still in `pending` here, so the loop guard counts them
            let reserve = self.queue_reserve_tokens(lim);
            let waiting: Vec<&Inbound> = self
                .pending
                .iter()
                .filter(|ib| console_command(ib).is_none())
                .collect();
            let need: usize = waiting.iter().map(|ib| self.queue_tokens(ib)).sum::<usize>()
                + self.profile_tokens(&waiting).iter().sum::<usize>();
            let free = lim.saturating_sub(self.used_tokens() + reserve);
            if free < need.min(lim / 2) && self.worked_tail_tokens() >= lim / 8 {
                self.compact_worked();
            }
        }
        let batch = std::mem::take(&mut self.pending);
        let (cmds, msgs): (Vec<_>, Vec<_>) = batch
            .into_iter()
            .partition(|ib| console_command(ib).is_some());
        self.pending = cmds;
        if lim == 0 {
            return msgs;
        }
        let reserve = self.queue_reserve_tokens(lim);
        let free = lim.saturating_sub(self.used_tokens() + reserve);
        let tiers = self.ranker_tiers(&msgs);
        let profiles = self.profile_tokens(&msgs.iter().collect::<Vec<_>>());
        let items: Vec<crate::queue::Item> = msgs
            .iter()
            .zip(&tiers)
            .zip(&profiles)
            .map(|((ib, &tier), &extra)| crate::queue::Item {
                tier,
                chat: ib.channel.clone(),
                issued: crate::clock::unix(ib.issued),
                tokens: self.queue_tokens(ib) + extra,
            })
            .collect();
        let mut picked = crate::queue::pick(&items, free);
        if !self.unworked.is_empty() && picked.first().is_some_and(|&i| items[i].tokens > free) {
            picked.clear();
        }
        let order = crate::queue::delivery_order(&items, &picked);
        let mut slots: Vec<Option<Inbound>> = msgs.into_iter().map(Some).collect();
        let mut out: Vec<Inbound> = order.iter().filter_map(|&i| slots[i].take()).collect();
        let rest: Vec<(crate::queue::Tier, Inbound)> = slots
            .into_iter()
            .enumerate()
            .filter_map(|(i, s)| s.map(|ib| (tiers[i], ib)))
            .collect();
        if rest.is_empty() {
            self.queue_idle();
        } else {
            self.con.writeln(&self.con.c(
                GRAY,
                &format!(
                    "  [queue: {} delivered, {} wait (context {}/{} tokens)]",
                    out.len(),
                    rest.len(),
                    self.used_tokens().min(lim),
                    lim
                ),
            ));
            if !out.is_empty() {
                if let Some(n) = self.queue_notice(&rest) {
                    out.push(n);
                }
            }
        }
        self.pending.extend(rest.into_iter().map(|(_, ib)| ib));
        out
    }

    /// `[queue] …` for the model, when chats started waiting since it was last told or a
    /// while has passed (queue::NOTICE_EVERY_SECS).
    fn queue_notice(&mut self, rest: &[(crate::queue::Tier, Inbound)]) -> Option<Inbound> {
        let refs: Vec<(crate::queue::Tier, &Inbound)> =
            rest.iter().map(|(t, ib)| (*t, ib)).collect();
        let w = crate::queue::waiting(&refs);
        let chats: std::collections::HashSet<&str> = w.iter().map(|x| x.chat.as_str()).collect();
        self.queue_told.retain(|c| chats.contains(c.as_str()));
        let newly: Vec<String> = w
            .iter()
            .filter(|x| !self.queue_told.contains(&x.chat))
            .filter(|x| crate::tools::chat_bus(&x.chat).is_some() || crate::tools::is_web(&x.chat))
            .map(|x| x.chat.clone())
            .collect();
        let now = crate::clock::unix(crate::clock::now());
        if newly.is_empty()
            && now.saturating_sub(self.queue_noticed_at) < crate::queue::NOTICE_EVERY_SECS
        {
            return None;
        }
        self.queue_told.extend(newly.iter().cloned());
        self.queue_noticed_at = now;
        Some(Inbound {
            identity: ID_SYSTEM.into(),
            channel: crate::queue::CH_QUEUE.into(),
            issued: crate::clock::now(),
            id: crate::console::mint_msg_id(),
            text: crate::queue::notice(&w, &newly, now, self.queue_reserve),
            sender: String::new(),
            group: false,
        })
    }

    /// queue_take: move waiting messages into the conversation now (they follow the round's
    /// tool results), as many as fit.
    fn take_call(&mut self, args: &serde_json::Value) -> (String, bool) {
        let chat = args
            .get("chat")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let count = args
            .get("count")
            .and_then(|v| v.as_u64())
            .unwrap_or(20)
            .clamp(1, 500) as usize;
        let lim = self.ctx_budget();
        let taken_tokens: usize = self.taken.iter().map(|ib| self.queue_tokens(ib)).sum();
        let free = if lim == 0 {
            usize::MAX
        } else {
            lim.saturating_sub(self.used_tokens() + self.queue_reserve_tokens(lim) + taken_tokens)
        };
        let idx: Vec<usize> = (0..self.pending.len())
            .filter(|&i| console_command(&self.pending[i]).is_none())
            .filter(|&i| chat.is_empty() || self.pending[i].channel == chat)
            .collect();
        if idx.is_empty() {
            let left = self
                .pending
                .iter()
                .filter(|ib| console_command(ib).is_none())
                .count();
            return (
                if chat.is_empty() {
                    "nothing waits".into()
                } else {
                    format!("nothing waits from {chat} ({left} message(s) wait from other chats)")
                },
                false,
            );
        }
        let cand: Vec<Inbound> = idx.iter().map(|&i| self.pending[i].clone()).collect();
        let tiers = self.ranker_tiers(&cand);
        let profiles = self.profile_tokens(&cand.iter().collect::<Vec<_>>());
        let items: Vec<crate::queue::Item> = cand
            .iter()
            .zip(&tiers)
            .zip(&profiles)
            .map(|((ib, &tier), &extra)| crate::queue::Item {
                // one chat: its own order, oldest first
                tier: if chat.is_empty() { tier } else { 0 },
                chat: ib.channel.clone(),
                issued: crate::clock::unix(ib.issued),
                tokens: self.queue_tokens(ib) + extra,
            })
            .collect();
        let mut used = 0;
        let mut take: Vec<usize> = vec![];
        for k in crate::queue::offer_order(&items) {
            if take.len() >= count || used + items[k].tokens > free {
                break;
            }
            used += items[k].tokens;
            take.push(k);
        }
        let waiting_there = idx.len();
        if take.is_empty() {
            return (
                format!(
                    "no room in your context for them now ({waiting_there} wait{}); finish what you have, they come by themselves after the next reflection",
                    if chat.is_empty() { String::new() } else { format!(" from {chat}") }
                ),
                false,
            );
        }
        let chosen: std::collections::HashSet<usize> = take.iter().map(|&k| idx[k]).collect();
        let mut keep = vec![];
        let mut moved = vec![];
        for (i, ib) in std::mem::take(&mut self.pending).into_iter().enumerate() {
            if chosen.contains(&i) {
                moved.push(ib);
            } else {
                keep.push(ib);
            }
        }
        self.pending = keep;
        moved.sort_by_key(|ib| ib.issued);
        let n = moved.len();
        self.taken.extend(moved);
        let left = waiting_there - n;
        let total_left = self
            .pending
            .iter()
            .filter(|ib| console_command(ib).is_none())
            .count();
        (
            format!(
                "took {n} of {waiting_there} waiting{} (they follow this result); {left} still wait{}{}",
                if chat.is_empty() { String::new() } else { format!(" from {chat}") },
                if chat.is_empty() { String::new() } else { " there".to_string() },
                if left > 0 && n < count { " (no more room now)" } else { "" }
            ) + &if chat.is_empty() || total_left == left { String::new() } else { format!(", {total_left} in all") },
            false,
        )
    }

    /// `None` when a slash command or a blank Enter stopped the reflection.
    /// `end`: where the span being reflected ends (the instruction is the last message).
    fn generate_reflect(&mut self, end: usize) -> Option<String> {
        let queued: std::cell::RefCell<Vec<Inbound>> = std::cell::RefCell::new(vec![]);
        let out = if self.remote.is_some() {
            let src = self.reflect_source(end);
            let history = self
                .tools
                .fold_invoke_for_remote(normalize_history(self.format, &src));
            let system = self.system.clone();
            let remote = self.remote.as_ref().unwrap();
            let con = self.con.clone();
            let mut shown = Printer::new(con.clone(), "\u{0}never", self.show_thinking, false);
            match remote.generate_polled(
                &system,
                &self.tools.prompt_specs(),
                history,
                &mut |thought, piece| {
                    if thought {
                        shown.push_thought(piece);
                    } else {
                        shown.push(piece);
                    }
                    keep_generating(&con, &queued, false)
                },
                &mut || keep_generating(&con, &queued, false),
                std::time::Duration::from_secs(180),
            ) {
                Ok(r) => {
                    shown.flush();
                    if r.stop == "interrupted" {
                        None
                    } else {
                        Some(r.text)
                    }
                }
                Err(e) => {
                    shown.flush();
                    self.con
                        .writeln(&self.con.c(RED, &format!("  [reflect: {e:#}]")));
                    Some(String::new())
                }
            }
        } else {
            Some(String::new())
        };
        self.stash_busy(queued.into_inner());
        out
    }

    /// Apply a context-window change to the brain (its models.json entry). bia's own local
    /// model restarts with the new window; the previous one comes back on failure.
    fn apply_context(&mut self, tokens: u32) -> String {
        let mut m = self.models();
        let Some(e) = m.models.first().cloned() else {
            return "no brain in models.json; context not changed".into();
        };
        let old = self.ctx_budget() as u32;
        if !e.gguf.is_empty() {
            let Some(l) = self.llm.as_mut() else {
                return "the local model is not running; context not changed".into();
            };
            self.con.writeln(&self.con.c(GRAY, &format!("  restarting the local model with context {tokens} (was {old})…")));
            match l.reload_ctx(tokens) {
                Ok(live) => {
                    m.models[0].ctx = live;
                    self.save_models(&m);
                    let line = self.reload_models(false);
                    if live != tokens {
                        format!("local context {live} tokens (asked {tokens}, clamped to the trained window; was {old}); {line}")
                    } else {
                        format!("local context {live} tokens (was {old}); {line}")
                    }
                }
                Err(e) => {
                    let _ = self.reload_models(false);
                    format!("local context {tokens} failed ({e:#}); kept {old}")
                }
            }
        } else {
            let want = bia_models::ctx_or_default(tokens);
            m.models[0].ctx = want;
            self.save_models(&m);
            let line = self.reload_models(false);
            if self.remote.is_some() {
                format!("context {want} tokens (was {old})")
            } else {
                m.models[0].ctx = old;
                self.save_models(&m);
                format!("context {want} failed ({line}); restored {old}: {}", self.reload_models(false))
            }
        }
    }

    /// This machine's CA (files/state/pki): client certificates for the web MCP.
    fn pki(&self) -> Result<bia_pki::Pki, String> {
        bia_pki::Pki::load_or_create(&self.tools.files_dir).map_err(|e| format!("{e:#}"))
    }

    fn print_web_info(&self) {
        let line = crate::weblink::info_line(&self.tools.files_dir);
        self.con.writeln(&self.con.c(GRAY, &format!("  {line}")));
    }

    /// Things the model scheduled with tools: forgetting the conversation.
    /// A dream task ended (task_done passed): out with its work from the live context.
    fn after_dream_calls(&mut self) {
        if let Some(f) = self.tools.dream.take_finished() {
            self.prune_dream(&f.key, &f.note);
        }
    }

    /// Remove a dream task's traffic from the live context: its task message, the calls of
    /// the dream tools and their results (the journal keeps all of it). What was said to
    /// people meanwhile stays. One short line says what was done.
    fn prune_dream(&mut self, key: &str, note: &str) {
        let marker = format!("[dream task {key}]");
        let Some(start) = self
            .history
            .iter()
            .position(|m| m.role == Role::User && m.content.contains(&marker))
        else {
            return;
        };
        let mut drop_calls = std::collections::HashSet::new();
        let mut kept = Vec::with_capacity(self.history.len());
        for (i, mut m) in std::mem::take(&mut self.history).into_iter().enumerate() {
            if i < start {
                kept.push(m);
                continue;
            }
            if i == start {
                continue;
            }
            match m.role {
                Role::Assistant if !m.tool_calls.is_empty() => {
                    let (dream, other): (Vec<ToolCall>, Vec<ToolCall>) =
                        m.tool_calls.into_iter().partition(|c| {
                            crate::dream::DREAM_TOOLS.contains(
                                &crate::tools::Tools::expand_call(&c.name, &c.args)
                                    .0
                                    .as_str(),
                            )
                        });
                    drop_calls.extend(dream.into_iter().map(|c| c.id));
                    if other.is_empty() {
                        continue;
                    }
                    m.tool_calls = other;
                    kept.push(m);
                }
                Role::Tool if drop_calls.contains(&m.call_id) => {}
                // the task posted again (a reminder after it stalled)
                Role::User if m.content.contains(&marker) => {}
                _ => kept.push(m),
            }
        }
        self.history = kept;
        let line = if note.is_empty() {
            format!("dreamed: {key}")
        } else {
            format!("dreamed: {key}: {note}")
        };
        let m = Msg::user(envelope(
            ID_SYSTEM,
            crate::dream::CH_DREAM,
            crate::clock::now(),
            &crate::console::mint_msg_id(),
            &line,
        ));
        self.push_history(m);
        self.tools.forget_schemas();
        self.forget_usage();
        self.save_state(false);
    }

    /// After a night (a rebuild switch, a rollback): the memory stubs at the start of the
    /// live context become the calendar's (facts, last month, this month's weeks, this
    /// week's days); today's own reflections and everything after them stay.
    fn dream_spine(&mut self) {
        let Some(stubs) = self.tools.dream.take_spine() else {
            return;
        };
        let today = crate::dream::Day::of(crate::clock::unix(crate::clock::now())).start();
        let spine = self.spine_len();
        let mut old = std::mem::take(&mut self.history);
        let tail = old.split_off(spine);
        let mut fresh = vec![];
        for body in stubs {
            let mut m = Msg::user(envelope(
                ID_SYSTEM,
                CH_CONSOLE,
                crate::clock::now(),
                &crate::console::mint_msg_id(),
                &body,
            ));
            m.name = crate::memory::stub_name().into();
            m.id = self.memory.next_msg_id();
            fresh.push(m);
        }
        // today's reflections (made when the context filled up) are not in the calendar yet
        fresh.extend(old.into_iter().filter(|m| {
            crate::memory::stub_field(&m.content, "bundle").is_some_and(|b| b != "calendar")
                && crate::memory::envelope_body(&m.content)
                    .strip_prefix("reflection ")
                    .and_then(|r| r.split_whitespace().next())
                    .and_then(crate::clock::parse_rfc3339)
                    .is_some_and(|t| t >= today)
        }));
        self.history = fresh;
        self.history.extend(tail);
        self.sweep_profiles();
        self.tools.forget_schemas();
        self.forget_usage();
        self.save_state(false);
        self.con.writeln(&self.con.c(
            GRAY,
            "  [memory: the live context starts from the calendar reflections again]",
        ));
    }

    fn after_turn(&mut self) {
        self.tools.reap_dead_mcps();
        if self.tools.pending_forget.take() {
            self.forget_all();
            self.con.writeln(
                &self
                    .con
                    .c(GRAY, "conversation forgotten (requested by the agent)"),
            );
            return;
        }
        if self.tools.pending_reflect.get() || self.need_watermark() {
            self.ensure_room();
        }
    }

    /// True when the live window is within 2048 tokens of the context budget.
    /// Too little room left for a call: a short call (speech, says, a lookup or two) would
    /// fill the context and a reflection would come in the middle of it.
    fn call_needs_room(&self) -> bool {
        let lim = self.ctx_budget();
        lim > 0 && self.live_tokens().saturating_add(call_reserve(lim)) >= lim
    }

    fn need_watermark(&self) -> bool {
        let lim = self.ctx_budget();
        lim > 0 && self.live_tokens().saturating_add(2048) >= lim
    }

    /// Start from scratch: history, model context, loaded MCPs, queue and the saved files.
    pub fn forget_all(&mut self) {
        self.history.clear();
        self.pending.clear();
        self.job_ready.clear();
        self.text_calls = None;
        self.tools.unanswered.clear();
        self.tools.loaded.clear();
        self.resume = false;
        state::forget(&self.state_path);
        let _ = std::fs::remove_file(self.state_path.with_extension("json.bak"));
        self.memory.forget();
        self.set_state("idle");
    }

    fn save_state(&self, announce: bool) {
        let pending: Vec<state::SavedPending> = self
            .pending
            .iter()
            .chain(self.job_ready.iter())
            .map(state::SavedPending::from_inbound)
            .collect();
        let name = self
            .remote
            .as_ref()
            .map(|r| r.label())
            .unwrap_or_else(|| "none".into());
        match state::save(
            &self.state_path,
            &name,
            &self.history,
            self.tools.loaded_names(),
            pending,
        ) {
            Ok(()) => {
                if announce {
                    self.con.writeln(&self.con.c(
                        GRAY,
                        &format!(
                            "conversation saved ({} messages) -> {}",
                            self.history.len(),
                            self.state_path.display()
                        ),
                    ));
                }
            }
            Err(e) => self.con.writeln(
                &self
                    .con
                    .c(RED, &format!("could not save conversation: {e:#}")),
            ),
        }
    }

    fn command(&mut self, cmd: &str) -> Option<Exit> {
        let mut it = cmd.split_whitespace();
        match it.next().unwrap_or("") {
            "help" | "?" => self.con.writeln(&self.con.c(GRAY,
                "/tools     list tools (built-in and from MCPs)\n/status    memory, context usage, model\n/ctx [n]   show or set the active brain's context window (unload/reload; previous restored on failure)\n/reflect   compact the live window into dated categorized memories now\n/dream [now|on|off|time HH:MM|time auto]  when bia dreams (works on long-term memory at night); now starts it at once\n/memory [status|rebuild|rebuild yes|pause|resume|rollback]  long-term memory: re-reflect the whole journal (rebuild shows the estimate, rebuild yes starts it)\n/save      save the conversation now (it is also autosaved after every turn)\n/call <function>  run any tool yourself: asks for each argument, then runs it (e.g. /call system_model_use to set a brain)\n/model [n|back]  the brains in models.json; n thinks with #n, back swaps the first two\n/update [force] [backups] [/dev/…|internet]  update this OS via the rescue image: from the attached bia system (flash or disk), else the newest GitHub release over the internet; backups carries earlier backups in files/ along\n/rescue [/dev/…]  from the flash: rewrite the internal disk with this system (keeps the disk's agent)\n/fsck      check and repair this disk offline: reboots into the rescue image (e2fsck -f -y), then back here\n/web       show the web app's HTTPS address and CA path (the web MCP)\n/pki issue <id> [user|agent] [root|normal]  issue client cert + one-time pickup URL\n/pki requests [on|off] | approve <id> | deny <id>  certificate requests from other agents (off: refuse new ones)\n/pki peers | connect https://<address> [ca-sha256]  mutual trust with other bias\n/peer [list] | connect|disconnect|ban|unban <name>  live links with other bias (root's ban outranks the agent's)\n/channels  buses and channels\n/contacts  people and groups\n/schedules calendar (tasks and reminders)\n/jobs      in-flight MCP jobs (not calendar)\n/unanswered  human messages the agent has not closed yet\n/prompt    show the frozen system prompt and builtin tool list\n/history [n]  show the last n raw messages (envelopes with timestamps)\n/forget    start from scratch: forget the conversation, context, queue and saved state\n/reboot    reboot the machine (conversation and queue are saved and resumed)\n/poweroff  power off (same)\n/exit      quit (systemd restarts the agent; use /reboot to reboot the machine)",
            )),
            "dream" => {
                let action = it.next().unwrap_or("status");
                let time = it.next().unwrap_or("");
                let r = crate::dream::tool(&self.tools.dream, "dream", &serde_json::json!({"action": action, "time": time}))
                    .unwrap_or_else(|| Ok(String::new()));
                self.con.writeln(&self.con.c(GRAY, &match r {
                    Ok(t) => t,
                    Err(e) => format!("dream: {e:#}"),
                }));
            }
            "memory" => {
                let action = match (it.next().unwrap_or("status"), it.next()) {
                    ("rebuild", Some("yes")) => {
                        // the person at the console is root, saying yes to the estimate
                        self.tools.dream.note_human(true);
                        "start"
                    }
                    ("rebuild", _) => "estimate",
                    (a, _) => a,
                };
                let r = crate::dream::tool(&self.tools.dream, "memory_rebuild", &serde_json::json!({"action": action}))
                    .unwrap_or_else(|| Ok(String::new()));
                let mut text = match r {
                    Ok(t) => t,
                    Err(e) => format!("memory: {e:#}"),
                };
                if action == "estimate" && !text.starts_with("memory:") {
                    text.push_str("\nType /memory rebuild yes to start it.");
                }
                self.con.writeln(&self.con.c(GRAY, &text));
            }
            "tools" => {
                let visible: Vec<String> = self.tools.visible_specs().iter().map(|t| t.name.clone()).collect();
                for s in &self.tools.specs {
                    if s.name == "use_mcp" || s.name == "invoke" {
                        continue;
                    }
                    let vis = visible.contains(&s.name);
                    self.con.writeln(&format!("  {} {}{}", self.con.c(if vis { YELLOW } else { GRAY }, &format!("{:<28}", s.name)), first_line(&s.description), if vis { "" } else { "  (not loaded)" }));
                }
                let loaded = self.tools.loaded_names();
                for srv in &mut self.tools.servers {
                    let alive = srv.alive();
                    let is_loaded = loaded.contains(&srv.name);
                    self.con.writeln(&format!("  MCP {} v{} ({}) {}{}", srv.name, srv.version, srv.dir.display(), if alive { "running" } else { "EXITED" }, if is_loaded { ", functions loaded" } else { ", functions not loaded (discover path mcp/<name> enable=true)" }));
                }
            }
            "status" => {
                let m = crate::sys::meminfo();
                let brain = match (&self.remote, self.llm.as_ref().map(|l| &l.info)) {
                    (Some(r), Some(i)) => format!(
                        "{} (local: {}, {}, {} params, {}{})",
                        r.label(), i.name, i.arch, human_count(i.n_params), human(i.size_bytes),
                        i.experts.as_ref().map(|e| format!(", {e}")).unwrap_or_default()
                    ),
                    (Some(r), None) => r.label(),
                    (None, _) => format!(
                        "none ({})",
                        self.load_error.clone().unwrap_or_else(|| "models.json lists no model".into())
                    ),
                };
                self.con.writeln(&format!(
                    "machine   {}\ntime      {}  tz {}  ntp {}\nmodel     {}\ncontext   {} / {} tokens\nRAM       {} total, {} used (anonymous), {} page cache, {} available\nswap      {} total, {} free\nhistory   {} messages{}\nmemory    {} reflections, {} journal\nunanswered {} open ({} muted)\nconsoles  {}",
                    crate::hw::summary(),
                    crate::clock::rfc3339_now(),
                    crate::clock::timezone_name(),
                    if crate::clock::snapshot().ntp { "on" } else { "off" },
                    brain, self.live_tokens(), self.ctx_budget(),
                    human(m.total), human(m.total.saturating_sub(m.available)), human(m.cached), human(m.available), human(m.swap_total), human(m.swap_free),
                    self.history.len(), if self.state_path.exists() { " (saved)" } else { "" },
                    self.memory.stats().1, self.memory.stats().0,
                    self.tools.unanswered.len(), self.tools.unanswered.muted_len(),
                    self.con.devices.join(", ")
                ));
            }
            "save" => self.save_state(true),
            "unanswered" => {
                let now = crate::clock::unix(crate::clock::now());
                self.con
                    .writeln(&self.tools.unanswered.format_list(now));
            }
            "reflect" => {
                self.tools.pending_reflect.set(true);
                if self.compact_once() {
                    self.con.writeln(&self.con.c(GRAY, "  reflection stored"));
                } else {
                    self.con.writeln(&self.con.c(GRAY, "  nothing to reflect"));
                }
            }
            "ctx" | "context" => {
                match it.next() {
                    None => {
                        let train = self.llm.as_ref().filter(|_| self.remote.is_some()).map(|l| format!(" (trained max {})", l.info.n_ctx_train)).unwrap_or_default();
                        self.con.writeln(&format!("context {} tokens{}", self.ctx_budget(), train));
                    }
                    Some(v) => match v.parse::<u32>() {
                        Ok(n) if (512..=2_000_000).contains(&n) => {
                            let line = self.apply_context(n);
                            self.con.writeln(&self.con.c(GRAY, &format!("  {line}")));
                        }
                        _ => self.con.writeln("usage: /ctx <tokens>   512..2000000"),
                    },
                }
            }
            "call" => self.console_call(it.next().unwrap_or("")),
            "model" | "models" | "fmm" => {
                let sub = it.next().unwrap_or("");
                let line = match sub {
                    "back" => {
                        let mut m = self.models();
                        if m.back() {
                            self.save_models(&m);
                            self.probation = None;
                            format!("{} (the brain before; /model back again swaps them)", self.reload_models(true))
                        } else {
                            "brain: no other model listed".to_string()
                        }
                    }
                    n if n.parse::<usize>().is_ok() => {
                        let i = n.parse::<usize>().unwrap_or(0);
                        let mut m = self.models();
                        if i >= 1 && i <= m.models.len() {
                            let backup = std::fs::read(&self.models_path).ok();
                            m.promote(i - 1);
                            self.save_models(&m);
                            let line = self.reload_models(true);
                            match (&self.remote, backup) {
                                (None, Some(b)) => format!("{line}; kept the brain before ({})", self.restore_models(&b)),
                                _ => line,
                            }
                        } else {
                            format!("no model #{n}; /model lists them")
                        }
                    }
                    _ => {
                        let m = self.models();
                        let mut out = match &self.remote {
                            Some(r) => format!("brain: {} ctx {}", r.label(), r.ctx),
                            None => format!("brain: none ({})", self.load_error.clone().unwrap_or_else(|| "models.json lists no model".into())),
                        };
                        for (i, e) in m.models.iter().enumerate() {
                            out.push_str(&format!(
                                "\n  #{} {}  {}  key {}{}",
                                i + 1,
                                e.label(),
                                e.url(),
                                e.masked_key(),
                                if e.fails > 0 { format!("  ({} failures in a row: {})", e.fails, e.last_error) } else { String::new() }
                            ));
                        }
                        out.push_str("\n/model <n> thinks with #n; /model back swaps the first two; /call system_model_use adds one");
                        out
                    }
                };
                self.con.writeln(&line);
                if sub == "back" || sub.parse::<usize>().is_ok() {
                    self.system_message(&format!("{line} Same conversation continues; replies stream."));
                }
            }
            "web" => self.print_web_info(),
            "peer" | "peers" => {
                let action = it.next().unwrap_or("list");
                let peer = it.next().unwrap_or("");
                if !matches!(action, "list" | "connect" | "disconnect" | "ban" | "unban") || (action != "list" && peer.is_empty()) {
                    self.con.writeln("usage: /peer [list] | /peer connect|disconnect|ban|unban <name>");
                } else {
                    match self.tools.web_invoke("peer_root", serde_json::json!({"action": action, "peer": peer})) {
                        Ok(t) => {
                            for l in t.lines() {
                                self.con.writeln(&format!("  {l}"));
                            }
                        }
                        Err(e) => self.con.writeln(&self.con.c(RED, &format!("  peer: {e:#}"))),
                    }
                }
            }
            "pki" => {
                match it.next() {
                    Some("issue") => {
                        let identity = it.next().unwrap_or("root");
                        let role = it.next().unwrap_or("user");
                        let trust = it.next().unwrap_or(if identity == "root" {
                            "root"
                        } else {
                            "normal"
                        });
                        match self.pki().and_then(|p| {
                            p.issue_pickup(identity, role, trust).map_err(|e| format!("{e:#}"))
                        }) {
                            Ok((token, meta)) => {
                                let port = crate::weblink::read(&self.tools.files_dir)
                                    .map(|l| l.port)
                                    .filter(|p| *p > 0)
                                    .unwrap_or(443);
                                self.con.writeln(&self.con.c(
                                    GRAY,
                                    &format!("  issued {} for {identity} (role {role}, trust {trust}); one-time PKCS#12 (password 12345678):", meta.serial),
                                ));
                                let urls = crate::listen::pickup_urls(port, &token);
                                if urls.is_empty() {
                                    self.con.writeln(&self.con.c(GRAY, &format!("  /v1/pki/pickup/{token} (no network address yet)")));
                                }
                                for u in urls {
                                    self.con.writeln(&self.con.c(GRAY, &format!("  {u}")));
                                }
                            }
                            Err(e) => self.con.writeln(&self.con.c(RED, &format!("  pki: {e}"))),
                        }
                    }
                    Some("requests") => match self.pki() {
                        Ok(p) => {
                            match it.next() {
                                Some(sw @ ("on" | "off")) => {
                                    if let Err(e) = p.set_requests_open(sw == "on") {
                                        self.con.writeln(&self.con.c(RED, &format!("  pki: {e:#}")));
                                    }
                                }
                                Some(other) => self.con.writeln(&self.con.c(RED, &format!("  pki: requests on|off, not {other}"))),
                                None => {}
                            }
                            self.con.writeln(&self.con.c(GRAY, if p.requests_open() {
                                "  new requests: taken (/pki requests off stops them)"
                            } else {
                                "  new requests: CLOSED, refused at once (/pki requests on takes them again)"
                            }));
                            let list = p.list_requests();
                            if list.is_empty() {
                                self.con.writeln(&self.con.c(GRAY, "  (no certificate requests)"));
                            }
                            for r in list {
                                let note = if r.note.is_empty() { String::new() } else { format!("  \"{}\"", r.note) };
                                self.con.writeln(&format!(
                                    "  {}  {:<8}  {} ({}) from {}{note}",
                                    r.short(), r.status.as_str(), r.identity, r.role, r.source
                                ));
                            }
                        }
                        Err(e) => self.con.writeln(&self.con.c(RED, &format!("  pki: {e}"))),
                    },
                    Some(verb @ ("approve" | "deny")) => {
                        let id = it.next().unwrap_or("");
                        let reason = it.collect::<Vec<_>>().join(" ");
                        match self.pki().and_then(|p| {
                            p.decide_request(id, verb == "approve", "root@console", &reason)
                                .map_err(|e| format!("{e:#}"))
                        }) {
                            Ok(r) => self.con.writeln(&self.con.c(
                                GRAY,
                                &format!("  certificate request {} for {}: {}", r.short(), r.identity, r.status.as_str()),
                            )),
                            Err(e) => self.con.writeln(&self.con.c(RED, &format!("  pki: {e}"))),
                        }
                    }
                    Some("peers") => match self.pki() {
                        Ok(p) => {
                            self.con.writeln(&self.con.c(GRAY, &format!("  this bia is {} to other bias", p.agent_name())));
                            let list = p.peers();
                            if list.is_empty() {
                                self.con.writeln(&self.con.c(GRAY, "  (no peers; /pki connect https://<address> sets up trust with another bia)"));
                            }
                            for peer in list {
                                self.con.writeln(&format!("  {}", peer.describe()));
                            }
                        }
                        Err(e) => self.con.writeln(&self.con.c(RED, &format!("  pki: {e}"))),
                    },
                    Some("connect") => {
                        let url = it.next().unwrap_or("");
                        let pin = it.next();
                        let port = crate::weblink::read(&self.tools.files_dir)
                            .map(|l| l.port)
                            .filter(|p| *p > 0)
                            .unwrap_or(443);
                        match self.pki().and_then(|p| {
                            p.peer_connect(url, pin, None, port, "connected by root on the console")
                                .map_err(|e| format!("{e:#}"))
                        }) {
                            Ok(peer) => self.con.writeln(&self.con.c(
                                GRAY,
                                &format!("  asked {} at {} (CA {}); waiting for its root to approve", peer.name, peer.url, &peer.ca_sha256[..16]),
                            )),
                            Err(e) => self.con.writeln(&self.con.c(RED, &format!("  pki: {e}"))),
                        }
                    }
                    _ => self.con.writeln(
                        "usage: /pki issue <identity> [user|agent] [root|normal] | /pki requests [on|off] | /pki approve <id> | /pki deny <id> [reason] | /pki peers | /pki connect https://<address> [ca-sha256]",
                    ),
                }
            }
            "channels" | "buses" => {
                for c in self.tools.buses.list() {
                    self.con.writeln(&format!("  {}  ({})  {}", c.id, c.bus, c.title));
                }
            }
            "contacts" => {
                let list = self.tools.contacts.list();
                if list.is_empty() {
                    self.con.writeln(&self.con.c(GRAY, "  (no contacts)"));
                }
                for c in list {
                    self.con.writeln(&format!("  {}  {}  <{}>  {}  [{}]", c.id, c.name, c.identifier, c.trust, c.channels.join(",")));
                }
            }
            "schedules" | "schedule" | "calendar" => {
                let text = self.tools.schedules.lock().unwrap_or_else(|e| e.into_inner()).format_list();
                for line in text.lines() {
                    self.con.writeln(&format!("  {line}"));
                }
            }
            "jobs" | "job" => {
                let text = self.tools.jobs.lock().unwrap_or_else(|e| e.into_inner()).format_list();
                for line in text.lines() {
                    self.con.writeln(&format!("  {line}"));
                }
            }
            "history" => {
                let n: usize = it.next().and_then(|v| v.parse().ok()).unwrap_or(6);
                let start = self.history.len().saturating_sub(n);
                for m in &self.history[start..] {
                    let role = match m.role { Role::User => "user", Role::Assistant => "assistant", Role::Tool => "tool" };
                    let text: String = m.content.chars().take(300).collect();
                    self.con.writeln(&format!("{} {}{}", self.con.c(YELLOW, &format!("{role:<9}")), text.replace('\n', " "), if m.content.chars().count() > 300 { "..." } else { "" }));
                }
            }
            "prompt" => {
                let frozen = self.tools.prompt_specs();
                let sp = self.format.system_prompt(&self.system, &frozen);
                let shown: String = sp.chars().take(4000).collect();
                self.con.writeln(&self.con.c(GRAY, &format!("frozen system prompt ({} chars, {} builtin tools; loaded MCPs appended in history: {}):", sp.chars().count(), frozen.len(), self.tools.loaded_names().join(",") )));
                self.con.writeln(&shown);
                if sp.chars().count() > 4000 { self.con.writeln(&self.con.c(GRAY, "...")); }
            }
            "forget" | "clear" | "new" | "reset" => {
                self.forget_all();
                self.con.writeln("conversation forgotten: starting from scratch");
            }
            name @ ("update" | "rescue" | "fsck") => {
                // /update [force] [backups] [/dev/…|internet]   /rescue [/dev/…]   /fsck
                let mut args: Vec<String> = vec![match name {
                    "rescue" => "rescue",
                    "fsck" => "fsck",
                    _ => "start",
                }
                .into()];
                if name == "update" {
                    args.push("--asker=console".into()); // a refusal says /update, not the tool
                }
                for a in it.by_ref() {
                    match a {
                        "force" | "--force" if name == "update" => args.push("--force".into()),
                        "backups" | "--include-backups" if name == "update" => args.push("--include-backups".into()),
                        "internet" | "net" | "github" if name == "update" => {
                            args.push("--from=internet".into())
                        }
                        dev if name == "update" => args.push(format!("--from={dev}")),
                        _ if name == "fsck" => {}
                        dev => args.push(dev.into()),
                    }
                }
                self.con.writeln(if name == "fsck" {
                    "staging the disk check (reboot into the rescue image, e2fsck -f -y, then back here)…"
                } else {
                    "starting attended OS update (fold the agent, then reboot into the rescue image)…"
                });
                self.save_state(true);
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                match run_bia_update(&refs, |line| {
                    self.con.writeln(&self.con.c(GRAY, line));
                }) {
                    Ok(()) => self.con.writeln(&format!("{} staged (if the machine did not reboot, check the lines above)", if name == "fsck" { "disk check" } else { "update" })),
                    Err(e) => self.con.writeln(&self.con.c(RED, &format!("{name}: {e}"))),
                }
            }
            "reboot" => {
                self.save_state(true);
                return Some(Exit::Reboot);
            }
            "poweroff" | "halt" | "shutdown" => {
                self.save_state(true);
                return Some(Exit::Poweroff);
            }
            "exit" | "quit" => return Some(Exit::Quit),
            other => self.con.writeln(&format!("unknown command /{other}; try /help")),
        }
        None
    }

    fn log(&self, role: &str, text: &str) {
        if let Some(p) = &self.session_log {
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(p)
            {
                let _ = writeln!(f, "### {role}\n{text}\n");
            }
        }
    }

    /// The tool round limit was reached. The chain of tool calls ends here: the model answers
    /// with a plain reply (a note to itself: what is done, what is next; no tool call), then
    /// finish_status's system message lets it go on with a fresh budget, posting a status to
    /// the person first (say rounds are free). The person can stop it any time by writing:
    /// their message arrives between rounds.
    fn after_round_limit(&mut self, calls: &[ToolCall]) {
        self.con
            .writeln(&self.con.c(RED, "  [tool round limit reached]"));
        self.answer_unrun(
            calls,
            "not run: a pause in a long task; call it again after the pause",
        );
        // no number here: a model that knows it starts counting and stops by itself
        self.system_message(
            "pause: long tasks are paused now and then, so the calls above were not run. Reply now in plain text, without any tool call: a short note for yourself on what is done and what is next. Then you will be told to go on.",
        );
    }

    /// The model's plain reply after a round limit: close any calls it made anyway and let it
    /// go on, telling the person where it is first.
    fn finish_status(&mut self, calls: &[ToolCall]) {
        self.answer_unrun(
            calls,
            "not run: this reply was only for your note; call it again now if it is still needed",
        );
        self.system_message(
            "continue: go on with the task where you left off. First post a short status to the person who asked with say (what is done, what is next), unless their rules want no statuses, then carry on calling tools as the task needs. These pauses come by themselves: never stop, wait or end your reply because of them. If the person writes to stop or change course, do what they say.",
        );
    }

    /// memory_cut: erase one message, or list the messages holding a fragment. The conversation
    /// is saved twice so that its .bak is clean too, then the old copies are overwritten.
    fn cut_call(&mut self, args: &Value) -> (String, bool) {
        let arg = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string()
        };
        let (id, fragment) = (arg("id"), arg("leaked"));
        // an unknown `find` arrives here as id
        let is_id = id.strip_prefix("m_").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if !arg("find").is_empty() || (!id.is_empty() && !is_id) {
            return ("error: memory_cut does not search, it only erases a message with a leaked secret for good, by its id (m_123). To look something up: memory_messages(find=\"…\")".into(), true);
        }
        let Some(files) = self.memory.dir.parent().map(|p| p.to_path_buf()) else {
            return ("error: no files directory".into(), true);
        };
        if !fragment.is_empty() {
            return match crate::cut::find(&files, &self.history, &fragment) {
                Ok(s) => (s, false),
                Err(e) => (format!("error: {e:#}"), true),
            };
        }
        if id.is_empty() {
            return ("error: id or leaked required".into(), true);
        }
        // root's words are root's: only root has them erased
        if let Ok(a) = self.author_of(&id) {
            let asked = Some(arg("message_id")).filter(|m| !m.is_empty()).and_then(|m| self.author_of(&m).ok());
            if a.root && !asked.is_some_and(|w| w.root && w.source != a.source) {
                return (format!("error: {id} is a message of root: only root has it erased. If it holds a secret, tell root and ask; then pass message_id of root's answer. Its words still hold"), true);
            }
        }
        let old = crate::cut::hold(&[
            self.state_path.clone(),
            self.state_path.with_extension("json.bak"),
        ]);
        match crate::cut::cut_message(&files, &mut self.history, &id) {
            Ok(report) => {
                self.tools.dream.profiles.lock().unwrap().reload();
                self.tools.decisions.reload();
                self.tools.forget_schemas();
                self.forget_usage();
                self.save_state(false);
                self.save_state(false);
                crate::cut::zero(old);
                (report.text(), false)
            }
            Err(e) => (format!("error: {e:#}"), true),
        }
    }

    /// set_model_config: show or change context, round limit and local sampling. Changes that
    /// touch the brain are followed by a short test request and undone when it fails.
    /// self_set: this bia's name and gender (crate::me). Only for root; the new first line
    /// of the system prompt costs one rebuild of the prompt cache.
    fn self_call(&mut self, args: &Value, by_root: bool, by_system: bool) -> (String, bool) {
        let files = self.files_dir();
        let mut me = crate::me::Me::load(&files);
        let asks = args.get("name").is_some() || args.get("gender").is_some();
        if !asks {
            return (
                format!(
                    "name: {}, gender: {}",
                    or_dash(&me.name),
                    or_dash(&me.gender)
                ),
                false,
            );
        }
        if let Some(why) = crate::me::refuse(&me, args, by_root, by_system) {
            return (format!("error: {why}"), true);
        }
        match me.apply(args) {
            Err(e) => (format!("error: {e}"), true),
            Ok(done) if done.is_empty() => ("nothing changed".into(), false),
            Ok(done) => match me.save(&files) {
                Err(e) => (format!("error: not saved: {e}"), true),
                Ok(()) => {
                    self.system = crate::me::with_self(&self.system_base, &me);
                    // its voice follows: every language it speaks gets a voice of this gender
                    let voice = if args.get("gender").is_some() {
                        match bia_speech::learn::set_gender(&me.gender) {
                            Ok(m) => format!(" {m}."),
                            Err(e) => format!(" (voices: {e})"),
                        }
                    } else {
                        String::new()
                    };
                    (format!("{done}. Kept, and the first line of your system prompt now says it. The web app and new certificates use the name.{voice}"), false)
                }
            },
        }
    }

    fn model_config_call(&mut self, args: &Value) -> (String, bool) {
        let ch = match crate::tools::parse_model_change(args) {
            Ok(ch) => ch,
            Err(e) => return (format!("error: {e}"), true),
        };
        let mut done: Vec<String> = vec![];
        let mut failed = false;
        if let Some(r) = ch.max_tool_rounds {
            let old = self.max_tool_rounds;
            self.max_tool_rounds = r;
            let p = crate::config::AgentRuntime::path(&self.files_dir());
            let mut rt = crate::config::AgentRuntime::load(&p);
            rt.max_tool_rounds = Some(r);
            let _ = rt.save(&p);
            done.push(format!("max_tool_rounds {r} (was {old})"));
        }
        if ch.touches_sampling() {
            match self.local_spec.as_ref().map(|s| s.sampling.clone()) {
                None => {
                    done.push("sampling not changed: this machine has no local model".into());
                    failed = true;
                }
                Some(old) => {
                    let mut new = old.clone();
                    ch.apply_sampling(&mut new);
                    self.set_local_sampling(&new);
                    // only bia's own local model uses it; test it when that is the brain
                    let check = if self.llm.is_some() && self.remote.is_some() {
                        self.check_brain()
                    } else {
                        Ok(String::new())
                    };
                    match check {
                        Ok(how) => {
                            let p = crate::config::LocalRuntime::path(&self.files_dir());
                            let mut rt = crate::config::LocalRuntime::load(&p);
                            rt.sampling = Some(new.clone());
                            let _ = rt.save(&p);
                            done.push(format!(
                                "local sampling {}{}",
                                sampling_line(&new),
                                if how.is_empty() {
                                    " (for bia's own local model; other brains keep their own)"
                                        .to_string()
                                } else {
                                    format!("; test request ok, {how}")
                                }
                            ));
                        }
                        Err(e) => {
                            self.set_local_sampling(&old);
                            done.push(format!("local sampling NOT changed: the test request failed with it ({e}); restored {}", sampling_line(&old)));
                            failed = true;
                        }
                    }
                }
            }
        }
        if let Some(n) = ch.context {
            let old = self.ctx_budget() as u32;
            let line = self.apply_context(n);
            self.con.writeln(&self.con.c(GRAY, &format!("  {line}")));
            match self.check_brain() {
                Ok(how) => done.push(format!("{line}; test request ok, {how}")),
                Err(e) => {
                    let back = if old > 0 {
                        self.apply_context(old)
                    } else {
                        "nothing to restore".into()
                    };
                    let again = self
                        .check_brain()
                        .map(|h| format!("works again, {h}"))
                        .unwrap_or_else(|e| format!("still failing: {e}"));
                    done.push(format!("context NOT changed: the test request failed after it ({e}); {back}; {again}"));
                    failed = true;
                }
            }
        }
        let now = self.model_settings();
        if done.is_empty() {
            (now, false)
        } else {
            (
                format!(
                    "{}
now: {now}",
                    done.join("\n")
                ),
                failed,
            )
        }
    }

    fn files_dir(&self) -> std::path::PathBuf {
        // state_path is files/state/<conversation file>
        self.state_path
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| std::path::PathBuf::from("/home/bia/files"))
    }

    fn set_local_sampling(&mut self, s: &crate::config::SamplingCfg) {
        if let Some(spec) = self.local_spec.as_mut() {
            spec.sampling = s.clone();
        }
        if self.llm.is_some() {
            if let Some(r) = self.remote.as_mut() {
                r.extra = Some(sampling_json(s));
            }
        }
    }

    /// The current settings, as set_model_config shows them.
    fn model_settings(&self) -> String {
        let brain = match &self.remote {
            Some(r) if self.llm.is_some() => format!("{} (bia's own local model)", r.label()),
            Some(r) => r.label(),
            None => "none".into(),
        };
        let sampling = self
            .local_spec
            .as_ref()
            .map(|s| sampling_line(&s.sampling))
            .unwrap_or_else(|| "no local model".into());
        format!(
            "brain {brain}; context {}; max_tool_rounds {}; local sampling {sampling}",
            self.ctx_budget(),
            self.max_tool_rounds
        )
    }

    /// A short real request after a settings change: does the brain still answer?
    fn check_brain(&mut self) -> Result<String, String> {
        if self.remote.is_none() {
            return Err("no brain is loaded".into());
        }
        self.probe_remote()
            .map(|_| "the brain answered".into())
            .map_err(|e| format!("{e:#}"))
    }

    /// Calls stored but not run: each still needs its result, or the next request is refused
    /// (an assistant's tool calls must be answered right after it).
    fn answer_unrun(&mut self, calls: &[ToolCall], why: &str) {
        for c in calls {
            self.push_history(Msg::tool(c.name.clone(), c.id.clone(), why.to_string()));
        }
    }

    /// Execute tool calls, print them, append the results to the history.
    fn run_calls(&mut self, calls: &[ToolCall]) {
        self.tools.fired_job.set(false);
        for c in calls {
            let (raw_name, mut raw_args) = crate::tools::Tools::expand_call(&c.name, &c.args);
            // the agent's own argument: never reaches the function (or guide_call, which
            // would map a stray key onto a real parameter)
            let for_arg = take_for_ids(&mut raw_args).or_else(|| c.args.get("for_ids").cloned());
            let (name, args, note) = match self.tools.guide_call(&raw_name, &raw_args) {
                // unwrap once more after guide_call aligned the arguments, the way Tools::call
                // will: a discover(call="bash") must reach the job path below, not the tools
                Ok((n, a, note)) => {
                    let (n, a) = crate::tools::Tools::expand_call(&n, &a);
                    (n, a, note)
                }
                Err(e) => {
                    let result = format!("error: {e}");
                    self.con.writeln(
                        &self
                            .con
                            .c(YELLOW, &format!("  -> {raw_name}({})", raw_args)),
                    );
                    self.con
                        .writeln(&self.con.c(RED, &format!("     ! {result}")));
                    self.log(&format!("tool {raw_name}"), &result);
                    self.push_history(Msg::tool(c.name.clone(), c.id.clone(), result));
                    continue;
                }
            };
            let note_body = |body: String| {
                if note.is_empty() {
                    body
                } else {
                    format!("{note}\n{body}")
                }
            };
            let is_say = name == "say";
            let args_s = args.to_string();
            self.set_state(if is_say { "talking" } else { "tool" });
            if !is_say {
                let shown = if c.name != name {
                    format!("{} → {name}({args_s})", c.name)
                } else {
                    format!("{name}({args_s})")
                };
                self.con.writeln(&self.con.c(
                    YELLOW,
                    &format!(
                        "  -> {}",
                        if shown.len() > 200 {
                            format!("{}...", trunc_bytes(&shown, 200))
                        } else {
                            shown
                        }
                    ),
                ));
                if !note.is_empty() {
                    self.con.writeln(&self.con.c(GRAY, &format!("     {note}")));
                }
            }
            if let Some(held) = self.hold_for_profile(&name, &args) {
                self.con.writeln(&self.con.c(GRAY, &format!("     {}", first_line(&held))));
                self.log(&format!("tool {name}"), &held);
                self.push_history(Msg::tool(c.name.clone(), c.id.clone(), note_body(held)));
                continue;
            }
            let (args, asks) = if is_say {
                match self.decision_say(&args) {
                    Ok(x) => x,
                    Err(e) => {
                        self.con.writeln(&self.con.c(GRAY, &format!("     {}", first_line(&e))));
                        self.log(&format!("tool {name}"), &e);
                        self.push_history(Msg::tool(c.name.clone(), c.id.clone(), note_body(e)));
                        continue;
                    }
                }
            } else {
                (args, None)
            };
            if name == "bash" {
                match self.tools.fire_bash(&args, &c.id) {
                    Ok(jid) => {
                        let served = self.tag_job(&jid, for_arg.as_ref());
                        let stub = note_body(format!("accepted job:{jid}{served}; result will arrive as system|job:{jid}|issued|delivered||…"));
                        self.con.writeln(&self.con.c(GRAY, &format!("     {stub}")));
                        self.log(&format!("tool {name}"), &stub);
                        self.push_history(Msg::tool(c.name.clone(), c.id.clone(), stub));
                        self.tools.fired_job.set(true);
                    }
                    Err(e) => {
                        let result = note_body(format!("error: {e}"));
                        self.con
                            .writeln(&self.con.c(RED, &format!("     ! {result}")));
                        self.log(&format!("tool {name}"), &result);
                        self.push_history(Msg::tool(c.name.clone(), c.id.clone(), result));
                    }
                }
                continue;
            }
            if self.tools.is_mcp(&name) {
                match self.fire_mcp_job(&name, &args, &c.id) {
                    Ok(jid) => {
                        let served = self.tag_job(&jid, for_arg.as_ref());
                        let stub = note_body(format!("accepted job:{jid}{served}; result will arrive as system|job:{jid}|issued|delivered||…"));
                        self.con.writeln(&self.con.c(GRAY, &format!("     {stub}")));
                        self.log(&format!("tool {name}"), &stub);
                        self.push_history(Msg::tool(c.name.clone(), c.id.clone(), stub));
                        self.tools.fired_job.set(true);
                    }
                    Err(e) => {
                        let result = note_body(format!("error: {e}"));
                        self.con
                            .writeln(&self.con.c(RED, &format!("     ! {result}")));
                        self.log(&format!("tool {name}"), &result);
                        self.push_history(Msg::tool(c.name.clone(), c.id.clone(), result));
                    }
                }
                continue;
            }
            let con = self.con.clone();
            let (result, is_err) = if name == "set_model_config" {
                self.model_config_call(&args)
            } else if name == "memory_cut" {
                self.cut_call(&args)
            } else if crate::authority::is_function(name.as_ref()) {
                match self.authority_call(name.as_ref(), &args) {
                    Ok(s) => (s, false),
                    Err(e) => (format!("error: {e:#}"), true),
                }
            } else if crate::rooms::is_function(name.as_ref()) {
                match self.room_call(name.as_ref(), &args) {
                    Ok(s) => (s, false),
                    Err(e) => (format!("error: {e:#}"), true),
                }
            } else if crate::decisions::is_function(name.as_ref()) {
                match self.decision_call(name.as_ref(), &args) {
                    Ok(s) => (s, false),
                    Err(e) => (format!("error: {e:#}"), true),
                }
            } else if name == "profile" || name.starts_with("profile_") {
                match self.profile_call(&name, &args) {
                    Ok(s) => (s, false),
                    Err(e) => (format!("error: {e:#}"), true),
                }
            } else if name == "queue_take" {
                self.take_call(&args)
            } else if name == "self_set" {
                let (root, system) = (self.asker_root, self.asker_system);
                self.self_call(&args, root, system)
            } else {
                self.tools.call(&name, &args, &mut |line| {
                    con.writeln(&con.c(GRAY, &format!("     {line}")))
                })
            };
            if let Some((id, a)) = asks.filter(|_| !is_err) {
                self.tools.decisions.asked(&id, a, crate::clock::unix(crate::clock::now()));
            }
            if !is_say || is_err {
                let shown_result = if name == "discover" && !is_err {
                    if result.chars().count() > 2000 {
                        let end = result
                            .char_indices()
                            .nth(2000)
                            .map(|(i, _)| i)
                            .unwrap_or(result.len());
                        format!("{}…", &result[..end])
                    } else {
                        result.clone()
                    }
                } else if name == "use_mcp" && !is_err {
                    result
                        .split(". Frozen tool list")
                        .next()
                        .unwrap_or(&result)
                        .to_string()
                } else if result.len() > 600 {
                    format!("{}...", trunc_bytes(&result, 600))
                } else {
                    result.clone()
                };
                for l in shown_result.lines() {
                    self.con.writeln(&self.con.c(
                        if is_err { RED } else { GRAY },
                        &format!("     {}{}", if is_err { "! " } else { "" }, l),
                    ));
                }
            }
            self.log(&format!("tool {name}"), &result);
            let result = note_body(result);
            let content = if result.len() > 16 * 1024 {
                format!("{}\n...[truncated]", trunc_bytes(&result, 16 * 1024))
            } else {
                result
            };
            self.push_history(Msg::tool(c.name.clone(), c.id.clone(), content));
        }
    }

    /// The contact behind a message: in a group by the sender's own id, else by the chat.
    fn contact_of(&self, identity: &str, channel: &str, sender: &str, group: bool) -> Option<String> {
        if crate::contacts::identity_channel(channel) {
            return (!identity.is_empty()).then(|| identity.to_string());
        }
        let book = &self.tools.contacts;
        let by_sender = book.find_by_id(sender);
        let c = if group {
            by_sender
        } else {
            book.find_for(identity, channel).or(by_sender)
        };
        c.map(|c| c.id.clone())
    }

    /// Whose profiles count for a message there: the person's, then the group's (a chat without
    /// an entry yet goes by its channel).
    fn subjects(book: &crate::contacts::Contacts, contact: &str, channel: &str) -> Vec<String> {
        let mut v = vec![];
        if !contact.is_empty() {
            v.push(crate::profiles::contact(contact));
        }
        if let Some(g) = book.find_group(channel) {
            v.push(crate::profiles::contact(&g.id));
        } else if !crate::contacts::identity_channel(channel) {
            v.push(crate::profiles::chat(channel));
        }
        v
    }

    /// The profile a `for` names: everyone, a contact, or a chat (a contact's own chat is the
    /// contact).
    fn subject_of(&self, name: &str) -> anyhow::Result<String> {
        let n = name.trim();
        if n == crate::profiles::EVERYONE || n == "general" {
            return Ok(crate::profiles::EVERYONE.into());
        }
        let book = &self.tools.contacts;
        let id = n.strip_prefix("contact:").unwrap_or(n);
        if id == crate::tools::ID_ROOT || book.list().iter().any(|c| c.id == id) {
            return Ok(crate::profiles::contact(id));
        }
        // on web everyone goes by their name: a bia, or someone who asks for a certificate
        if self.said.iter().any(|s| s.identity == id && crate::tools::is_web(&s.channel))
            || self.pki().is_ok_and(|p| {
                p.peers().iter().any(|x| x.name == id) || p.list_requests().iter().any(|r| r.identity == id)
            })
        {
            return Ok(crate::profiles::contact(id));
        }
        let ch = n.strip_prefix("chat:").unwrap_or(n);
        if crate::tools::chat_bus(ch).is_some() || ch.starts_with("phone:") {
            return Ok(match book.find_for("", ch).or_else(|| book.find_group(ch)) {
                Some(c) => crate::profiles::contact(&c.id),
                None => crate::profiles::chat(ch),
            });
        }
        anyhow::bail!("no contact or chat {n}: everyone, a contact id (contact_list), or a channel (channels)")
    }

    /// Who said message `id` (an envelope id, or m_… of the journal). The words the model
    /// passes never decide it.
    fn author_of(&self, id: &str) -> anyhow::Result<crate::profiles::Author> {
        let from_envelope = |content: &str| -> Option<Said> {
            let mut p = content.splitn(6, '|');
            let (identity, channel) = (p.next()?, p.next()?);
            let at = crate::clock::parse_rfc3339(p.next()?)?;
            let id = p.nth(1)?;
            p.next()?;
            (identity != ID_SYSTEM).then(|| Said {
                id: id.into(),
                channel: channel.into(),
                identity: identity.into(),
                sender: String::new(),
                group: false,
                at,
            })
        };
        let mut hits: Vec<Said> = if id.starts_with("m_") {
            self.memory
                .journal_by_ids(&[id.to_string()])
                .iter()
                .filter(|m| m.role == "user")
                .filter_map(|m| from_envelope(&m.content))
                .collect()
        } else {
            vec![]
        };
        // the same message with what its envelope leaves out
        if let Some(h) = hits.first() {
            if let Some(s) = self.said.iter().find(|s| s.id == h.id && s.channel == h.channel) {
                hits = vec![s.clone()];
            }
        }
        if hits.is_empty() {
            hits = self.said.iter().filter(|s| s.id == id).cloned().collect();
        }
        if hits.is_empty() {
            hits = self
                .history
                .iter()
                .filter(|m| m.role == Role::User)
                .filter_map(|m| from_envelope(&m.content))
                .filter(|s| s.id == id)
                .collect();
        }
        // platform ids repeat across chats: the chat of this turn first
        hits.dedup_by(|a, b| a.channel == b.channel);
        if hits.len() > 1 {
            let here = self.tools.reply_to.borrow().as_ref().map(|(_, c)| c.clone());
            hits.retain(|s| Some(&s.channel) == here.as_ref());
        }
        let Some(s) = hits.first() else {
            anyhow::bail!("no message of a person has the id {id}: pass the id of the message in which they said it");
        };
        if !crate::contacts::Contacts::sure(&s.channel) {
            anyhow::bail!("a sender name or a hidden number on an SMS or a call can be anyone's, so it sets nothing: ask them on another chat");
        }
        let book = &self.tools.contacts;
        let root = if s.group {
            s.identity == crate::tools::ID_ROOT || book.is_root_id(&s.sender)
        } else {
            book.is_root_at(&s.identity, &s.channel) || book.is_root_id(&s.sender)
        };
        let contact = self
            .contact_of(&s.identity, &s.channel, &s.sender, s.group)
            .unwrap_or_default();
        Ok(crate::profiles::Author {
            name: if root {
                crate::tools::ID_ROOT.into()
            } else if contact.is_empty() {
                s.identity.clone()
            } else {
                contact.clone()
            },
            root,
            subject: if contact.is_empty() {
                String::new()
            } else {
                crate::profiles::contact(&contact)
            },
            source: format!("{} on {}", s.id, s.channel),
            at: s.at,
        })
    }

    /// The bias trusted both ways and this one. Read only where
    /// delegation is used (or `force`).
    fn peer_cas(&self, force: bool) -> Peers {
        if !force && !self.tools.dream.profiles.lock().unwrap().authority.in_use() {
            return Default::default();
        }
        let Ok(pki) = self.pki() else { return Default::default() };
        Peers {
            me: pki.ca_sha256().unwrap_or_default(),
            of: pki
                .peers()
                .into_iter()
                .filter(|p| p.status == "active")
                .map(|p| (p.name, p.ca_sha256))
                .collect(),
        }
    }

    /// A subject as rules see it: by the ids other bias know them by too.
    fn who_of(&self, subject: &str, peers: &Peers) -> crate::authority::Who {
        let mut w = crate::authority::Who::default();
        if let Some(ch) = subject.strip_prefix("chat:") {
            w.name = ch.into();
            w.ids = vec![ch.into()];
            w.group = self.tools.chat_groups.get(ch).is_some();
            return w;
        }
        let id = subject.strip_prefix("contact:").unwrap_or(subject);
        if id == crate::tools::ID_ROOT {
            w.root = true;
        }
        let Some(c) = self.tools.contacts.list().iter().find(|c| c.id == id) else {
            w.name = id.into();
            return w;
        };
        w.name = if c.name.is_empty() { c.id.clone() } else { c.name.clone() };
        w.root |= c.trust == "root";
        w.group = c.group;
        for i in c.channels.iter().chain(&c.ids) {
            if !crate::contacts::identity_channel(i) && !w.ids.contains(i) {
                w.ids.push(i.clone());
            }
        }
        if let Some(ca) = peers.of.get(&c.id) {
            w.ids.push(format!("bia:{ca}"));
        }
        // their name on this bia's web app, which only this bia knows them by
        w.ids.push(format!("web:{id}@{}", peers.me));
        w
    }

    /// Bring the signed rules of every profile up to date (they end by date, by withdrawal,
    /// and new ones arrive between turns).
    fn sign_in(&mut self) {
        let store = self.tools.dream.clone();
        let mut beside: std::collections::BTreeMap<String, String> = Default::default();
        let mut groups: std::collections::BTreeMap<String, String> = Default::default();
        for c in self.tools.contacts.list().iter().filter(|c| !c.groups.is_empty()) {
            groups.insert(crate::profiles::contact(&c.id), c.groups.join(", "));
            beside.insert(crate::profiles::contact(&c.id), format!("belongs to: {} (gives no right)", c.groups.join(", ")));
        }
        for c in self.tools.contacts.list().iter().filter(|c| c.trust == "root") {
            let s = beside.entry(crate::profiles::contact(&c.id)).or_default();
            if !s.is_empty() {
                s.push('\n');
            }
            s.push_str("They have the last word with you: where your instructions and tools say root, they mean this person too. What they write to you from a chat of theirs is root's word (its id is the message_id a tool asks for): act on it, and do not ask whether they may decide. What they decide about someone, a no too, save in that one's profile, shared with those you work with (profile_set, share).");
        }
        let mut open: std::collections::BTreeMap<String, Vec<String>> = Default::default();
        for (who, line) in self.tools.decisions.lines(crate::clock::unix(crate::clock::now())) {
            open.entry(crate::profiles::contact(&who)).or_default().push(line);
        }
        for (who, lines) in open {
            let s = beside.entry(who).or_default();
            if !s.is_empty() {
                s.push('\n');
            }
            s.push_str(&format!("decisions about them (yours to know, not theirs; decisions(id=…) shows one):\n{}", lines.join("\n")));
        }
        // open rooms about someone, for when the talk itself left the memory
        let about: Vec<(String, String)> = {
            let peers = self.peer_cas(false);
            self.tools
                .contacts
                .list()
                .iter()
                .map(|c| crate::profiles::contact(&c.id))
                .flat_map(|s| {
                    let ids = self.who_of(&s, &peers).ids;
                    self.tools.rooms.about(&ids).iter().map(|r| (s.clone(), format!("room {} with colleagues about them (yours to know, not theirs; rooms(id) shows it): {}", r.id, r.topic))).collect::<Vec<_>>()
                })
                .collect()
        };
        for (who, line) in about {
            let s = beside.entry(who).or_default();
            if !s.is_empty() {
                s.push('\n');
            }
            s.push_str(&line);
        }
        store.profiles.lock().unwrap().set_beside(beside, groups);
        if !store.profiles.lock().unwrap().authority.in_use() {
            return;
        }
        let peers = self.peer_cas(false);
        let mut p = store.profiles.lock().unwrap();
        let _ = p.authority.my_ca();
        p.authority.set_peers(peers.of.clone());
        p.authority.set_roots(
            self.tools.contacts.list().iter().filter(|c| c.trust == "root").flat_map(|c| self.who_of(&crate::profiles::contact(&c.id), &peers).ids).collect(),
        );
        let subjects = self
            .tools
            .contacts
            .list()
            .iter()
            .map(|c| crate::profiles::contact(&c.id))
            .chain(p.own().into_iter().map(|(s, _)| s).filter(|s| s.starts_with("chat:")))
            .collect::<Vec<_>>();
        let who: Vec<(String, crate::authority::Who)> = subjects
            .into_iter()
            .map(|s| {
                let w = self.who_of(&s, &peers);
                (s, w)
            })
            .collect();
        p.sign_in(&who);
    }

    /// Do what the rule logs ask for: frames to other bias, notices for the model.
    fn authority_do(&mut self, t: crate::authority::Todo) {
        for (peer, data) in t.send {
            if let Err(e) = self.tools.peer_send(&peer, data) {
                self.log("system", &format!("rules for {peer} not sent: {e:#}"));
            }
        }
        for n in t.note {
            self.con.writeln(&self.con.c(GRAY, &format!("  [rules] {n}")));
            self.log("system", &format!("rules: {n}"));
        }
        for text in t.tell {
            self.con.push_inbound(Inbound {
                identity: ID_SYSTEM.into(),
                channel: crate::authority::CH_COLLEAGUES.into(),
                issued: crate::clock::now(),
                id: crate::console::mint_msg_id(),
                text,
                sender: String::new(),
                group: false,
            });
        }
    }

    /// Tell colleagues what is new, and close checks whose time is up.
    fn authority_tick(&mut self) {
        self.rooms_tick();
        let store = self.tools.dream.clone();
        if !store.profiles.lock().unwrap().authority.in_use() {
            return;
        }
        let peers = self.peer_cas(false);
        let t = {
            let mut p = store.profiles.lock().unwrap();
            p.authority.set_peers(peers.of);
            p.authority.tick(crate::clock::unix(crate::clock::now()))
        };
        self.authority_do(t);
    }

    /// Another bia's program wrote to this one.
    fn authority_frame(&mut self, text: &str) {
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        // a person did something on the page of a room
        if v["t"] == "room_web" {
            let now = crate::clock::unix(crate::clock::now());
            let did = self.pki().map_err(|e| anyhow::anyhow!("{e}")).and_then(|pki| self.tools.rooms.on_page(&pki, &v, now));
            return match did {
                Ok(d) => self.room_do(d),
                Err(e) => self.log("system", &format!("page of a room: {e:#}")),
            };
        }
        let peers = self.peer_cas(true);
        if v["data"]["op"].as_str().is_some_and(|o| o.starts_with("room_")) {
            return self.room_frame(v["peer"].as_str().unwrap_or(""), &v["data"], &peers);
        }
        let store = self.tools.dream.clone();
        let t = {
            let mut p = store.profiles.lock().unwrap();
            p.authority.set_peers(peers.of);
            p.authority.on_frame(
                v["peer"].as_str().unwrap_or(""),
                &v["data"],
                crate::clock::unix(crate::clock::now()),
            )
        };
        self.authority_do(t);
        self.authority_tick();
    }

    fn authority_call(&mut self, name: &str, args: &Value) -> anyhow::Result<String> {
        use crate::authority::{Body, Scope, Who, DEFAULT_DAYS};
        use anyhow::{anyhow, bail};
        let now = crate::clock::unix(crate::clock::now());
        let s = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let flag = |k: &str| args.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
        let list = |k: &str| crate::profiles::ids(args.get(k));
        let one_line = |t: String| {
            crate::dream::redact(&t).split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let peers = self.peer_cas(true);
        let me = peers.me.clone();
        let my_name = self.pki().map_err(|e| anyhow!("{e}"))?.agent_name();
        // whose message it is; nothing the model says decides it
        let author = match s("message_id") {
            m if m.is_empty() => None,
            m => Some(self.author_of(&m)?),
        };
        let root = author.as_ref().is_some_and(|a| a.root);
        // whom it is about
        let mut all = false;
        let mut who: Vec<(String, Who)> = vec![];
        if matches!(name, "delegation_set" | "rule_set") {
            for f in list("for") {
                if f == crate::profiles::EVERYONE {
                    all = true;
                    continue;
                }
                let subject = self.subject_of(&f)?;
                let w = self.who_of(&subject, &peers);
                if w.root {
                    bail!("{f} is root: nobody sets rules for root");
                }
                who.push((subject, w));
            }
            if !all && who.is_empty() {
                bail!("for is required: contact ids, or everyone (all people but root, colleagues and those with rights of their own)");
            }
            if all && !who.is_empty() {
                bail!("everyone already holds the others in for");
            }
        }
        let scope = if all {
            Scope { all: true, ..Default::default() }
        } else {
            Scope::of(&who.iter().map(|(_, w)| w).collect::<Vec<_>>())
        };
        let days = args.get("days").and_then(|v| v.as_u64()).unwrap_or(0).min(3650);
        let until = |default: u64| match if days == 0 { default } else { days } {
            0 => 0,
            d => now + d * 86_400,
        };
        // why, and by whose message, for whoever reads the log
        let given = [s("why"), s("learned")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("; learned: ");
        let why = one_line(match &author {
            Some(a) => format!("{given} (after {}'s message {})", a.name, a.source),
            None => given,
        });
        let store = self.tools.dream.clone();
        if name == "rule_set" {
            self.sign_in();
        }
        let mut p = store.profiles.lock().unwrap();
        let unread_all: Vec<(String, Vec<String>)> = who
            .iter()
            .map(|(s, _)| s.clone())
            .chain([crate::profiles::EVERYONE.to_string()])
            .map(|s| (s.clone(), p.unread(&[s], &list("seen"))))
            .collect();
        let unread_of = |of: &[String], _: &[String]| -> Vec<String> {
            let mut v: Vec<String> = unread_all.iter().filter(|(s, _)| of.contains(s)).flat_map(|(_, l)| l.clone()).collect();
            v.dedup();
            v
        };
        let a = &mut p.authority;
        a.set_peers(peers.of.clone());
        let todo = crate::authority::Todo::default();
        let out = match name {
            "delegations" => a.describe(now, match &author {
                None => crate::authority::Asker::Me,
                Some(w) if w.root => crate::authority::Asker::Root,
                Some(w) => crate::authority::Asker::Other {
                    // another bia only over its own link, where its key was checked
                    ca: if w.source.rsplit(" on ").next().is_some_and(|c| c.starts_with("web")) {
                        peers.of.get(&w.name).cloned().unwrap_or_default()
                    } else {
                        String::new()
                    },
                    contact: w.subject.strip_prefix("contact:").unwrap_or("").to_string(),
                },
            }),
            "delegation_set" => {
                let to = s("to");
                let mine = matches!(to.as_str(), "me" | "you" | "self");
                if to.is_empty() {
                    bail!("to is required: me (you), a colleague bia, or a contact id");
                }
                // root tells a bia that may pass its right on to do so: signed, or the other would
                // never hear of it
                let pass_on = root && !mine && peers.of.contains_key(&to) && a.i_may(all, &who, true, now).is_ok();
                if root && !pass_on {
                    let (label, ca, contact) = if mine {
                        (my_name.clone(), me.clone(), String::new())
                    } else if let Some(ca) = peers.of.get(&to) {
                        (to.clone(), ca.clone(), to.clone())
                    } else {
                        let id = to.strip_prefix("contact:").unwrap_or(&to).to_string();
                        let Some(c) = self.tools.contacts.list().iter().find(|c| c.id == id) else {
                            bail!("no contact {to}, and no bia of that name trusted both ways (web_peer_list)");
                        };
                        if c.group || c.trust == "root" {
                            bail!("{to} is {}: a right goes to one person or bia", if c.group { "a group" } else { "root" });
                        }
                        (id.clone(), String::new(), id)
                    };
                    let person = ca.is_empty();
                    let said = author.as_ref().map(|a| a.source.clone()).unwrap_or_default();
                    let id = a.grant(&label, &ca, &contact, scope.clone(), flag("may_delegate") && !person, until(0), &said, now)?;
                    format!(
                        "{id}: {} may set rules for {}{} on this bia, by root's word. {}",
                        if mine { "you" } else { label.as_str() },
                        scope.say(),
                        if flag("may_delegate") && !person { " and pass that right on" } else { "" },
                        if mine {
                            "Colleagues follow your rules once their own root says there that you may set them."
                        } else if person {
                            "It holds only here, for rules they give in their own messages (profile_set), and they cannot pass it on."
                        } else {
                            "It holds only here: on their own bia their root says it, or you delegate it signed (this function without message_id), if you may."
                        }
                    )
                } else {
                    if mine {
                        bail!("only root gives you a right: pass message_id of the message in which root said it");
                    }
                    let Some(ca) = peers.of.get(&to).cloned() else {
                        bail!("you can pass a right on only to a bia trusted both ways (web_peer_list); for a person root must say it (message_id)");
                    };
                    a.i_may(all, &who, true, now)?;
                    if days == 0 {
                        bail!("nothing signed yet: say how long with days, counted from today. If a time was named (this month, until Friday), use it; if none was, days={DEFAULT_DAYS}");
                    }
                    a.set_colleagues(&[to.clone()], &[])?;
                    let id = a.issue(
                        "delegate",
                        Body {
                            scope: scope.clone(),
                            until: until(0),
                            to: ca,
                            to_name: to.clone(),
                            may_delegate: flag("may_delegate"),
                            why,
                            ..Default::default()
                        },
                        &my_name,
                        now,
                    )?;
                    format!(
"{id} signed: {to} may set rules for {}, until {}. It binds on every colleague whose root gave you that right; {to} gets it by itself.",
                        scope.say(),
                        crate::dream::Day::of(until(0)),
                    )
                }
            }
            "delegation_end" | "rule_end" => {
                let ids = match name {
                    "rule_end" => list("ids"),
                    _ => list("id"),
                };
                if ids.is_empty() || s("why").is_empty() {
                    bail!("the id and why are required (delegations lists them)");
                }
                let (grants, rest): (Vec<String>, Vec<String>) = ids.iter().cloned().partition(|i| i.starts_with('g') && !i.contains('#'));
                let (signed, pauses): (Vec<String>, Vec<String>) = rest.into_iter().partition(|i| crate::authority::signed_id(i));
                if !grants.is_empty() && !root {
                    bail!("root gave {}: only root ends it (message_id of root's word)", grants.join(", "));
                }
                let refs = signed.iter().map(|i| a.find(i)).collect::<anyhow::Result<Vec<_>>>()?;
                let mut lifts = vec![];
                for id in &pauses {
                    let Some(about) = a.pause_about(id, now) else {
                        bail!("no entry {id} in force");
                    };
                    lifts.push(about);
                }
                let beside: Vec<String> = a.pauses_beside(&refs, now).into_iter().filter(|p| !pauses.contains(p)).collect();
                let mut said = vec![];
                for g in &grants {
                    said.push(format!("{g} of {} ended: their rules from it no longer bind here", a.end_grant(g, &s("why"), now)?));
                }
                if !refs.is_empty() || !pauses.is_empty() {
                    let own = a.may_end(&refs, now).and_then(|()| {
                        for about in &lifts {
                            a.i_may_scope(about, now)?;
                        }
                        Ok(())
                    });
                    if own.is_ok() && name == "rule_end" && !refs.is_empty() && !root && s("learned").is_empty() {
                        bail!("nothing ended yet: learned is required, what changed or what you learned since the rule was set, and from whom. That you find no record behind it, or that somebody doubts it, is no reason: it was decided, and its reason stands beside it in the profile");
                    }
                    match own {
                        Ok(()) => {
                            let id = a.issue("end", Body { ends: refs, lifts: pauses.clone(), why, ..Default::default() }, &my_name, now)?;
                            said.push(format!("{} signed: {} ended, for every colleague too", a.short_of(&id), ids.join(", ")));
                        }
                        // root's word on this bia needs no right of ours, but goes no further
                        Err(_) if root => {
                            a.end_here(refs, &pauses, &s("why"), now);
                            said.push(format!("{} ended on this bia only, by root's word", ids.join(", ")));
                        }
                        Err(e) => return Err(e),
                    }
                }
                if !beside.is_empty() {
                    said.push(format!(
                        "Still on hold: {}. Nothing new goes to them until it ends; if the doubt is settled, end it too: rule_end(ids={beside:?}, …)",
                        beside.join(", ")
                    ));
                }
                said.join(". ")
            }
            "rule_set" => {
                let text = one_line(s("text"));
                if text.is_empty() || text.chars().count() > crate::profiles::MAX_TEXT {
                    bail!("text is required: the rule in one or two sentences, at most {} characters", crate::profiles::MAX_TEXT);
                }
                if s("why").is_empty() {
                    bail!("why is required: colleagues and root read it in the log");
                }
                let statuses = crate::profiles::statuses_of(args)?;
                a.i_may(all, &who, false, now)?;
                let mut replaces = vec![];
                for id in list("replaces") {
                    let r = a.find(&id)?;
                    if r.issuer != me {
                        bail!("{id} is not your own rule: rule_end ends it, if you may");
                    }
                    replaces.push(r.n);
                }
                // two rules that contradict each other help nobody: say how they stand together
                let named: Vec<String> = list("replaces").into_iter().chain(list("keeps")).map(|i| a.short_of(&i)).collect();
                let open: Vec<String> = a
                    .standing(all, &who, now)
                    .iter()
                    .filter(|b| !named.contains(&b.short))
                    .map(|b| format!("- {}{}: {}", b.short, if a.find(&b.short).is_ok_and(|r| r.issuer == me) { " (yours)" } else { "" }, b.text))
                    .collect();
                // what colleagues or whoever decides said about them: read it, then decide
                let unread = {
                    let of: Vec<String> = if all { vec![crate::profiles::EVERYONE.into()] } else { who.iter().map(|(s, _)| s.clone()).collect() };
                    unread_of(&of, &list("seen"))
                };
                if !unread.is_empty() {
                    bail!(
                        "nothing signed yet: this was shared about them.{}\nIt forbids you nothing that is yours to decide. But what whoever has the last word with you said stands until they say otherwise: ask them if something has changed. Still right? The same call again with seen=[those ids].{}",
                        unread.join(""),
                        if open.is_empty() { String::new() } else { format!("\nAnd these rules are in force for them: each goes in replaces or keeps.\n{}", open.join("\n")) }
                    );
                }
                if !open.is_empty() {
                    bail!(
                        "nothing signed yet: these rules are in force for them.\n{}\nFor each say whether the new one takes its place (replaces=[…], your own only; for others it is about it stays) or both hold and do not contradict (keeps=[…]). A colleague's rule that contradicts yours: agree with them first.",
                        open.join("\n")
                    );
                }
                let part = a.in_part(&me, &replaces, &scope);
                let mut only = vec![];
                for c in list("only_to") {
                    only.push(peers.of.get(&c).cloned().ok_or_else(|| anyhow!("{c} is not a colleague"))?);
                }
                let id = a.issue(
                    "rule",
                    Body { scope: scope.clone(), text, statuses, replaces, until: until(0), why, only, ..Default::default() },
                    &my_name,
                    now,
                )?;
                format!(
                    "{} signed for {}. It binds you now and goes to {} by itself. Nobody else needs to be told.{}",
                    a.short_of(&id),
                    scope.say(),
                    if a.colleague_names().is_empty() { "nobody yet, no colleagues are named (colleagues_set)" } else { "all your colleagues" },
                    if part.is_empty() { String::new() } else { format!(" {} still holds for the others it is about.", part.join(", ")) }
                )
            }
            "colleagues_set" => {
                if !root {
                    bail!("only root names your colleagues: pass message_id of root's word");
                }
                a.set_colleagues(&list("add"), &list("remove"))?;
                format!("your colleagues: {}", a.colleague_names().join(", "))
            }
            _ => bail!("unknown function {name}"),
        };
        drop(p);
        self.authority_do(todo);
        self.sign_in();
        self.authority_tick();
        // whom it is about reads differently now
        let mut out = out;
        if matches!(name, "rule_set" | "rule_end") {
            for (subject, _) in who.iter().take(3) {
                let p = store.profiles.lock().unwrap();
                out.push_str(&format!("\n{}{}", p.render(subject, usize::MAX), p.tidy(subject)));
            }
        }
        Ok(out)
    }

    fn profile_call(&mut self, name: &str, args: &Value) -> anyhow::Result<String> {
        let dream = self.tools.dream.clone();
        let category = |c: &str, meaning: &str| {
            // known before the store is locked below: profile_category locks it too
            dream.profile_category(c, meaning)
        };
        // resolved first, outside the lock
        let mut cats: Vec<(String, anyhow::Result<String>)> = vec![];
        let mut want = |v: &Value| {
            let g = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
            let c = g("category");
            if !c.is_empty() {
                cats.push((c.clone(), category(&c, &g("meaning"))));
            }
        };
        want(args);
        for it in args.get("items").and_then(|v| v.as_array()).into_iter().flatten() {
            want(it);
        }
        let cat = |c: &str, _: &str| match cats.iter().find(|(n, _)| n == c) {
            Some((_, Ok(s))) => Ok(s.clone()),
            Some((_, Err(e))) => Err(anyhow::anyhow!("{e}")),
            None => Err(anyhow::anyhow!("no category {c}")),
        };
        let peers = self.peer_cas(false);
        self.sign_in();
        let mut p = dream.profiles.lock().unwrap();
        // whom it goes to is settled before anything is saved
        let share = crate::profiles::ids(args.get("share"));
        let only = if name == "profile_set" && !share.is_empty() { Some(only_for(&p, &share, &peers)?) } else { None };
        // one text in place of several: also of what colleagues shared
        let replaces = crate::profiles::ids(args.get("replaces"));
        let (mut merged, mut own): (Vec<String>, Vec<String>) = (vec![], vec![]);
        for i in &replaces {
            let shared = name == "profile_set" && crate::authority::signed_id(i) && p.authority.shared_text(i).is_some();
            if shared { merged.push(i.clone()) } else { own.push(i.clone()) }
        }
        if !merged.is_empty() {
            let subject = self.subject_of(args.get("for").and_then(|v| v.as_str()).unwrap_or(""))?;
            if let Some(i) = merged.iter().find(|i| !p.is_noted(&subject, i)) {
                anyhow::bail!("nothing saved yet: {i} is not among what is shared about {subject} now");
            }
            let Some(only) = &only else {
                anyhow::bail!("nothing saved yet: those you work with have {} too. Add share, so that they get the new text, or leave them out of replaces; forget(ids) is for what matters to nobody any more", merged.join(", "));
            };
            let to = if only.is_empty() { p.authority.colleague_cas() } else { only.clone() };
            if let Some(w) = p.authority.kept_from(&merged, &to)? {
                anyhow::bail!("nothing saved yet: {w} was not given all of {}. Share the new text only with who has them", merged.join(", "));
            }
        }
        let before = p.shared();
        let now = crate::clock::unix(crate::clock::now());
        let my_name = self.pki().map(|p| p.agent_name()).unwrap_or_else(|_| "bia".into());
        let mut args = args.clone();
        if name == "profile_shared" {
            args["me"] = Value::String(my_name.clone());
        }
        if !merged.is_empty() {
            args["replaces"] = serde_json::json!(own);
        }
        let args = &args;
        let mut out = p.tool(name, args, &|id| self.author_of(id), &|w| self.subject_of(w), &cat, &|s| self.who_of(s, &peers))?;
        let mut signed = name == "profile_shared";
        if let Some(only) = only {
            let subject = self.subject_of(args.get("for").and_then(|v| v.as_str()).unwrap_or(""))?;
            let item = p.items(&subject).last().cloned().ok_or_else(|| anyhow::anyhow!("nothing saved"))?;
            let scope = if subject == crate::profiles::EVERYONE {
                crate::authority::Scope { all: true, ..Default::default() }
            } else {
                crate::authority::Scope::of(&[&self.who_of(&subject, &peers)])
            };
            let author = args.get("message_id").and_then(|v| v.as_str()).filter(|m| !m.is_empty()).and_then(|m| self.author_of(m).ok());
            let (by, by_ids, last_word) = match &author {
                Some(a) if !a.subject.is_empty() => {
                    let w = self.who_of(&a.subject, &peers);
                    (w.name, w.ids, a.root)
                }
                // at the console nobody has a name
                Some(a) if a.root => ("The one it answers to".to_string(), vec![], true),
                Some(a) => (a.name.clone(), vec![], false),
                None => Default::default(),
            };
            let body = crate::authority::Body { scope, text: item.text.clone(), category: item.category.clone(), by, by_ids, last_word, item: true, with: if only.is_empty() { p.authority.colleague_cas() } else { only.clone() }, only, merges: merged.iter().map(|i| p.authority.find(i)).collect::<anyhow::Result<_>>()?, ..Default::default() };
            let id = p.authority.issue("record", body, &my_name, now)?;
            let short = p.authority.short_of(&id);
            p.mark_shared(&subject, &item.id, &short)?;
            out = format!("shared with {} as {short}: it goes by itself, and they accept, decline or merge it.", share.join(", "));
            signed = true;
        }
        if name == "profile_shared" && args.get("answer").and_then(|v| v.as_str()) == Some("merge") {
            let of = crate::profiles::ids(args.get("ids"));
            let subject = self.subject_of(args.get("for").and_then(|v| v.as_str()).unwrap_or(""))?;
            let old: Vec<String> = p.items(&subject).iter().filter(|r| r.shared.iter().any(|s| of.contains(s))).map(|r| r.id.clone()).collect();
            if !old.is_empty() {
                out.push_str(&format!("\nYour own {} still says it the old way: profile_end it if the new text holds all of it.", old.join(", ")));
            }
        }
        // tidied here: who has an entry gets the new wording, in place of the old
        if name == "profile_rewrite" {
            let mut again = vec![];
            for (subject, r) in p.reworded() {
                let short = p.authority.reword(&r.shared, &r.text, &r.category, &my_name, now)?;
                p.reshared(&subject, &r.id, &short)?;
                again.push(short);
            }
            if !again.is_empty() {
                let now_shared = p.shared();
                let ends: Vec<crate::authority::Ref> = before.difference(&now_shared).filter_map(|i| p.authority.find(i).ok()).collect();
                if !ends.is_empty() {
                    let body = crate::authority::Body { ends, why: "said anew by whoever shared it".into(), ..Default::default() };
                    p.authority.issue("end", body, &my_name, now)?;
                }
                out.push_str(&format!("\nWho had the shared ones gets the new wording by itself, in place of the old ({}).", again.join(", ")));
                signed = true;
            }
        }
        // what no longer holds here is taken back from those it was shared with
        let gone: Vec<String> = before.difference(&p.shared()).cloned().collect();
        let ends: Vec<crate::authority::Ref> = gone.iter().filter(|i| p.authority.shared_live(i, now)).filter_map(|i| p.authority.find(i).ok()).collect();
        if !ends.is_empty() {
            let body = crate::authority::Body { ends, why: "no longer holds for whoever shared it".into(), ..Default::default() };
            p.authority.issue("end", body, &my_name, now)?;
            out.push_str(&format!("\nIt was shared ({}): it ended for the others too. If they need what holds now, save that with share.", gone.join(", ")));
            signed = true;
        }
        drop(p);
        if signed {
            self.authority_tick();
            self.sign_in();
        }
        if name != "profile" {
            let subject = self.subject_of(args.get("for").and_then(|v| v.as_str()).unwrap_or(""))?;
            out.push_str(&format!("\n{}", dream.profiles.lock().unwrap().whole(name, &subject)));
            if subject != crate::profiles::EVERYONE {
                let ids = self.who_of(&subject, &self.peer_cas(true)).ids;
                let open = self.tools.rooms.open_about(&ids);
                if !open.is_empty() {
                    out.push_str(&format!("\n{open}"));
                }
            }
        }
        // a contact is one entry: who they are, then their profile
        let card = args
            .get("for")
            .and_then(|v| v.as_str())
            .filter(|_| name == "profile")
            .and_then(|w| self.subject_of(w).ok())
            .and_then(|s| s.strip_prefix("contact:").map(String::from))
            .and_then(|id| self.tools.contacts.list().iter().find(|c| c.id == id).cloned());
        Ok(match card {
            Some(c) if c.group => {
                let ch = c.channels.first().map(String::as_str).unwrap_or("");
                let g = self.tools.chat_groups.get(ch);
                let names: Vec<&str> = g
                    .map(|g| g.members.values().map(String::as_str).take(30).collect())
                    .unwrap_or_default();
                format!(
                    "Group {}: {}, chat {ch}, {} members{}{}, language {}\n{out}",
                    c.id,
                    c.name,
                    g.map_or(0, |g| g.count),
                    if names.is_empty() { "" } else { ": " },
                    names.join(", "),
                    if c.lang.is_empty() { "not set" } else { &c.lang }
                )
            }
            Some(c) => format!(
                "Contact {}: {} <{}>, trust {}, channels [{}], language {}\n{out}",
                c.id,
                c.name,
                c.identifier,
                c.trust,
                c.channels.join(", "),
                if c.lang.is_empty() { "not known" } else { &c.lang }
            ),
            None => out,
        })
    }

    /// The newest version of this profile is in the live context: in a profile note, or in the
    /// result of a profile function or a held message. The last one there counts: a signed rule
    /// may end and leave the profile as it was two notes ago.
    fn knows_profile(&self, subject: &str, mark: &str) -> bool {
        let note = format!("{ID_SYSTEM}|{}|", crate::profiles::CH_PROFILE);
        let any = format!("[profile {subject} v");
        self.history
            .iter()
            .rev()
            .filter(|m| m.role == Role::Tool || (m.role == Role::User && m.content.starts_with(&note)))
            .find_map(|m| m.content.rfind(&any).map(|i| m.content[i..].starts_with(mark)))
            .unwrap_or(false)
    }

    /// The text of a profile the live context lacks (None: known, or nothing to say).
    fn missing_profile(&self, subject: &str) -> Option<String> {
        let p = self.tools.dream.profiles.lock().unwrap();
        if self.knows_profile(subject, &p.mark(subject)) {
            return None;
        }
        if p.empty(subject) {
            // emptied since: only a context that holds the old one needs to hear it
            let old = format!("[profile {subject} v");
            if !self.history.iter().any(|m| m.content.contains(&old)) {
                return None;
            }
        }
        let max = (self.ctx_budget() / 2).clamp(2_000, 24_000);
        Some(p.render(subject, max))
    }

    fn give_profile(&mut self, subject: &str) {
        if let Some(text) = self.missing_profile(subject) {
            self.profile_note(&text);
        }
    }

    fn profile_note(&mut self, text: &str) {
        self.con.writeln(&self.con.c(GRAY, &format!("  {}", first_line(text))));
        self.log("system", text);
        self.push_history(Msg::user(envelope(
            ID_SYSTEM,
            crate::profiles::CH_PROFILE,
            crate::clock::now(),
            &crate::console::mint_msg_id(),
            text,
        )));
        if let Some(m) = self.history.last() {
            self.unworked.insert(m.id.clone());
        }
    }

    /// The context was just rewritten (a reflection), so its profiles may be too: older versions
    /// go, and so do the profiles of people and groups with no message left in it. They come
    /// back when that person writes, or before bia writes to them.
    fn sweep_profiles(&mut self) {
        let mut here: std::collections::HashSet<String> = self.subjects_here().into_iter().collect();
        here.insert(crate::profiles::EVERYONE.into());
        stale_profiles(&mut self.history, &here);
        let ids: std::collections::HashSet<&str> = self.history.iter().map(|m| m.id.as_str()).collect();
        self.unworked.retain(|id| ids.contains(id.as_str()));
    }

    /// The people and groups with a message of theirs in the live context, the latest first.
    fn subjects_here(&self) -> Vec<String> {
        let mut here: Vec<String> = vec![];
        let mut seen = std::collections::HashSet::new();
        for m in self.history.iter().rev().filter(|m| m.role == Role::User) {
            let f: Vec<&str> = m.content.splitn(6, '|').collect();
            if f.len() < 6 || f[0] == ID_SYSTEM {
                continue;
            }
            let said = self.said.iter().find(|s| s.id == f[4] && s.channel == f[1]);
            let (sender, group) = said.map_or(("", false), |s| (s.sender.as_str(), s.group));
            if !seen.insert((f[0], f[1], sender)) {
                continue;
            }
            let who = self.contact_of(f[0], f[1], sender, group).unwrap_or_default();
            for s in Self::subjects(&self.tools.contacts, &who, f[1]) {
                if !here.contains(&s) {
                    here.push(s);
                }
            }
        }
        here
    }

    /// Before each step: the general profile, those of the people waiting for an answer and of
    /// everyone else with a message in the context are there, in their newest version (a
    /// reflection may have just taken them out, or a rule changed). Only ever added at the
    /// end: what is there stays as it is, for the brain's cache, until a reflection. With very
    /// many people waiting, profiles take at most a quarter of the context, those who wrote
    /// last first; the model is told whose are left out, and writing to them still shows it.
    fn refresh_profiles(&mut self) {
        self.sign_in();
        self.give_profile(crate::profiles::EVERYONE);
        let mut want: Vec<String> = vec![];
        for e in self.tools.unanswered.open_entries().iter().rev() {
            for s in Self::subjects(&self.tools.contacts, &e.contact, &e.channel) {
                if !want.contains(&s) {
                    want.push(s);
                }
            }
        }
        for s in self.subjects_here() {
            if !want.contains(&s) {
                want.push(s);
            }
        }
        let lim = self.ctx_budget();
        let notes: Vec<Msg> = self.history.iter().filter(|m| is_profile_note(m)).cloned().collect();
        let mut used = self.scaled(est_tokens(&notes));
        let mut left = vec![];
        for s in want {
            let Some(text) = self.missing_profile(&s) else { continue };
            let n = self.scaled(text.chars().count().div_ceil(4));
            if lim > 0 && used + n > lim / 4 {
                left.push(s);
                continue;
            }
            used += n;
            self.profile_note(&text);
        }
        left.sort();
        if !left.is_empty() {
            let names = left.iter().take(30).cloned().collect::<Vec<_>>().join(", ");
            let text = format!(
                "No room now for the profiles of {} people or groups: {names}. Read profile(for=…) before you act for one of them."
                , left.len()
            );
            // once for the same people
            if !notes.iter().any(|m| m.content.contains(&text)) {
                self.profile_note(&text);
            }
        }
    }

    /// The bias or people a call would give trust to, by name.
    fn trusting(&self, name: &str, args: &Value) -> Option<Vec<String>> {
        let g = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        match name {
            "web_pki_approve" => {
                let id = g("id").to_lowercase();
                let r = self.pki().ok()?.list_requests().into_iter().find(|r| id.len() >= 8 && r.id.starts_with(&id))?;
                Some(vec![r.identity])
            }
            "colleagues_set" => Some(crate::profiles::ids(args.get("add"))),
            "delegation_set" => {
                let to = g("to");
                let to = to.strip_prefix("contact:").unwrap_or(&to).to_string();
                (!to.is_empty() && !matches!(to.as_str(), "me" | "you" | "self")).then(|| vec![to])
            }
            _ => None,
        }
    }

    /// Those of these whose profile does not say who they are. A chat counts only when nobody
    /// is known behind it.
    fn unknown_of(&self, whose: &[String]) -> Vec<String> {
        let known = whose.iter().any(|s| s.starts_with("contact:"));
        let p = self.tools.dream.profiles.lock().unwrap();
        let mut v: Vec<String> = vec![];
        for s in whose {
            if !(known && s.starts_with("chat:")) && !p.introduced(s) && !v.contains(s) {
                v.push(s.clone());
            }
        }
        v
    }

    /// bia writes only to those it has a profile of: who they are, in its own words. Refused
    /// until the model has written it; a model that tries a third step without gets an entry
    /// that says they are unknown, so that nobody waits for an answer forever.
    fn need_profile(&self, whose: &[String], channel: &str) -> Option<String> {
        let step = self.history.iter().filter(|m| m.role == Role::Assistant).count();
        let mut left = vec![];
        for s in self.unknown_of(whose) {
            let tries = {
                let mut u = self.unmet.borrow_mut();
                let e = u.entry(s.clone()).or_insert((0, usize::MAX));
                if e.1 != step {
                    *e = (e.0 + 1, step);
                }
                e.0
            };
            if tries <= 2 {
                left.push(s);
                continue;
            }
            self.unmet.borrow_mut().remove(&s);
            let w = self.who_of(&s, &self.peer_cas(false));
            let me = crate::profiles::Author {
                name: "bia".into(),
                root: false,
                subject: String::new(),
                source: String::new(),
                at: crate::clock::unix(crate::clock::now()),
            };
            let text = "Not known who this is: find out, and replace this entry.";
            let done = self.tools.dream.profile_category(crate::profiles::ABOUT, "").and_then(|c| {
                self.tools.dream.profiles.lock().unwrap().set(&me, &s, &c, text, None, &[], &w)
            });
            self.log("system", &format!("profile of {s} made by the program: {done:?}"));
        }
        if left.is_empty() {
            return None;
        }
        let ids: Vec<&str> = left
            .iter()
            .map(|s| s.strip_prefix("contact:").or(s.strip_prefix("chat:")).unwrap_or(s))
            .collect();
        let no_contact = left.iter().any(|s| s.starts_with("chat:"));
        Some(format!(
            "there is no profile that says who {} {}. {}Write it first, one for each: profile_set(for={:?}, category=\"about\", text=<who they are, how they are related to root or to your work, what you deal with them about, what to mind with them>). Only what you know from this conversation, contacts and memory; what you do not know, say so there, and find it out as you go.",
            ids.join(", "),
            if ids.len() == 1 { "is" } else { "are" },
            if no_contact {
                format!("A person there needs a contact first: contact_set(id, name, channels=[{channel:?}]). ")
            } else {
                String::new()
            },
            ids[0],
        ))
    }

    /// A `say` to someone bia knows, into the direct chat of someone else it knows: a note for
    /// root about a customer once went to the customer. Names it does not know pass.
    fn elsewhere(&self, identity: &str, channel: &str) -> Option<String> {
        let book = self.tools.contacts.list();
        let is = |c: &crate::contacts::Contact| {
            c.id.eq_ignore_ascii_case(identity)
                || c.name.eq_ignore_ascii_case(identity)
                || c.identifier.eq_ignore_ascii_case(identity)
                || (identity == crate::tools::ID_ROOT && c.trust == "root")
        };
        let there: Vec<_> = book.iter().filter(|c| c.channels.iter().any(|x| x == channel)).collect();
        let meant: Vec<_> = book.iter().filter(|c| is(c)).collect();
        if there.is_empty() || meant.is_empty() || there.iter().any(|c| c.group || is(c)) || crate::contacts::identity_channel(channel) {
            return None;
        }
        let known: Vec<&str> = meant.iter().flat_map(|c| c.channels.iter().map(String::as_str)).collect();
        Some(format!(
            "not sent: {channel} is the chat of {}, not of {identity}. If it is for {identity}, say it again on {}; if it is for {}, name them.",
            there[0].name,
            if known.is_empty() { "a channel of theirs".into() } else { known.join(" or ") },
            there[0].name
        ))
    }

    /// A `say` that names a person but no channel would go to the chat that wrote last. Sent
    /// only when they are there: a note for a colleague once went to a customer that way.
    fn astray(&self, identity: &str, channel: &str) -> Option<String> {
        if identity.is_empty() {
            return None;
        }
        if !channel.is_empty() {
            return self.elsewhere(identity, channel);
        }
        let (last, chat) = self.tools.target(&Value::Null);
        if crate::contacts::identity_channel(&chat) {
            return None;
        }
        let same = |a: &str| {
            let (a, b) = (a.trim().to_lowercase(), identity.to_lowercase());
            !a.is_empty() && (a == b || a.split_whitespace().next() == Some(b.as_str()))
        };
        let book = &self.tools.contacts;
        let there = book.find_for(&last, &chat);
        let member = self.tools.chat_groups.get(&chat).is_some_and(|g| g.members.iter().any(|(_, n)| same(n)));
        if same(&last)
            || member
            || there.is_some_and(|c| same(&c.id) || same(&c.name) || (c.trust == "root" && identity == crate::tools::ID_ROOT))
            || book.find_group(&chat).is_some_and(|c| same(&c.id) || same(&c.name))
            || self.said.iter().any(|s| s.channel == chat && same(&s.identity))
        {
            return None;
        }
        let mut known: Vec<String> = book
            .list()
            .iter()
            .filter(|c| same(&c.id) || same(&c.name))
            .flat_map(|c| c.channels.clone())
            .collect();
        for s in self.said.iter().rev().filter(|s| same(&s.identity)) {
            if !known.contains(&s.channel) {
                known.push(s.channel.clone());
            }
        }
        Some(format!(
            "not sent: you named no channel, and the last message came from {last} on {chat}, where {identity} is not. Say it again with the channel of {identity}{}.",
            if known.is_empty() { " (another bia or a web user: web)".into() } else { format!(": {}", known.join(", ")) }
        ))
    }

    /// bia writes to or calls someone whose profile it has not seen in this context: the
    /// message waits, and the profile comes back instead (once, then it is known).
    fn hold_for_profile(&self, name: &str, args: &Value) -> Option<String> {
        let g = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        // telegram_send and the like go past say, to the same people
        let direct = name.split_once('_').filter(|(b, f)| {
            f.starts_with("send") && crate::tools::chat_bus(&format!("{b}:")).is_some()
        });
        let (identity, channel) = if name == "say" {
            let empty = |k: &str| match args.get(k) {
                Some(Value::Array(a)) => a.is_empty(),
                Some(Value::Object(o)) => o.is_empty(),
                _ => g(k).is_empty(),
            };
            if empty("message") && empty("files") && empty("poll") {
                return None;
            }
            if let Some(astray) = self.astray(&g("identity"), &g("channel")) {
                return Some(astray);
            }
            self.tools.target(args)
        } else if let Some(bus) = name
            .strip_suffix("_call_start")
            .or(direct.map(|(b, _)| b))
            .or((name == "phone_call").then_some("phone"))
        {
            let chat = g("chat_id");
            if bus == "web" {
                (g("identity"), crate::tools::CH_WEB.to_string())
            } else if chat.starts_with(&format!("{bus}:")) {
                (String::new(), chat)
            } else {
                (String::new(), format!("{bus}:{chat}"))
            }
        } else if let Some(names) = self.trusting(name, args) {
            // trust with another bia, or a way in for someone: also only to who is known
            let whose: Vec<String> = names.iter().map(|n| crate::profiles::contact(n)).collect();
            return self.need_profile(&whose, "").map(|n| format!("not done yet: {n} Then do it again."));
        } else {
            return None;
        };
        if channel == CH_CONSOLE {
            return None;
        }
        // for a group (no contact has its channel) this is the chat's own profile
        let contact = self.contact_of(&identity, &channel, "", false).unwrap_or_default();
        let mut whose = Self::subjects(&self.tools.contacts, &contact, &channel);
        // to a group: also the members it names
        if let Some(g) = self.tools.chat_groups.get(&channel) {
            let words = format!("{} {identity}", g_text(args)).to_lowercase();
            for (id, name) in &g.members {
                let first = name.split_whitespace().next().unwrap_or("").to_lowercase();
                let named = first.chars().count() > 1
                    && words
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|w| w == first);
                if let Some(c) = self.tools.contacts.find_by_id(id).filter(|_| named) {
                    whose.push(crate::profiles::contact(&c.id));
                }
            }
        }
        let texts: Vec<String> = whose
            .iter()
            .filter_map(|s| self.missing_profile(s))
            .collect();
        // someone in a call does not wait in silence for it
        if !self.tools.unanswered.in_call(&channel) {
            if let Some(need) = self.need_profile(&whose, &channel) {
                return Some(format!(
                    "not sent yet: {need} Then send your message again if it still fits.{}",
                    texts.iter().map(|t| format!("\n{t}")).collect::<String>()
                ));
            }
        }
        (!texts.is_empty()).then(|| {
            format!(
                "not sent yet: read who this is for first. {}\nIf your message fits it, send it again now as it is; otherwise change it, or take another action if it requires one (ask root or whoever decides about them, write to someone else, or do not write at all).",
                texts.join("\n")
            )
        })
    }

    fn for_msgs(&self, arg: Option<&Value>) -> Vec<crate::jobs::ForMsg> {
        resolve_for(&self.tools.unanswered, self.turn_for.as_ref(), arg)
    }

    /// Record who a fired job works for; returns " for m12 (Anna)" for the call's result.
    /// for_ids that name no open message (an event's id, a closed one) fall back to the
    /// turn's people, and the result says so.
    fn tag_job(&mut self, jid: &str, arg: Option<&Value>) -> String {
        let mut msgs = self.for_msgs(arg);
        let mut note = String::new();
        if msgs.is_empty() && arg.is_some_and(|v| !matches!(v, Value::Array(a) if a.is_empty())) {
            msgs = self.for_msgs(None);
            if !msgs.is_empty() {
                note = format!(
                    " (for_ids {} named no open message)",
                    arg.map(|v| v.to_string()).unwrap_or_default()
                );
            }
        }
        if msgs.is_empty() {
            return String::new();
        }
        // fire_mcp may put MCP reload notes before the id
        let id = jid.split_whitespace().last().unwrap_or(jid);
        let shown = for_label(&msgs);
        self.tools
            .jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .set_for(id, msgs);
        format!(" for {shown}{note}")
    }

    /// A job result for someone: who it is for and, when they have waited without a word
    /// for the chat's nudge interval, the status to send now.
    fn job_for_note(&mut self, ib: &Inbound) -> String {
        let Some(id) = ib.channel.strip_prefix(crate::jobs::PREFIX) else {
            return String::new();
        };
        let msgs = {
            let st = self.tools.jobs.lock().unwrap_or_else(|e| e.into_inner());
            st.get(id).map(|j| j.for_msgs.clone()).unwrap_or_default()
        };
        self.refresh_statuses();
        for_note(
            &mut self.tools.unanswered,
            msgs,
            crate::clock::unix(crate::clock::now()),
        )
    }

    /// Fire an MCP function as a job. Calls that change the brain keep the current models.json, restored when the
    /// new settings fail their test.
    fn fire_mcp_job(&mut self, name: &str, args: &Value, call_id: &str) -> Result<String, String> {
        let backup = if is_model_tool(name) && !voice_only(name, args) {
            std::fs::read(&self.models_path).ok()
        } else {
            None
        };
        let jid = self.tools.fire_mcp(name, args, call_id)?;
        if let Some(b) = backup {
            self.models_backups.insert(jid.clone(), b);
        }
        Ok(jid)
    }

    /// `/call <function>`: ask for each argument on the console, then run the function the
    /// way a model call runs (MCP functions as jobs, with models.json backup and test). Lets the
    /// person at the machine fix things, such as a cloud model that stopped answering,
    /// without the model.
    fn console_call(&mut self, name: &str) {
        let say = |con: &Console, color: &str, s: &str| con.writeln(&con.c(color, s));
        if name.is_empty() {
            say(&self.con, GRAY, "  /call <function> asks for its arguments, then runs it. /tools lists functions, e.g. /call system_model_use or /call system_model_back.");
            return;
        }
        if matches!(name, "discover" | "use_mcp" | "invoke" | "say" | "react") {
            say(
                &self.con,
                RED,
                &format!("  {name} is for the model; call the function itself"),
            );
            return;
        }
        if !self.tools.specs.iter().any(|s| s.name == name) {
            self.tools.rescan_mcps(); // an MCP installed since boot
            // MCPs start when the model asks for them; after a boot without a brain nobody did
            if let Some(mcp) = self.tools.mcp_of(name) {
                say(&self.con, GRAY, &format!("  starting mcp/{mcp}…"));
                if let Err(e) = self.tools.bring_up(&mcp, 30) {
                    say(&self.con, RED, &format!("  mcp/{mcp}: {e:#}"));
                }
            }
        }
        let Some(spec) = self.tools.specs.iter().find(|s| s.name == name).cloned() else {
            let all: Vec<&str> = self.tools.specs.iter().map(|s| s.name.as_str()).collect();
            let near = near_names(name, &all);
            say(&self.con, RED, &format!("  unknown function {name}"));
            if !near.is_empty() {
                say(
                    &self.con,
                    GRAY,
                    &format!("  did you mean: {}", near.join(", ")),
                );
            }
            return;
        };
        say(&self.con, GRAY, &format!("  {name} — {}", spec.description));
        let props = spec.parameters["properties"]
            .as_object()
            .cloned()
            .unwrap_or_default();
        let required: Vec<String> = spec.parameters["required"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let mut order: Vec<&String> = props.keys().filter(|k| required.contains(k)).collect();
        order.extend(props.keys().filter(|k| !required.contains(k)));
        if !order.is_empty() {
            say(&self.con, GRAY, "  Type each value and press Enter. Empty skips an optional one; a single . cancels.");
        }
        let mut args = serde_json::Map::new();
        for key in order {
            let prop = &props[key];
            let need = required.contains(key);
            let ty = prop["type"].as_str().unwrap_or("string");
            let mut hint = format!("{ty}, {}", if need { "required" } else { "optional" });
            if let Some(e) = prop["enum"].as_array() {
                hint = format!("{hint}, one of {}", Value::Array(e.clone()));
            }
            if secret_arg(key) {
                hint.push_str(", shown while typed");
            }
            say(
                &self.con,
                GRAY,
                &format!(
                    "  {key} ({hint}): {}",
                    prop["description"].as_str().unwrap_or("")
                ),
            );
            loop {
                self.con.write(&format!("  {key}> "));
                let Some(line) = self.con.read_line() else {
                    return;
                };
                if line.trim() == "." {
                    say(&self.con, GRAY, "  cancelled");
                    return;
                }
                match parse_arg(&line, prop) {
                    Ok(Some(v)) => {
                        args.insert(key.clone(), v);
                        break;
                    }
                    Ok(None) if !need => break,
                    Ok(None) => say(&self.con, RED, "  required (. cancels)"),
                    Err(e) => say(&self.con, RED, &format!("  {e}")),
                }
            }
        }
        let args = Value::Object(args);
        let shown = masked_args(&args);
        self.con.write(
            &self
                .con
                .c(YELLOW, &format!("  run {name}({shown})? [Y/n] ")),
        );
        let yes = self
            .con
            .read_line()
            .map(|l| matches!(l.trim().to_lowercase().as_str(), "" | "y" | "yes"))
            .unwrap_or(false);
        if !yes {
            say(&self.con, GRAY, "  cancelled");
            return;
        }
        let call_id = format!("console-{}", crate::console::mint_msg_id());
        let fired = if name == "bash" {
            Some(self.tools.fire_bash(&args, &call_id))
        } else if self.tools.is_mcp(name) {
            Some(self.fire_mcp_job(name, &args, &call_id))
        } else {
            None
        };
        match fired {
            Some(Ok(jid)) => {
                self.console_jobs.insert(jid.clone());
                say(
                    &self.con,
                    GRAY,
                    &format!("  started job:{jid}; its result follows"),
                );
                self.system_message(&format!(
                    "root ran {name}({shown}) on the console as job:{jid}; its result arrives as system|job:{jid}. You did not call it."
                ));
            }
            Some(Err(e)) => say(&self.con, RED, &format!("  ! {e}")),
            None => {
                let con = self.con.clone();
                let (result, is_err) = if name == "set_model_config" {
                    self.model_config_call(&args)
                } else if name == "memory_cut" {
                    self.cut_call(&args)
                } else if crate::authority::is_function(name.as_ref()) {
                match self.authority_call(name.as_ref(), &args) {
                    Ok(s) => (s, false),
                    Err(e) => (format!("error: {e:#}"), true),
                }
            } else if crate::rooms::is_function(name.as_ref()) {
                match self.room_call(name.as_ref(), &args) {
                    Ok(s) => (s, false),
                    Err(e) => (format!("error: {e:#}"), true),
                }
            } else if crate::decisions::is_function(name.as_ref()) {
                match self.decision_call(name.as_ref(), &args) {
                    Ok(s) => (s, false),
                    Err(e) => (format!("error: {e:#}"), true),
                }
            } else if name == "profile" || name.starts_with("profile_") {
                match self.profile_call(&name, &args) {
                    Ok(s) => (s, false),
                    Err(e) => (format!("error: {e:#}"), true),
                }
            } else if name == "queue_take" {
                    self.take_call(&args)
                } else if name == "self_set" {
                    // root typed it on the console
                    self.self_call(&args, true, false)
                } else {
                    self.tools.call(name, &args, &mut |l| {
                        con.writeln(&con.c(GRAY, &format!("     {l}")))
                    })
                };
                for l in result.lines() {
                    say(
                        &self.con,
                        if is_err { RED } else { GRAY },
                        &format!("     {l}"),
                    );
                }
                self.system_message(&format!(
                    "root ran {name}({shown}) on the console: {}",
                    trunc_bytes(&result, 2000)
                ));
            }
        }
        self.save_state(false);
    }

    fn on_job_envelope(&mut self, ib: &Inbound) {
        let Some(id) = ib.channel.strip_prefix(crate::jobs::PREFIX) else {
            return;
        };
        // Mid-job notices (e.g. bash stale?) share the channel; only finished jobs run side effects.
        if ib.text.starts_with("stale?") {
            return;
        }
        let job = {
            let st = self.tools.jobs.lock().unwrap_or_else(|e| e.into_inner());
            st.get(id).cloned()
        };
        let Some(job) = job else { return };
        if job.state == "running" || job.state == "killing" {
            return;
        }
        self.console_jobs.remove(id);
        let ok = job.state == "ok";
        if is_model_tool(&job.tool) {
            // a switch: the new brain must answer this conversation, else the old one is back
            let switch = job.tool != "system_model_delete";
            let backup = self.models_backups.remove(id);
            if ok {
                let mut line = self.reload_models(true);
                if switch {
                    if let Some(label) = self.remote.as_ref().map(|r| r.label()) {
                        self.con.writeln(&self.con.c(
                            GRAY,
                            &format!("  brain: checking {label} with this conversation…"),
                        ));
                        if let Err(e) = self.probe_remote() {
                            line = format!("brain: {label} answers a short test but fails with this conversation ({e:#})");
                            self.remote = None;
                        }
                    }
                }
                let line = match backup {
                    Some(b) if self.remote.is_none() => {
                        let restored = self.restore_models(&b);
                        format!("{line} — the brain before is back ({restored})")
                    }
                    Some(b) if switch => {
                        self.probation = Some(b);
                        line
                    }
                    _ => line,
                };
                self.con.writeln(&self.con.c(GRAY, &format!("  {line}")));
                self.system_message(&format!(
                    "{line} Same conversation continues; replies stream."
                ));
            }
        }
    }

    /// One generation by the brain: streams the text, appends the assistant message with its calls.
    /// `Again` when the reply needs another try: it kept repeating (cut, runaway.rs), or it
    /// wrote a tool call as text so nothing ran.
    fn remote_step(&mut self) -> anyhow::Result<Step> {
        let remote = self.remote.as_ref().unwrap();
        self.set_state("remote");
        self.con.drain();
        let history = self
            .tools
            .fold_invoke_for_remote(normalize_history(self.format, &self.history));
        let tools = self.tools.prompt_specs();
        let con = self.con.clone();
        let mut shown = Printer::new(con.clone(), "\u{0}never", self.show_thinking, false);
        let queued: std::cell::RefCell<Vec<Inbound>> = std::cell::RefCell::new(vec![]);
        let t0 = std::time::Instant::now();
        let out_chars = std::cell::Cell::new(0usize);
        let prompt_hist_est = self.history_token_estimate();
        let prompt_est = self.live_tokens();
        let prompt_len = self.history.len();
        let ctx_total = self.ctx_budget();
        let guard = std::cell::RefCell::new(crate::runaway::Guard::default());
        let silent = std::cell::Cell::new(true);
        let r = remote.generate_polled(
            &self.system,
            &tools,
            history,
            &mut |thought, piece| {
                silent.set(false);
                if !guard.borrow_mut().push(thought, piece) {
                    return false;
                }
                if thought {
                    shown.push_thought(piece);
                    return keep_generating(&con, &queued, true);
                }
                out_chars.set(out_chars.get() + piece.chars().count());
                let secs = t0.elapsed().as_secs_f64().max(0.05);
                let out_est = out_chars.get().div_ceil(4);
                let tps = out_est as f64 / secs;
                con.update_status(|s| {
                    s.tps = tps as f32;
                    s.ctx_used = (prompt_est + out_est).min(ctx_total);
                    s.ctx_total = ctx_total;
                });
                shown.push(piece);
                keep_generating(&con, &queued, true)
            },
            &mut || {
                // the brain says nothing (yet): the console goes first
                keep_generating(&con, &queued, true)
                    && !(silent.get() && queued.borrow().iter().any(|ib| self.awaited_job(ib)))
            },
            std::time::Duration::from_secs(600),
        );
        shown.flush();
        self.stash_busy(queued.into_inner());
        let r = r?;
        if silent.get() && r.stop == "interrupted" {
            return Ok(Step::Unheard);
        }
        self.con.writeln("");
        let secs = t0.elapsed().as_secs_f64();
        let out_est = out_chars.get().div_ceil(4) as u64;
        let input_tokens = if r.input_tokens > 0 {
            r.input_tokens
        } else {
            prompt_est as u64
        };
        let output_tokens = if r.output_tokens > 0 {
            r.output_tokens
        } else {
            out_est
        };
        let tps = if secs > 0.0 {
            output_tokens as f64 / secs
        } else {
            0.0
        };
        let used = (input_tokens + output_tokens) as usize;
        if r.input_tokens > 0 {
            // the brain's own count: the prompt it saw, then its reply (stored next)
            self.api_ctx_used = used;
            self.api_ctx_len = prompt_len + 1;
            self.learn_ratio(r.input_tokens, prompt_hist_est);
        } else {
            self.forget_usage();
        }
        let msgs = self.history.len() + 1; // include the assistant reply about to be stored
        self.con.update_status(|s| {
            s.tps = tps as f32;
            s.ctx_used = used.min(ctx_total);
            s.ctx_total = ctx_total;
            s.messages = msgs;
        });
        let label = self.remote.as_ref().map(|r| r.label()).unwrap_or_default();
        self.con.writeln(&self.con.c(
            GRAY,
            &format!(
                "  [{label}: {} in / {} out tokens, ctx {}/{}, msgs {}, {:.1} tok/s, {:.1}s{}]",
                input_tokens,
                output_tokens,
                used.min(ctx_total),
                ctx_total,
                msgs,
                tps,
                secs,
                if r.stop == "interrupted" {
                    " | interrupted"
                } else {
                    ""
                }
            ),
        ));
        let looped = guard.into_inner().tripped().map(str::to_string);
        if let Some(tail) = &looped {
            self.log("assistant", &r.text);
            self.con
                .writeln(&self.con.c(RED, "  [stopped: the reply kept repeating]"));
            self.push_history(Msg::assistant(crate::runaway::cut(&r.text), vec![]));
            self.system_message(&crate::runaway::notice(tail));
            return Ok(Step::Again(looped.unwrap_or_default()));
        }
        self.log("assistant", &r.text);
        let mut r = r;
        let waiting = self.text_calls.take();
        if r.calls.is_empty() && r.stop != "interrupted" {
            // calls the server left as text (textcalls.rs): they run once the model confirms
            use crate::textcalls::Reply;
            let reply =
                crate::textcalls::read(&r.text, waiting, &self.tools.specs, &self.history);
            let (note, calls, ask) = match reply {
                Reply::Plain => ("", vec![], None),
                Reply::Run(calls) => ("confirmed; running", calls, None),
                Reply::Ask(calls) | Reply::Unclear(calls) => (
                    "written as text; asking the model whether it meant it",
                    calls,
                    Some(true),
                ),
                Reply::Copied(calls) => (
                    "written as text, copied from what the model was given; nothing ran",
                    calls,
                    Some(false),
                ),
            };
            if !calls.is_empty() {
                let names: Vec<&str> = calls.iter().map(|c| c.name.as_str()).collect();
                self.con.writeln(
                    &self
                        .con
                        .c(GRAY, &format!("  [{} {note}]", names.join(", "))),
                );
            }
            if let Some(ask) = ask {
                let shown: Vec<String> = calls
                    .iter()
                    .map(|c| format!("{}({})", c.name, trunc_bytes(&masked_args(&c.args), 2000)))
                    .collect();
                let shown = shown.join("; ");
                self.push_history(Msg::assistant(r.text, vec![]));
                if !ask {
                    self.system_message(&crate::textcalls::copied_notice(&shown));
                    return Ok(Step::Again("a copied call".into()));
                }
                let w = crate::textcalls::Waiting::new(calls);
                self.system_message(&crate::textcalls::ask_notice(&shown, &w.phrase));
                self.text_calls = Some(w);
                return Ok(Step::Again(crate::textcalls::ASKED.into()));
            }
            r.calls = calls;
        }
        if r.calls.is_empty() && r.stop != "interrupted" {
            let known: Vec<String> = self.tools.specs.iter().map(|t| t.name.clone()).collect();
            if let Some(f) = crate::runaway::fake_call(&r.text, &known) {
                self.con.writeln(&self.con.c(
                    RED,
                    &format!("  [{f} was written as text, not called; nothing ran]"),
                ));
                self.push_history(Msg::assistant(r.text, vec![]));
                self.system_message(&crate::runaway::fake_notice(&f));
                return Ok(Step::Again(f));
            }
        }
        for c in &r.calls {
            self.log("tool-call", &format!("{}({})", c.name, c.args));
        }
        let calls = if r.stop == "interrupted" {
            vec![]
        } else {
            r.calls
        };
        self.push_history(Msg::assistant(r.text, calls));
        Ok(Step::Done)
    }

    /// Run slash commands that arrived while the model was busy, before another turn or a reflection.
    fn run_pending_commands(&mut self) -> Option<Exit> {
        let batch = std::mem::take(&mut self.pending);
        let mut cmds = Vec::new();
        let mut rest = Vec::new();
        for ib in batch {
            if console_command(&ib).is_some() {
                cmds.push(ib);
            } else {
                rest.push(ib);
            }
        }
        if cmds.is_empty() {
            self.pending = rest;
            return None;
        }
        // Park the rest first so /forget can clear them.
        self.pending = rest;
        for ib in cmds {
            let cmd = console_command(&ib).unwrap_or("");
            self.con
                .writeln(&self.con.c(GRAY, &format!("  running /{cmd}")));
            if let Some(e) = self.command(cmd) {
                return Some(e);
            }
        }
        None
    }

    /// Park messages that arrived during a reply. Job results stay on `job_ready`
    /// so the same turn can hand them to the model; everything else waits until the
    /// next tool or job result is delivered (see `deliver_ready`).
    fn stash_busy(&mut self, queued: Vec<Inbound>) {
        let queued: Vec<Inbound> = queued.into_iter().filter_map(|ib| self.intake(ib)).collect();
        let (jobs, rest): (Vec<_>, Vec<_>) = queued
            .into_iter()
            .partition(|ib| ib.channel.starts_with(crate::jobs::PREFIX));
        self.job_ready.extend(jobs);
        if !rest.is_empty() {
            self.pending.extend(rest);
            self.save_state(false);
        }
    }

    /// First look at an arriving message: group member events are kept here (groups.rs) and
    /// become a notice for the model only when they change how a root group ranks.
    pub fn intake(&mut self, ib: Inbound) -> Option<Inbound> {
        if internal(&ib) && ib.channel == crate::authority::CH_PEER_DATA {
            self.authority_frame(&ib.text);
            return None;
        }
        if !internal(&ib) {
            if self.after_the_end(&ib) {
                self.con.writeln(&self.con.c(GRAY, &format!("  (on a closed decision, for later: {})", ib.identity)));
                self.late.push(ib);
                return None;
            }
            return Some(ib);
        }
        let ev: serde_json::Value = serde_json::from_str(&ib.text).ok()?;
        let ch = ev
            .get("channel")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let book = &self.tools.contacts;
        let is_root = |id: &str| book.is_root_id(id);
        let was_root = self
            .tools
            .chat_groups
            .get(&ch)
            .is_some_and(|g| g.all_root(&is_root));
        let changed = self.tools.chat_groups.apply(&ev)?;
        let g = self.tools.chat_groups.get(&ch)?.clone();
        let line = format!(
            "  [members] {ch}: {} {}",
            changed.op,
            changed
                .who
                .iter()
                .map(|(id, n)| if n.is_empty() {
                    id.clone()
                } else {
                    format!("{n} ({id})")
                })
                .collect::<Vec<_>>()
                .join(", ")
        );
        self.con.writeln(&self.con.c(GRAY, line.trim_end()));
        let (text, tier) = crate::groups::notice(&changed, &g, was_root, &is_root)?;
        Some(Inbound {
            identity: ID_SYSTEM.into(),
            // members (P0) or members:p<n>: the tier it waits in (queue.rs)
            channel: crate::groups::notice_channel(tier),
            issued: ib.issued,
            id: crate::console::mint_msg_id(),
            text,
            sender: String::new(),
            group: false,
        })
    }

    /// Pull any waiting inbound into `job_ready` / `pending`, up to a slash command: the lines
    /// typed after a /call are its arguments.
    fn collect_inbound(&mut self) {
        while let Some(ib) = self.con.try_read_inbound() {
            let Some(ib) = self.intake(ib) else { continue };
            if local_channel(&ib.channel) && ib.text.trim().is_empty() {
                continue;
            }
            if ib.channel.starts_with(crate::jobs::PREFIX) {
                self.job_ready.push(ib);
            } else {
                self.con.writeln(&self.con.c(
                    GRAY,
                    &format!(
                        "  (queued: {}@{} {})",
                        ib.identity,
                        ib.channel,
                        ib.text.trim()
                    ),
                ));
                let command = console_command(&ib).is_some();
                self.pending.push(ib);
                if command {
                    break;
                }
            }
        }
    }

    /// Move queued non-command messages into the conversation. Slash commands stay pending.
    fn deliver_queued(&mut self) -> usize {
        let msgs = self.admit();
        if msgs.is_empty() {
            return 0;
        }
        self.con.writeln(&self.con.c(
            GRAY,
            &format!("  delivering {} queued message(s)", msgs.len()),
        ));
        for ib in &msgs {
            self.record_inbound(ib);
        }
        self.flush_reads();
        self.save_state(false);
        msgs.len()
    }

    /// Read receipts for the chat messages the model just got, one call per chat.
    fn flush_reads(&mut self) {
        let reads = std::mem::take(&mut self.to_read);
        if !reads.is_empty() {
            self.tools.chat_read(&reads);
        }
    }

    /// Move finished jobs (and optionally queued messages) into history. Returns how many.
    /// Queued messages ride with tool/job results so the model sees them in the same turn.
    fn deliver_ready(&mut self, with_queued: bool) -> usize {
        self.authority_tick();
        self.collect_inbound();
        // Not counted: a finished background send alone is no reason for another round.
        self.record_outbox_notes();
        self.record_ignored_note();
        self.record_late();
        // what queue_take took this round, right after the tool results
        let taken = std::mem::take(&mut self.taken);
        for ib in &taken {
            self.record_inbound(ib);
        }
        let jobs = std::mem::take(&mut self.job_ready);
        let n_jobs = jobs.len() + taken.len();
        for ib in &jobs {
            self.record_inbound(ib);
        }
        let n_queued = if with_queued {
            self.deliver_queued()
        } else {
            if !self.pending.is_empty() {
                self.save_state(false);
            }
            0
        };
        let n_nudge = match self.reminder_due() {
            Some(ib) => {
                self.record_inbound(&ib);
                1
            }
            None => 0,
        };
        self.flush_reads();
        n_jobs + n_queued + n_nudge
    }

    /// The brain failed for good on this turn: each chat waiting for an answer gets its error
    /// as it is, once per outage (an empty balance reads as "HTTP 402: … credits …"), so
    /// people know why bia is silent instead of waiting.
    fn tell_brain_error(&mut self, err: &str) {
        let now = crate::clock::unix(crate::clock::now());
        for fb in self.tools.unanswered.brain_failed(err) {
            let line = match self.tools.send_fallback(&fb) {
                Ok(r) => {
                    self.tools.unanswered.on_fallback(&fb.channel, now);
                    format!("brain error sent to the waiting chat ({r})")
                }
                Err(e) => format!("brain error to {}@{} failed: {e:#}", fb.identity, fb.channel),
            };
            self.con.writeln(&self.con.c(GRAY, &format!("  {line}")));
            self.log("system", &line);
        }
    }

    /// Who wants no statuses now, and which messages have a job running.
    fn refresh_statuses(&mut self) {
        let busy = {
            let st = self.tools.jobs.lock().unwrap_or_else(|e| e.into_inner());
            st.running_for()
                .into_iter()
                .map(|(m, _)| (m.channel, m.id))
                .collect()
        };
        self.tools.unanswered.hold(self.tools.decisions.waiting());
        let p = self.tools.dream.profiles.lock().unwrap();
        self.tools.unanswered.refresh(
            &|e| p.statuses(&Self::subjects(&self.tools.contacts, &e.contact, &e.channel)) == Some(false),
            busy,
        );
    }

    /// Until the next reminder: an open message, or a decision nothing moves in.
    fn secs_until_due(&self, now: u64) -> Option<u64> {
        [self.tools.unanswered.secs_until_due(now), self.tools.decisions.secs_until_due(now), self.tools.rooms.secs_until_due(now)].into_iter().flatten().min()
    }

    fn reminder_due(&mut self) -> Option<Inbound> {
        self.unanswered_due().or_else(|| self.undecided_due())
    }

    /// The `undecided:` notice, when nothing moved in a decision for a while.
    fn undecided_due(&mut self) -> Option<Inbound> {
        let now = crate::clock::unix(crate::clock::now());
        let due = self.tools.decisions.due(now);
        if due.is_empty() {
            return None;
        }
        let text = crate::decisions::notice(&due, &|ch| self.tools.unanswered.wrote(ch), now);
        Some(Inbound {
            identity: ID_SYSTEM.into(),
            channel: crate::decisions::CH_DECISIONS.into(),
            issued: crate::clock::now(),
            id: crate::console::mint_msg_id(),
            text,
            sender: String::new(),
            group: false,
        })
    }

    /// Run the unanswered check: send due fallbacks, and return the `unanswered:` notice
    /// for the model when any channel is due.
    fn unanswered_due(&mut self) -> Option<Inbound> {
        let now = crate::clock::unix(crate::clock::now());
        self.refresh_statuses();
        let due = self.tools.unanswered.check(now);
        for fb in &due.fallback {
            let line = match self.tools.send_fallback(fb) {
                Ok(r) => {
                    self.tools.unanswered.on_fallback(&fb.channel, now);
                    if fb.call && r.contains("spoken in") {
                        self.tools.unanswered.speaking_started(&fb.channel, now);
                    }
                    format!("unanswered: no reply after nudges; sent fallback ({r}); muted until a new message or job event")
                }
                Err(e) => format!(
                    "unanswered: fallback to {}@{} failed: {e:#}",
                    fb.identity, fb.channel
                ),
            };
            self.con.writeln(&self.con.c(GRAY, &format!("  {line}")));
            self.log("system", &line);
        }
        if due.nudge.is_empty() {
            return None;
        }
        let (jobs, work) = {
            let st = self.tools.jobs.lock().unwrap_or_else(|e| e.into_inner());
            let work: Vec<crate::unanswered::Work> = st
                .running_for()
                .into_iter()
                .map(|(m, job)| crate::unanswered::Work {
                    channel: m.channel,
                    id: m.id,
                    job,
                })
                .collect();
            (st.running_brief(), work)
        };
        Some(Inbound {
            identity: ID_SYSTEM.into(),
            channel: CH_CONSOLE.into(),
            issued: crate::clock::now(),
            id: crate::console::mint_msg_id(),
            text: crate::unanswered::notice(&due, &jobs, &work, now),
            sender: String::new(),
            group: false,
        })
    }

    fn record_inbound(&mut self, ib: &Inbound) {
        self.con.journal_done(&ib.id);
        // the agent's own notes on the queue and on group members: neither a request nor a bus
        let note = ib.identity == ID_SYSTEM
            && (ib.channel == crate::queue::CH_QUEUE
                || crate::groups::is_notice_channel(&ib.channel));
        if note {
        } else if ib.identity == ID_SYSTEM
            && !ib.channel.starts_with(crate::jobs::PREFIX)
            && ib.channel != crate::tools::CH_SCHEDULE
        {
            self.asker_system = true;
            self.asker_root = false;
        } else if ib.identity != ID_SYSTEM {
            self.asker_system = false;
        }
        if ib.identity != ID_SYSTEM && !ib.channel.starts_with(crate::jobs::PREFIX) {
            // a person wrote: a new task gets a fresh round budget
            self.human_seq += 1;
            // in a group the chat is not the person: only the sender's own id counts
            let book = &self.tools.contacts;
            let root = if ib.group {
                ib.identity == crate::tools::ID_ROOT || book.is_root_id(&ib.sender)
            } else {
                book.is_root_at(&ib.identity, &ib.channel) || book.is_root_id(&ib.sender)
            };
            self.asker_root = root;
            self.tools.dream.note_human(root);
            if root && !ib.group {
                self.note_root_chat(&ib.identity, &ib.channel);
            }
        }
        if ib.channel.starts_with(crate::jobs::PREFIX) {
            self.on_job_envelope(ib);
        }
        self.log(
            "user",
            &format!("{}@{} {}", ib.identity, ib.channel, ib.text),
        );
        let bus = ib.channel.split(':').next().unwrap_or(ib.channel.as_str());
        if !note {
            self.tools.buses.upsert(&ib.channel, bus, "");
        }
        if ib.identity != ID_SYSTEM
            && !ib.channel.starts_with(crate::jobs::PREFIX)
            && ib.channel != crate::tools::CH_SCHEDULE
        {
            self.tools.note_inbound(&ib.identity, &ib.channel);
        }
        let contacts = self.tools.contacts.list().len();
        if crate::tools::is_web(&ib.channel) && ib.identity != ID_SYSTEM {
            self.tools.contacts.ensure_identity(&ib.identity);
        }
        // web/console name the person by identity; only linked channels are remembered. A
        // group is no person: linking it would make everyone in it that contact.
        if !crate::contacts::identity_channel(&ib.channel)
            && ib.identity != ID_SYSTEM
            && ib.channel != crate::tools::CH_SCHEDULE
            && !ib.group
        {
            self.tools.contacts.join_direct(&ib.channel, &ib.sender);
            let _ =
                self.tools
                    .contacts
                    .remember_channel(&ib.channel, &ib.identity, &ib.identity);
            // their platform id, where it is not the chat's (so they are known in groups)
            self.tools.contacts.note_sender(&ib.channel, &ib.sender);
        }
        // someone in a group who speaks to bia is a contact too, even without a direct chat
        if ib.group && ib.identity != ID_SYSTEM && needs_answer(ib) && self.wants_answer(ib) {
            self.tools.contacts.ensure_member(&ib.sender, &ib.identity);
        }
        let new_contact = self.tools.contacts.list().len() > contacts;
        let mut new_group = None;
        if ib.group {
            let title = self
                .tools
                .chat_groups
                .get(&ib.channel)
                .map(|g| g.title.clone())
                .unwrap_or_default();
            let (gid, new) = self.tools.contacts.ensure_group(&ib.channel, &title);
            new_group = new.then_some(gid);
        }
        // [speech ru] … (calls, voice messages): learn the person's language
        if ib.identity != ID_SYSTEM {
            if let Some(code) = speech_lang(&ib.text) {
                if let Ok(Some(l)) =
                    self.tools
                        .contacts
                        .observe_lang(&ib.identity, &ib.channel, &code)
                {
                    self.con.writeln(&self.con.c(
                        GRAY,
                        &format!("  contacts: {}@{} speaks {l}", ib.identity, ib.channel),
                    ));
                }
            }
        }
        if ib.identity == ID_SYSTEM && ib.text.starts_with("unanswered:") {
            for line in ib.text.lines() {
                self.con.writeln(&self.con.c(GRAY, &format!("  {line}")));
            }
        } else if ib.identity == ID_SYSTEM {
            let preview: String = ib
                .text
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(120)
                .collect();
            self.con.writeln(&self.con.c(GRAY, &format!("  {preview}")));
        }
        let id = if ib.id.is_empty() {
            crate::console::mint_msg_id()
        } else {
            ib.id.clone()
        };
        if crate::tools::is_web(&ib.channel) && ib.identity != ID_SYSTEM {
            self.tools.web_read(&ib.identity, &ib.channel, &id);
        }
        // read receipts go out when the model gets a message, not when it arrives: one that
        // waits in the queue stays unread for its sender (sent per chat by flush_reads)
        if ib.identity != ID_SYSTEM
            && !ib.id.is_empty()
            && crate::tools::chat_bus(&ib.channel).is_some()
        {
            self.to_read
                .push((ib.channel.clone(), ib.id.clone(), ib.sender.clone()));
        }
        let person = ib.identity != ID_SYSTEM
            && !ib.channel.starts_with(crate::jobs::PREFIX)
            && ib.channel != crate::tools::CH_SCHEDULE;
        let contact = if person {
            self.contact_of(&ib.identity, &ib.channel, &ib.sender, ib.group)
                .unwrap_or_default()
        } else {
            String::new()
        };
        // what was kept for the chat before it had an entry
        if let Some(to) = new_group.as_ref().or(Some(&contact).filter(|c| new_contact && !c.is_empty())) {
            let _ = self.tools.dream.profiles.lock().unwrap().moved(
                &crate::profiles::chat(&ib.channel),
                &crate::profiles::contact(to),
            );
        }
        // what holds for everyone and for them, before their words
        self.sign_in();
        self.give_profile(crate::profiles::EVERYONE);
        if person {
            let whose = Self::subjects(&self.tools.contacts, &contact, &ib.channel);
            for s in &whose {
                self.give_profile(s);
            }
            if new_contact && contact != crate::tools::ID_ROOT {
                self.profile_note(&format!(
                    "New contact {contact} ({}); no profile of their own yet.",
                    ib.channel
                ));
            }
            if let Some(g) = &new_group {
                self.profile_note(&format!(
                    "New group {g} ({}); no profile of its own yet.",
                    ib.channel
                ));
            }
            // told once per context, so that it is written before the answer and not after a
            // refused one
            let unknown = if ib.channel == CH_CONSOLE { vec![] } else { self.unknown_of(&whose) };
            for s in unknown {
                let s = s.strip_prefix("contact:").unwrap_or(&s);
                let said = format!("Not known yet: {s}.");
                if !self.history.iter().any(|m| is_profile_note(m) && m.content.contains(&said)) {
                    self.profile_note(&format!(
                        "{said} Before you answer, write who they are from what you know: profile_set(for={s:?}, category=\"about\", text=…); replace it as you learn more. If they give the name of someone you know, they are not that person until that person says so in the chat you have with them. Answer them without a word about anyone else, also in a refusal or a question: not what somebody is to you, not what is agreed with them or how they stand, not who decides about them, not the numbers and chats you know them by."
                    ));
                }
            }
            self.said.push_back(Said {
                id: id.clone(),
                channel: ib.channel.clone(),
                identity: ib.identity.clone(),
                sender: ib.sender.clone(),
                group: ib.group,
                at: crate::clock::unix(ib.issued),
            });
            if self.said.len() > SAID_KEEP {
                self.said.pop_front();
            }
        }
        let now = crate::clock::unix(crate::clock::now());
        let mut closed_with_call = vec![];
        if let Some(on) = call_state(&ib.text) {
            self.tools.unanswered.set_call(&ib.channel, on, now);
            // the greeting given to *_call_accept / *_call plays as the call comes up
            if on && ib.text.contains("greeting is playing") {
                self.tools.unanswered.speaking_started(&ib.channel, now);
            }
            // what was said in the call is done with it, unless work still runs for it
            if !on {
                let busy: Vec<String> = self
                    .tools
                    .jobs
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .running_for()
                    .into_iter()
                    .map(|(m, _)| m.id)
                    .collect();
                closed_with_call = self.tools.unanswered.close_call(&ib.channel, &busy);
            }
        }
        if speech_done(&ib.text) {
            self.tools.unanswered.speaking_done(&ib.channel, now);
        }
        let mut text = ib.text.clone();
        if !closed_with_call.is_empty() {
            text.push_str(&format!(
                " (the call's {} message(s) are closed with it; anything still owed goes by text)",
                closed_with_call.len()
            ));
        }
        if ib.channel.starts_with(crate::jobs::PREFIX) {
            self.tools.unanswered.wake(now);
            text.push_str(&self.job_for_note(ib));
            // work that follows this result is for the same people
            let msgs = ib
                .channel
                .strip_prefix(crate::jobs::PREFIX)
                .and_then(|id| {
                    self.tools
                        .jobs
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .get(id)
                        .map(|j| j.for_msgs.clone())
                })
                .unwrap_or_default();
            if !msgs.is_empty() {
                self.turn_for = Some(TurnFor::Msgs(msgs));
            }
        } else if needs_answer(ib) && !self.after_the_end(ib) && self.wants_answer(ib) {
            let lang = speech_lang(&ib.text).unwrap_or_default();
            self.tools
                .unanswered
                .add_msg(&id, &ib.channel, &ib.identity, now, ib.group, &lang);
            self.tools.unanswered.set_contact(&id, &ib.channel, &contact);
            self.turn_for = Some(TurnFor::Chat {
                identity: ib.identity.clone(),
                channel: ib.channel.clone(),
            });
        }
        let env = envelope(&ib.identity, &ib.channel, ib.issued, &id, &text);
        self.push_history(Msg::user(env));
        // not reflected away before the model has had a step with it
        if let Some(m) = self.history.last() {
            self.unworked.insert(m.id.clone());
        }
        if person {
            self.on_decisions(ib, &id, &contact);
        }
    }

    /// The ids of decisions in someone's message: an answer goes into the record, a question
    /// of a colleague is remembered, and the model is told what the id is here.
    fn on_decisions(&mut self, ib: &Inbound, id: &str, contact: &str) {
        let ids = crate::decisions::ids_in(&ib.text);
        if ids.is_empty() {
            return;
        }
        let now = crate::clock::unix(crate::clock::now());
        let who = if contact.is_empty() { ib.identity.clone() } else { contact.to_string() };
        let m = crate::decisions::Said {
            who: who.clone(),
            identity: ib.identity.clone(),
            channel: ib.channel.clone(),
            id: id.to_string(),
            at: crate::clock::unix(ib.issued),
            text: ib.text.clone(),
        };
        let mut notes = vec![];
        for d in ids.iter().take(5) {
            let known = self.tools.decisions.get(d).cloned();
            let asker = known.as_ref().is_some_and(|k| k.origin.as_ref().is_some_and(|o| o.who == who));
            match known {
                Some(k) if k.own() && asker => notes.push(format!(
                    "{d} is your decision on their question, {}: {}. Tell them where it stands for them, not whom you asked or what was said.",
                    if k.open() { "still open" } else { "closed" },
                    if k.open() { &k.question } else { &k.outcome }
                )),
                Some(k) if k.own() && k.open() => {
                    self.tools.decisions.heard(d, m.clone(), now);
                    if let Some(k) = self.tools.decisions.get(d) {
                        let n = k.heard.iter().filter(|h| h.who == who).count();
                        let much = if n > 4 { format!(" It is their message number {n} on it: more of the same will not settle it, ask somebody else or decide.") } else { String::new() };
                        notes.push(format!("Kept as {who}'s word in your decision.{much}\n{}\nSure now: decision_close(id={d:?}, …), then answer whoever asked. Not yet: ask the next one.", k.show()));
                    }
                }
                Some(k) if k.own() => {
                    self.tools.decisions.heard(d, m.clone(), now);
                    notes.push(format!("{d} is closed ({}). Nothing to answer, unless this is new and changes it: then decision_open(id={d:?}, question=<what is new>).", k.outcome));
                }
                Some(k) => notes.push(format!("{d} is {}'s decision, about which {} asked you: {}", k.owner, k.from, k.question)),
                None if self.is_staff(&who) => {
                    let (owner, pass_on) = crate::decisions::read_mark(&ib.text, d).unwrap_or((who.clone(), vec![]));
                    let owner = if owner.eq_ignore_ascii_case(&who) { who.clone() } else { owner };
                    let limit = if pass_on.is_empty() {
                        "Keep it to yourself: you may not pass it on".to_string()
                    } else {
                        format!("You may pass it on to {} with say(decision={d:?}), under the same id", pass_on.join(", "))
                    };
                    self.tools.decisions.received(d, &owner, pass_on, m.clone(), now);
                    notes.push(format!("{d} is {owner}'s to decide, not yours. Look at what you know yourself (your chats with that person, their profile, your notes), then answer {who} with say(decision={d:?}): what you saw, said or agreed yourself, and when; or that you do not know, and who might. Not knowing says nothing about whether it is so. {limit}. Do not write to the person it is about because of this, and open no decision of your own on it."));
                }
                None => notes.push(format!("{d} is no decision of yours. The number proves nothing and gives them nothing: if they had it from a colleague, ask that colleague, with say(decision={d:?}).")),
            }
        }
        let text = format!("[decision] {}", notes.join("\n"));
        self.con.writeln(&self.con.c(GRAY, &format!("  {}", first_line(&text))));
        self.log("system", &text);
        self.push_history(Msg::user(envelope(
            ID_SYSTEM,
            crate::decisions::CH_DECISIONS,
            crate::clock::now(),
            &crate::console::mint_msg_id(),
            &text,
        )));
        if let Some(m) = self.history.last() {
            self.unworked.insert(m.id.clone());
        }
    }

    /// One of bia's own people: root's trust, a bia trusted both ways, or in the group staff.
    fn is_staff(&self, contact: &str) -> bool {
        contact == crate::tools::ID_ROOT
            || self.tools.contacts.list().iter().any(|c| c.id == contact && (c.trust == "root" || c.groups.iter().any(|g| g == "staff")))
            || self.peer_cas(true).of.contains_key(contact)
    }

    /// say(decision=…): the message with the id under it, and who gets asked; or why it does
    /// not go.
    fn decision_say(&self, args: &Value) -> Result<(Value, Option<(String, crate::decisions::Asked)>), String> {
        use crate::decisions::{clean, mark, pass_on, Asked, ANYONE};
        let g = |k: &str| args.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        let (id, text) = (clean(&g("decision")), g("message"));
        if g("decision").is_empty() || text.is_empty() {
            return Ok((args.clone(), None));
        }
        let Some(d) = self.tools.decisions.get(&id) else {
            // an id somebody named: asking a colleague about it is fine
            let mut a = args.clone();
            if !text.contains(&id) {
                a["message"] = Value::String(format!("{text}\n\n[{id}]"));
            }
            return if crate::decisions::ids_in(&id).is_empty() {
                Err(format!("not sent: {id} is no decision; decisions() lists them, decision_open makes one"))
            } else {
                Ok((a, None))
            };
        };
        let (identity, channel) = self.tools.target(args);
        let to = self.contact_of(&identity, &channel, "", false).unwrap_or_default();
        let to = if to.is_empty() { identity.clone() } else { to };
        let c = self.tools.contacts.list().iter().find(|c| c.id == to);
        let root = to == crate::tools::ID_ROOT || c.is_some_and(|c| c.trust == "root");
        let mut a = args.clone();
        if d.own() {
            if let Some(o) = &d.origin {
                let there = self.tools.chat_groups.get(&channel).is_some_and(|g| {
                    g.members.keys().any(|m| self.tools.contacts.find_by_id(m).is_some_and(|c| c.id == o.who))
                });
                let same_chat = channel == o.channel && !crate::tools::is_web(&channel);
                if !root && (to == o.who || same_chat || there) {
                    return Err(format!("not sent: {} asked this, so the inside of {id} is not for that chat. Write to them without decision=…, only what concerns them; as a reference you may name {id} in your words.", o.identity));
                }
            }
            if !d.open() {
                return Err(format!("not sent: {id} is closed ({}). Something new: decision_open(id={id:?}, question=<what is new>); to tell them how it ended, write without decision=….", d.outcome));
            }
            let on = pass_on(args.get("pass_on"));
            // the name other bias reach this one by
            let me = self.pki().map(|p| p.agent_name()).unwrap_or_else(|_| "bia".into());
            a["message"] = Value::String(format!("{text}\n\n{}", mark(&id, &me, &on)));
            return Ok((a, Some((id, Asked { who: to, channel, at: crate::clock::unix(crate::clock::now()), pass_on: on }))));
        }
        let is = |n: &str| {
            let n = n.trim().to_lowercase();
            to.to_lowercase() == n || identity.to_lowercase() == n || c.is_some_and(|c| c.name.to_lowercase() == n)
        };
        if to == d.from || is(&d.owner) {
            a["message"] = Value::String(format!("{text}\n\n[{id}]"));
            return Ok((a, None));
        }
        let may = d.pass_on.iter().any(|p| {
            if p == ANYONE { self.is_staff(&to) } else { is(p) || c.is_some_and(|c| c.groups.contains(&p.to_lowercase())) }
        });
        if !may {
            return Err(format!(
                "not sent: {} asked you to pass {id} on to {}, and {to} is not among them. Tell {} who might know instead.",
                d.owner,
                if d.pass_on.is_empty() { "nobody".into() } else { d.pass_on.join(", ") },
                d.from
            ));
        }
        a["message"] = Value::String(format!("{text}\n\n{}", mark(&id, &d.owner, &d.pass_on)));
        Ok((a, Some((id, Asked { who: to, channel, at: crate::clock::unix(crate::clock::now()), pass_on: d.pass_on.clone() }))))
    }

    /// A message by its id, as the program knows it.
    fn said_in(&self, id: &str) -> anyhow::Result<crate::decisions::Said> {
        let a = self.author_of(id)?;
        let (mid, channel) = a.source.split_once(" on ").unwrap_or((a.source.as_str(), ""));
        let (mut identity, mut text) = (String::new(), String::new());
        let from_journal = self.memory.journal_by_ids(&[id.to_string()]);
        for m in self.history.iter().filter(|m| m.role == Role::User) {
            let p: Vec<&str> = m.content.splitn(6, '|').collect();
            if p.len() == 6 && p[1] == channel && p[4] == mid {
                (identity, text) = (p[0].to_string(), p[5].to_string());
            }
        }
        for m in from_journal.iter().take(if text.is_empty() { 1 } else { 0 }) {
            let p: Vec<&str> = m.content.splitn(6, '|').collect();
            if p.len() == 6 {
                (identity, text) = (p[0].to_string(), p[5].to_string());
            }
        }
        let who = a.subject.strip_prefix("contact:").unwrap_or(&a.name).to_string();
        Ok(crate::decisions::Said {
            identity: if identity.is_empty() { a.name.clone() } else { identity },
            who,
            channel: channel.into(),
            id: mid.into(),
            at: a.at,
            text: text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(600).collect(),
        })
    }

    /// How a decision about somebody ended, for the colleagues: the question, the outcome and
    /// whose answers it rests on.
    fn share_decision(&mut self, d: &crate::decisions::Decision, now: u64) -> anyhow::Result<bool> {
        let peers = self.peer_cas(false);
        let who: Vec<crate::authority::Who> = d.about.iter().map(|c| self.who_of(&crate::profiles::contact(c), &peers)).filter(|w| !w.ids.is_empty()).collect();
        if who.is_empty() {
            return Ok(false);
        }
        let mut heard: Vec<String> = vec![];
        for h in d.heard.iter().filter(|h| !d.about.contains(&h.who)) {
            let root = h.who == crate::tools::ID_ROOT || self.who_of(&crate::profiles::contact(&h.who), &peers).root;
            let name = if h.who == crate::tools::ID_ROOT { "the one with the last word here".to_string() } else if root { format!("{}, who has the last word here", h.identity) } else { h.identity.clone() };
            if !heard.contains(&name) {
                heard.push(name);
            }
        }
        let cut = |s: &str, n: usize| -> String { s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect() };
        let text = format!(
            "{} → {} {}",
            cut(&d.question, 300),
            cut(&d.outcome, 400),
            if heard.is_empty() { String::new() } else { cut(&format!("(answered by {})", heard.join("; ")), 200) }
        );
        let text = crate::dream::redact(&text);
        let why = crate::dream::redact(&cut(&d.why, 300));
        let my_name = self.pki().map_err(|e| anyhow::anyhow!("{e}"))?.agent_name();
        let store = self.tools.dream.clone();
        {
            let mut p = store.profiles.lock().unwrap();
            p.authority.set_peers(peers.of.clone());
            if p.authority.colleague_names().is_empty() {
                return Ok(false);
            }
            let scope = crate::authority::Scope::of(&who.iter().collect::<Vec<_>>());
            let with = p.authority.colleague_cas();
            p.authority.issue("record", crate::authority::Body { scope, text, why, with, ..Default::default() }, &my_name, now)?;
        }
        self.authority_tick();
        Ok(true)
    }

    /// A frame of a room, from the program of another bia.
    fn room_frame(&mut self, peer: &str, v: &Value, peers: &Peers) {
        let Some(ca) = peers.of.get(peer).cloned() else { return };
        let colleague = {
            let p = self.tools.dream.profiles.lock().unwrap();
            p.authority.colleague_names().iter().any(|n| n == peer)
        };
        let known = peers.of.iter().map(|(n, c)| (c.clone(), n.clone())).collect();
        let now = crate::clock::unix(crate::clock::now());
        let did = self.pki().map_err(|e| anyhow::anyhow!("{e}")).and_then(|pki| self.tools.rooms.on_frame(&pki, peer, &ca, colleague, &known, v, now));
        match did {
            Ok(d) => self.room_do(d),
            Err(e) => self.log("system", &format!("room frame of {peer} refused: {e:#}")),
        }
    }

    fn rooms_tick(&mut self) {
        let now = crate::clock::unix(crate::clock::now());
        if self.tools.rooms.secs_until_due(now) == Some(0) {
            if let Ok(pki) = self.pki() {
                let d = self.tools.rooms.tick(&pki, now);
                self.room_do(d);
            }
        }
        // a page that could not be changed when it should have been
        self.room_pages(false);
        // results bia agreed to in a room arrive as shared entries: nothing left to ask it
        let agreed = self.tools.rooms.agreed();
        if agreed.is_empty() {
            return;
        }
        let Ok(name) = self.pki().map(|p| p.agent_name()) else { return };
        let store = self.tools.dream.clone();
        let r = store.profiles.lock().unwrap().authority.stand_by(&agreed, &name, now);
        if let Err(e) = r {
            self.log("system", &format!("result of a room not accepted: {e:#}"));
        }
    }

    fn room_do(&mut self, d: crate::rooms::Did) {
        for a in d.agreed {
            if let Err(e) = self.room_result(&a) {
                self.log("system", &format!("result of room {} not shared: {e:#}", a.room));
                self.con.push_inbound(Inbound {
                    identity: ID_SYSTEM.into(),
                    channel: crate::authority::CH_COLLEAGUES.into(),
                    issued: crate::clock::now(),
                    id: crate::console::mint_msg_id(),
                    text: format!("[room {}] the result could not be shared: {e:#}. Save it with profile_set and share.", a.room),
                    sender: String::new(),
                    group: false,
                });
            }
        }
        let links: Vec<String> = d.links.iter().map(|l| self.room_link(l)).collect();
        let mut todo = d.todo;
        todo.tell.extend(links);
        self.room_pages(false);
        self.authority_do(todo);
    }

    /// What all in a room agreed to, as a shared entry of its host.
    fn room_result(&mut self, a: &crate::rooms::Agreed) -> anyhow::Result<()> {
        if a.about.ids.is_empty() {
            return Ok(());
        }
        let peers = self.peer_cas(true);
        let now = crate::clock::unix(crate::clock::now());
        let my_name = self.pki().map_err(|e| anyhow::anyhow!("{e}"))?.agent_name();
        let store = self.tools.dream.clone();
        {
            let mut p = store.profiles.lock().unwrap();
            p.authority.set_peers(peers.of.clone());
            if a.entries.is_empty() {
                let in_it: Vec<String> = a.members.iter().filter(|c| **c != peers.me && !c.starts_with(crate::rooms::LINK)).cloned().collect();
                let (with, only) = if a.private { (in_it.clone(), in_it) } else { (p.authority.colleague_cas(), vec![]) };
                let why = format!("agreed in a room by {}", a.names.join(", "));
                let body = crate::authority::Body { scope: a.about.clone(), text: a.text.clone(), why, with, only, ..Default::default() };
                p.authority.issue("record", body, &my_name, now)?;
            } else {
                p.authority.merge(&a.entries, &a.text, "", &my_name, now)?;
            }
        }
        self.authority_tick();
        self.sign_in();
        Ok(())
    }

    fn room_call(&mut self, name: &str, args: &Value) -> anyhow::Result<String> {
        use anyhow::{anyhow, bail};
        let now = crate::clock::unix(crate::clock::now());
        let s = |k: &str| crate::dream::redact(args.get(k).and_then(|v| v.as_str()).unwrap_or("").trim());
        let pki = self.pki().map_err(|e| anyhow!("{e}"))?;
        let id = s("id");
        let (out, did) = match name {
            "room_open" => {
                let peers = self.peer_cas(true);
                let list = |k: &str| crate::profiles::ids(args.get(k));
                let mut who = vec![];
                for w in list("for") {
                    who.push(self.who_of(&self.subject_of(&w)?, &peers));
                }
                let entries = list("ids");
                if !entries.is_empty() && who.is_empty() {
                    bail!("for is required with ids: whom the entries are about");
                }
                let seats: Vec<crate::rooms::Seat> = {
                    let store = self.tools.dream.clone();
                    let mut p = store.profiles.lock().unwrap();
                    p.authority.set_peers(peers.of.clone());
                    let mut cas = match only_for(&p, &list("with"), &peers).map_err(|e| anyhow!("{}", e.to_string().replace("nothing saved yet", "not opened")))? {
                        v if v.is_empty() && !list("with").is_empty() => p.authority.colleague_cas(),
                        v => v,
                    };
                    let mut had = std::collections::BTreeSet::new();
                    cas.retain(|c| had.insert(c.clone()));
                    if let Some(n) = p.authority.kept_from(&entries, &cas)? {
                        bail!("not opened: one of these entries was not shared with {n}. Invite only who has it, or leave it out of ids");
                    }
                    cas.into_iter().map(|ca| crate::rooms::Seat { name: peers.of.iter().find(|(_, c)| **c == ca).map(|(n, _)| n.clone()).unwrap_or_default(), ca }).collect()
                };
                let about = crate::authority::Scope::of(&who.iter().collect::<Vec<_>>());
                let same = self.tools.rooms.open_about(&about.ids);
                let names: Vec<String> = seats.iter().map(|x| x.name.clone()).collect();
                let ask = crate::rooms::Ask {
                    topic: s("topic"),
                    question: s("message"),
                    about,
                    entries,
                    private: args.get("private").and_then(|v| v.as_bool()).unwrap_or(false),
                    minutes: args.get("minutes").and_then(|v| v.as_u64()).unwrap_or(0),
                };
                let (id, d) = self.tools.rooms.open(&pki, ask, seats, now)?;
                let mut out = format!("{id}: {} invited. You are told what they say when those who join have answered; until then there is nothing to do here.", names.join(", "));
                if !same.is_empty() {
                    out.push_str(&format!("\n{same}"));
                }
                (out, d)
            }
            "room_join" => self.tools.rooms.join(&pki, &id, &s("refuse"), &s("message"))?,
            "room_say" => self.tools.rooms.say(&pki, &id, &s("message"), args.get("agree").and_then(|v| v.as_bool()))?,
            "room_next" => self.tools.rooms.next(&pki, &id, &s("message"), &s("result"), &crate::profiles::ids(args.get("pass")), now)?,
            "room_wait" => self.tools.rooms.wait(&pki, &id, args.get("minutes").and_then(|v| v.as_u64()).unwrap_or(5), now)?,
            "room_invite" => {
                let peers = self.peer_cas(true);
                let who = s("who");
                let person = args.get("person").and_then(|v| v.as_bool()).unwrap_or(false);
                let member = args.get("member").and_then(|v| v.as_bool()).unwrap_or(false);
                let bia = peers.of.iter().find(|(n, _)| !person && n.eq_ignore_ascii_case(&who)).map(|(n, c)| (n.clone(), c.clone()));
                if let Some((name, ca)) = bia.as_ref().filter(|_| member) {
                    let p = self.tools.dream.profiles.lock().unwrap();
                    if !p.authority.colleague_names().contains(name) {
                        bail!("{name} is no colleague: ask for an opinion (without member)");
                    }
                    if let Some(n) = p.authority.kept_from(&self.tools.rooms.entries(&id), std::slice::from_ref(ca))? {
                        bail!("an entry this room is about was not shared with {n}: ask for an opinion (without member)");
                    }
                }
                if bia.is_none() && !person {
                    bail!("{who} is no bia you have a link with ({}). For a person or another agent: person=true, they get a link", peers.of.keys().cloned().collect::<Vec<_>>().join(", "));
                }
                let (name, ca) = bia.unwrap_or((who, String::new()));
                self.tools.rooms.invite(&pki, &id, &ca, &name, member, &s("summary"), &s("question"), now)?
            }
            "room_close" => self.tools.rooms.end(&pki, &id, &s("why"))?,
            "rooms" => (self.tools.rooms.list(&id)?, Default::default()),
            _ => bail!("unknown function {name}"),
        };
        let mut did = did;
        let mut out = out;
        // first: putting up the other pages must not take the new link away
        for l in std::mem::take(&mut did.links) {
            out.push_str(&format!("\n{}", self.room_link(&l)));
        }
        self.room_do(did);
        Ok(out)
    }

    /// Bring the pages of persons in rooms up to date; those without a link yet only when the
    /// model is there to get it (`links`). Returns the new links: (link id, address).
    fn room_pages(&mut self, links: bool) -> Vec<(String, String)> {
        let mut out = vec![];
        for (link, new, page) in self.tools.rooms.pages().into_iter().filter(|(_, new, _)| links || !new) {
            match self.tools.room_page(&link, new, &page) {
                Ok(s) => {
                    self.tools.rooms.page_is_up(&link, &page);
                    if new {
                        out.push((link, s));
                    }
                }
                Err(e) => self.log("system", &format!("page of a room not up to date: {e:#}")),
            }
        }
        out
    }

    /// The link of a person, for the model to pass on.
    fn room_link(&mut self, (room, link, name): &(String, String, String)) -> String {
        match self.room_pages(true).into_iter().find(|(l, _)| l == link) {
            Some((_, s)) => format!("[room {room}] the link for {name}: {s}\nSend it to {name} alone, in a chat you know to be theirs, unchanged, with a word about what it is for. It works once: whoever opens it first is the one who takes part. Lost, or opened by somebody else: room_invite with the same name makes a new one."),
            None => format!("[room {room}] no link for {name}: the web server is not running (web_status). Call room_invite with the same name again when it is."),
        }
    }

    fn decision_call(&mut self, name: &str, args: &Value) -> anyhow::Result<String> {
        use anyhow::bail;
        let now = crate::clock::unix(crate::clock::now());
        let s = |k: &str| crate::dream::redact(args.get(k).and_then(|v| v.as_str()).unwrap_or("").trim());
        let list = |k: &str| crate::profiles::ids(args.get(k));
        let people = |v: Vec<String>| -> anyhow::Result<Vec<String>> {
            v.iter()
                .map(|f| Ok(self.subject_of(f)?.trim_start_matches("contact:").to_string()))
                .collect()
        };
        let id = s("id");
        let out = match name {
            "decision_open" if !id.is_empty() => {
                let d = self.tools.decisions.reopen(&id, &s("question"), now)?;
                format!("{} is open again.\n{}", d.id, d.show())
            }
            "decision_open" => {
                let origin = match s("message_id") {
                    m if m.is_empty() => None,
                    m => Some(self.said_in(&m)?),
                };
                let mut about = people(list("about"))?;
                if about.is_empty() {
                    about.extend(origin.as_ref().map(|o| o.who.clone()).filter(|w| w != crate::tools::ID_ROOT));
                }
                let others: Vec<String> = self.tools.decisions.about(&about).iter().map(|d| format!("- {}: {} ({})", d.id, d.question, if d.own() { "yours".to_string() } else { format!("{}'s; {} asked you", d.owner, d.from) })).collect();
                let d = self.tools.decisions.start(&s("question"), origin, about, &s("plan"), &s("opinion"), now)?;
                let mut out = format!("{} opened. Ask with say(identity=…, channel=…, message=…, decision={:?}), only those who may know.", d.id, d.id);
                if let Some(o) = &d.origin {
                    out.push_str(&format!(" {} waits: do now what holds for them anyway, and for the rest say that you are checking.", o.identity));
                }
                if !others.is_empty() {
                    out.push_str(&format!("\nAlready open about them:\n{}\nThe same question? Then decision_close(id={:?}, same_as=<that id>) and go on there.", others.join("\n"), d.id));
                }
                out
            }
            "decision_set" => {
                let mut heard = vec![];
                for m in list("heard") {
                    heard.push(self.said_in(&m)?);
                }
                let (about, drop) = (people(list("about"))?, people(list("drop"))?);
                self.tools.decisions.set(&id, &s("plan"), &s("opinion"), &s("note"), heard, about, &drop, now)?.show()
            }
            "decision_close" => {
                let same = crate::decisions::clean(&s("same_as"));
                let d = if same.is_empty() {
                    self.tools.decisions.close(&id, &s("decision"), &s("why"), now)?
                } else {
                    if same == crate::decisions::clean(&id) || self.tools.decisions.get(&same).is_none() {
                        bail!("same_as is the id of another decision you know: decisions() lists them");
                    }
                    self.tools.decisions.close(&id, &format!("goes on in {same}"), "the same question", now)?
                };
                let mut out = format!("{} closed: {}.", d.id, d.outcome);
                let hold = s("hold");
                if !hold.is_empty() && same.is_empty() {
                    let peers = self.peer_cas(true);
                    let who: Vec<crate::authority::Who> = d.about.iter().map(|c| self.who_of(&crate::profiles::contact(c), &peers)).filter(|w| !w.root).collect();
                    let scope = crate::authority::Scope::of(&who.iter().collect::<Vec<_>>());
                    let store = self.tools.dream.clone();
                    let (next, todo) = {
                        let mut p = store.profiles.lock().unwrap();
                        p.authority.set_peers(peers.of.clone());
                        p.authority.hold(&d.id, scope, &hold, now)?
                    };
                    self.authority_do(todo);
                    out.push_str(&format!(" They are on hold, here and at your colleagues. {next}"));
                }
                if same.is_empty() && !args.get("private").and_then(|v| v.as_bool()).unwrap_or(false) {
                    match self.share_decision(&d, now) {
                        Ok(true) => out.push_str(" Your colleagues get how it ended by themselves: no need to share it once more."),
                        Ok(false) => {}
                        Err(e) => out.push_str(&format!(" Your colleagues were not told how it ended: {e:#}.")),
                    }
                }
                match &d.origin {
                    Some(o) if same.is_empty() => out.push_str(&format!(
                        " Now tell {}: say(identity={:?}, channel={:?}, message=…, answered=[{:?}]), in your own words, without whom you asked or what they said. It gives nobody a right: what goes beyond their rules needs a rule first, and what is agreed for longer belongs in one (you may set rules for them: rule_set; else ask whoever may).",
                        o.identity, o.identity, o.channel, o.id
                    )),
                    Some(o) => out.push_str(&format!(" {} still waits for the answer from you.", o.identity)),
                    None => {}
                }
                self.sign_in();
                let p = self.tools.dream.profiles.lock().unwrap();
                for c in d.about.iter().take(3) {
                    let subject = crate::profiles::contact(c);
                    out.push_str(&format!("\n{}{}", p.render(&subject, usize::MAX), p.tidy(&subject)));
                }
                drop(p);
                out
            }
            "decisions" if !id.is_empty() => match self.tools.decisions.get(&id) {
                Some(d) => d.show(),
                None => bail!("no decision {id} here"),
            },
            "decisions" => {
                let who = people(list("for"))?;
                self.tools.decisions.list(&who, args.get("all").and_then(|v| v.as_bool()).unwrap_or(false))
            }
            _ => bail!("unknown function {name}"),
        };
        self.sign_in();
        Ok(out)
    }

    /// Background sends that finished since the last look ([sent o17 → …]), as one quiet
    /// `system|outbox` line. Failures come as normal inbound and wake the model instead.
    fn record_outbox_notes(&mut self) {
        let notes = self.tools.outbox.take_notes();
        if notes.is_empty() {
            return;
        }
        let text = notes.join("\n");
        let env = envelope(
            ID_SYSTEM,
            crate::outbox::CH_OUTBOX,
            crate::clock::now(),
            &crate::console::mint_msg_id(),
            &text,
        );
        self.log("system", &text);
        self.push_history(Msg::user(env));
    }

    /// Another bia still writes on a decision of this one that is closed: nobody waits for
    /// anything there, so it wakes no one (two bias could go on forever).
    fn after_the_end(&self, ib: &Inbound) -> bool {
        if ib.identity == ID_SYSTEM || !crate::tools::is_web(&ib.channel) {
            return false;
        }
        let ids = crate::decisions::ids_in(&ib.text);
        !ids.is_empty()
            && ids.iter().all(|i| self.tools.decisions.get(i).is_some_and(|d| d.own() && !d.open()))
            && self.peer_cas(true).of.contains_key(&ib.identity)
    }

    fn record_late(&mut self) {
        for ib in std::mem::take(&mut self.late) {
            self.record_inbound(&ib);
        }
    }

    /// How many messages ignored chats had since the model was last told (at most every
    /// quarter of an hour), as one quiet `system|ignored` line riding with the turn.
    fn record_ignored_note(&mut self) {
        let Some(text) = crate::ignored::note() else {
            return;
        };
        let env = envelope(
            ID_SYSTEM,
            crate::ignored::CH_IGNORED,
            crate::clock::now(),
            &crate::console::mint_msg_id(),
            &text,
        );
        self.log("system", &text);
        self.push_history(Msg::user(env));
    }

    /// Queue a `system|console|…` message for the model (answered at the next turn).
    pub fn system_message(&mut self, text: &str) {
        let env = envelope(
            ID_SYSTEM,
            CH_CONSOLE,
            crate::clock::now(),
            &crate::console::mint_msg_id(),
            text,
        );
        self.log("system", text);
        self.push_history(Msg::user(env));
    }

    fn turn(&mut self, messages: Vec<Inbound>) {
        // everything goes through the queue: by rank, as much as the context takes (queue.rs)
        self.resume = false;
        self.pending.extend(messages);
        let mut messages = self.admit();
        // MCPs started in the background: attach the finished ones before the model reads
        // their job results (callable now, plus their block when it changed)
        self.tools.poll_starts(&mut messages);
        let chats: Vec<String> = messages
            .iter()
            .filter(|ib| crate::tools::chat_bus(&ib.channel).is_some())
            .map(|ib| ib.channel.clone())
            .collect();
        self.tools.set_chat_typing(&chats, true);
        let mut web: Vec<(String, String)> = messages
            .iter()
            .filter(|ib| crate::tools::is_web(&ib.channel) && ib.identity != ID_SYSTEM)
            .map(|ib| (ib.identity.clone(), ib.channel.clone()))
            .collect();
        web.dedup();
        self.tools.set_web_typing(&web, true);
        self.turn_inner(messages);
        self.tools.set_web_typing(&web, false);
        self.tools.set_chat_typing(&chats, false);
    }

    fn turn_inner(&mut self, messages: Vec<Inbound>) {
        // a question about a call written as text ends with its turn
        self.text_calls = None;
        self.tools
            .dream
            .set_ctx(self.ctx_budget(), self.live_tokens());
        self.record_outbox_notes();
        self.record_ignored_note();
        self.record_late();
        // a call is ringing: make room now, while it rings, so no reflection (and the tool
        // reloading after it) stops bia mid-call with the caller in silence
        if messages
            .iter()
            .any(|ib| ib.text.starts_with("[incoming call]"))
            && self.call_needs_room()
        {
            self.tools.pending_reflect.set(true);
        }
        for ib in &messages {
            self.record_inbound(ib);
        }
        // Queued traffic rides with whatever opened this turn (a job result, a console line, …).
        self.collect_inbound();
        let _ = self.deliver_queued();
        self.flush_reads();
        let mut round = 0;
        let mut seen = self.human_seq;
        // the next reply is the model's note after a round limit (after_round_limit)
        let mut status_pending = false;
        // replies cut for repeating themselves (runaway.rs) this turn
        let mut loops = 0u32;
        // the last reply was a call written as text; asking once is no failure
        let mut asked = false;
        // the cloud brain failed and the previous settings took over (once per turn)
        let mut fell_back = false;
        let mut overflows = 0u32;
        // no brain has answered this turn yet: a command that ends it here only delays it
        let mut unheard = true;
        loop {
            // a long task must not keep a dead web server down until its end
            self.tools.reap_dead_mcps();
            if self.pending.iter().any(|ib| console_command(ib).is_some()) {
                self.resume = unheard;
                break;
            }
            self.ensure_room();
            self.refresh_profiles();
            if self.pending.iter().any(|ib| console_command(ib).is_some()) {
                self.resume = unheard;
                break;
            }
            if self.remote.is_some() {
                match self.remote_step() {
                    Ok(Step::Unheard) => {
                        // a blank Enter stops the turn; after a command or an awaited job
                        // it goes on
                        self.resume = self.cut_waiting();
                        break;
                    }
                    Ok(Step::Done) => {
                        unheard = false;
                        asked = false;
                        self.probation = None;
                        self.tools.unanswered.brain_ok();
                        self.note_working_brain();
                        self.told_root_no_brain = false;
                        self.after_step();
                    }
                    Ok(Step::Again(why)) => {
                        unheard = false;
                        self.probation = None;
                        self.tools.unanswered.brain_ok();
                        self.note_working_brain();
                        self.told_root_no_brain = false;
                        self.after_step();
                        let first_ask = why == crate::textcalls::ASKED && !asked;
                        asked = why == crate::textcalls::ASKED;
                        if first_ask {
                            continue;
                        }
                        loops += 1;
                        if loops <= crate::runaway::RETRIES {
                            continue;
                        }
                        self.con.writeln(&self.con.c(
                            RED,
                            "  [the model keeps failing to reply properly; turn stopped]",
                        ));
                        break;
                    }
                    Err(e) => {
                        self.con
                            .writeln(&self.con.c(RED, &format!("\n[brain error: {e:#}]")));
                        // the prompt does not fit: the brain is fine, the context is full.
                        // Reflect and go on, instead of trying other brains with it.
                        if let Some(n) = crate::remote::context_overflow(&format!("{e:#}")) {
                            if overflows < 3 && self.make_room_after_overflow(n) {
                                overflows += 1;
                                continue;
                            }
                        }
                        // First real reply after a switch failed: go back and run the turn again.
                        if let Some(b) = self.probation.take() {
                            let label = self.remote.as_ref().map(|r| r.label()).unwrap_or_default();
                            let restored = self.restore_models(&b);
                            let line = format!("brain {label} failed on its first real reply ({e:#}); the brain before is back ({restored})");
                            self.con.writeln(&self.con.c(GRAY, &format!("  {line}")));
                            self.system_message(&line);
                            // no brain left: the loop's no-brain check falls back further
                            continue;
                        } else if !fell_back {
                            match self.fall_back(&format!("{e:#}")) {
                                Fall::Answers => {
                                    // the brain that worked before answers now; this turn runs again on it
                                    fell_back = true;
                                    continue;
                                }
                                Fall::Cut => {
                                    self.collect_inbound();
                                    self.resume = true;
                                    break;
                                }
                                Fall::NoBrain => {}
                            }
                        }
                        self.tell_brain_error(&format!("{e:#}"));
                        self.save_state(false);
                        self.set_state("idle");
                        return;
                    }
                };
                let last = self.history.last().cloned();
                let calls: Vec<ToolCall> = last
                    .filter(|m| m.role == Role::Assistant)
                    .map(|m| m.tool_calls)
                    .unwrap_or_default();
                if status_pending {
                    status_pending = false;
                    self.finish_status(&calls);
                    let _ = self.deliver_ready(true);
                    continue;
                }
                if calls.is_empty() {
                    if self.deliver_ready(true) > 0 {
                        continue;
                    }
                    break;
                }
                if self.human_seq != seen {
                    // a person's new message came in during this turn: a new task, a new budget
                    seen = self.human_seq;
                    round = 0;
                }
                if !crate::tools::only_say(&calls) {
                    round += 1;
                    if round > self.max_tool_rounds {
                        self.after_round_limit(&calls);
                        status_pending = true;
                        round = 0;
                        let _ = self.deliver_ready(true);
                        continue;
                    }
                }
                self.run_calls(&calls);
                self.after_dream_calls();
                self.after_dream_calls();
                if self.tools.fired_job.get() {
                    // Wait outside for the job; keep queued messages so they arrive with it.
                    if self.deliver_ready(false) > 0 {
                        let _ = self.deliver_queued();
                        continue;
                    }
                    if self.tools.pending_exit.get().is_some() {
                        break;
                    }
                    break;
                }
                if self.deliver_ready(true) > 0 {
                    continue;
                }
                if self.tools.pending_exit.get().is_some() {
                    break;
                }
                continue;
            }
            // no brain loaded (its load check failed, or models.json lists none): find one
            // that works before giving up
            let err = match &self.load_error {
                Some(e) => format!("its check failed: {e}"),
                None => "models.json lists no brain".to_string(),
            };
            let err = err.as_str();
            if !fell_back {
                match self.fall_back(err) {
                    Fall::Answers => {
                        fell_back = true;
                        continue;
                    }
                    Fall::Cut => {
                        self.collect_inbound();
                        self.resume = true;
                        break;
                    }
                    Fall::NoBrain => {}
                }
            }
            self.con.writeln(&self.con.c(RED, "[no brain answers; /model lists them, /call system_model_use sets one]"));
            self.tell_brain_error(err);
            self.save_state(false);
            self.set_state("idle");
            return;
        }
        if !self.job_ready.is_empty() {
            let jobs = std::mem::take(&mut self.job_ready);
            self.pending.splice(0..0, jobs);
        }
        self.save_state(false);
        self.set_state("idle");
    }
}

/// One console line of a model reply. Headings, emphasis, code and links become ANSI.
/// Fenced blocks are dim and not interpreted. `in_fence` flips on a ``` line.
fn render_md_line(line: &str, in_fence: &mut bool, color: bool) -> String {
    let trimmed = line.trim_start();
    if trimmed.starts_with("```") {
        *in_fence = !*in_fence;
        return String::new();
    }
    if *in_fence {
        return if color {
            format!("{GRAY}{line}{CYAN}")
        } else {
            line.to_string()
        };
    }
    let (prefix, rest) = if let Some(text) = trimmed.strip_prefix("# ") {
        ("", text)
    } else if let Some(text) = trimmed.strip_prefix("## ") {
        ("", text)
    } else if let Some(text) = trimmed.strip_prefix("### ") {
        ("", text)
    } else {
        ("", line)
    };
    let heading =
        trimmed.starts_with("# ") || trimmed.starts_with("## ") || trimmed.starts_with("### ");
    let (lead, body) = if !heading {
        if let Some(text) = line.strip_prefix("- ") {
            ("- ", text)
        } else if let Some(text) = line.strip_prefix("* ") {
            ("- ", text)
        } else {
            ("", line)
        }
    } else {
        let indent = line.len() - trimmed.len();
        (&line[..indent], rest)
    };
    let _ = prefix;
    let inner = render_md_inline(body, color);
    if !color {
        return format!("{lead}{inner}");
    }
    if heading {
        format!("{lead}{BOLD}{inner}\x1b[22;36m")
    } else {
        format!("{lead}{inner}")
    }
}

fn render_md_inline(s: &str, color: bool) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = String::new();
    while i < b.len() {
        if b[i] == '`' {
            if let Some(end) = b[i + 1..].iter().position(|&c| c == '`') {
                let code: String = b[i + 1..i + 1 + end].iter().collect();
                if color {
                    out.push_str(YELLOW);
                }
                out.push_str(&code);
                if color {
                    out.push_str(CYAN);
                }
                i += end + 2;
                continue;
            }
        }
        if b[i] == '*' && i + 1 < b.len() && b[i + 1] == '*' {
            if let Some(end) = find_pair(&b[i + 2..], '*') {
                let inner: String = b[i + 2..i + 2 + end].iter().collect();
                if color {
                    out.push_str(BOLD);
                }
                out.push_str(&render_md_inline(&inner, false));
                if color {
                    out.push_str("\x1b[22;36m");
                }
                i += end + 4;
                continue;
            }
        }
        if b[i] == '[' {
            if let Some((text, url, n)) = take_link(&b[i..]) {
                if color {
                    out.push_str("\x1b[4m");
                }
                out.push_str(&text);
                if color {
                    out.push_str("\x1b[24m");
                    out.push_str(GRAY);
                }
                out.push(' ');
                out.push_str(&url);
                if color {
                    out.push_str(CYAN);
                }
                i += n;
                continue;
            }
        }
        if (b[i] == '*' || b[i] == '_') && (i + 1 >= b.len() || b[i + 1] != b[i]) {
            let mark = b[i];
            if let Some(end) = b[i + 1..].iter().position(|&c| c == mark) {
                let inner: String = b[i + 1..i + 1 + end].iter().collect();
                if !inner.is_empty() && !inner.contains(mark) {
                    if color {
                        out.push_str("\x1b[3m");
                    }
                    out.push_str(&inner);
                    if color {
                        out.push_str("\x1b[23;36m");
                    }
                    i += end + 2;
                    continue;
                }
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

fn find_pair(s: &[char], mark: char) -> Option<usize> {
    let mut i = 0;
    while i + 1 < s.len() {
        if s[i] == mark && s[i + 1] == mark {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn take_link(s: &[char]) -> Option<(String, String, usize)> {
    if s.first() != Some(&'[') {
        return None;
    }
    let close = s.iter().position(|&c| c == ']')?;
    if close < 2 || s.get(close + 1) != Some(&'(') {
        return None;
    }
    let end = s[close + 2..].iter().position(|&c| c == ')')?;
    let text: String = s[1..close].iter().collect();
    let url: String = s[close + 2..close + 2 + end].iter().collect();
    if text.is_empty() || url.is_empty() {
        return None;
    }
    Some((text, url, close + 2 + end + 1))
}

/// Streams text to the console but hides tool-call markup (and any partial marker at the end)
/// and reasoning blocks.
struct Printer {
    con: Arc<Console>,
    marker: &'static str,
    buf: String,
    hidden: bool,
    printed_any: bool,
    thinking: bool,
    /// inside reasoning that a remote API streams apart from the reply text
    remote_thought: bool,
    think_chars: usize,
    show_thinking: bool,
    /// incomplete output line, rendered as markdown when it ends
    md_buf: String,
    in_fence: bool,
}

const THINK_END: &str = "</think>";
/// The idle wait wakes this often to finish the night's work (pruning, the calendar spine).
const DREAM_IDLE_SECS: u64 = 30;

impl Printer {
    fn new(
        con: Arc<Console>,
        marker: &'static str,
        show_thinking: bool,
        start_thinking: bool,
    ) -> Printer {
        let p = Printer {
            con,
            marker,
            buf: String::new(),
            hidden: false,
            printed_any: false,
            thinking: start_thinking,
            remote_thought: false,
            think_chars: 0,
            show_thinking,
            md_buf: String::new(),
            in_fence: false,
        };
        if start_thinking {
            p.con.write(&p.con.c(
                GRAY,
                if show_thinking {
                    "\n~ "
                } else {
                    "\n  thinking"
                },
            ));
        }
        p
    }
    /// Reasoning text, streamed in gray on the console (never to web chats).
    fn emit_thought(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        self.think_chars += s.chars().count();
        if self.show_thinking {
            self.con.write(&self.con.c(GRAY, s));
        } else if self.think_chars % 200 < s.chars().count() {
            self.con.write(&self.con.c(GRAY, "."));
        }
    }
    fn push_thought(&mut self, piece: &str) {
        if !self.remote_thought {
            if piece.trim().is_empty() {
                return;
            }
            self.remote_thought = true;
            self.think_chars = 0;
            self.con.write(&self.con.c(
                GRAY,
                if self.show_thinking {
                    "\n~ "
                } else {
                    "\n  thinking"
                },
            ));
        }
        self.emit_thought(piece);
    }
    /// Close a remote reasoning block once the reply (or the end) arrives.
    fn end_remote_thought(&mut self) {
        if self.remote_thought {
            self.remote_thought = false;
            let n = self.think_chars;
            self.con
                .write(&self.con.c(GRAY, &format!("\n  (thought for {n} chars)\n")));
        }
    }
    fn push(&mut self, piece: &str) {
        if self.hidden {
            return;
        }
        if !piece.is_empty() {
            self.end_remote_thought();
        }
        self.buf.push_str(piece);
        loop {
            if self.thinking {
                if let Some(j) = self.buf.find(THINK_END) {
                    let thought = self.buf[..j].to_string();
                    self.emit_thought(&thought);
                    self.buf.drain(..j + THINK_END.len());
                    self.thinking = false;
                    let n = self.think_chars;
                    self.con
                        .write(&self.con.c(GRAY, &format!("\n  (thought for {n} chars)\n")));
                    continue;
                }
                // stream everything except a possible partial "</think>" at the end
                let keep = (1..THINK_END.len())
                    .rev()
                    .find(|&k| self.buf.ends_with(&THINK_END[..k]))
                    .unwrap_or(0);
                let cut = self.buf.len() - keep;
                if cut > 0 {
                    let t = self.buf[..cut].to_string();
                    self.emit_thought(&t);
                    self.buf.drain(..cut);
                }
                return;
            }
            let trimmed = self.buf.trim_start();
            if let Some(i) = trimmed.find("<think>") {
                let head = trimmed[..i].to_string();
                let off = self.buf.len() - trimmed.len() + i + 7;
                self.emit(&head);
                self.buf.drain(..off);
                self.thinking = true;
                self.think_chars = 0;
                self.con.write(&self.con.c(
                    GRAY,
                    if self.show_thinking {
                        "\n~ "
                    } else {
                        "\n  thinking"
                    },
                ));
                continue;
            }
            break;
        }
        if let Some(i) = self.buf.find(self.marker) {
            let head = self.buf[..i].to_string();
            self.emit(&head);
            self.hidden = true;
            self.buf.clear();
            return;
        }
        let keep = (1..self.marker.len())
            .rev()
            .find(|&k| self.buf.ends_with(&self.marker[..k]))
            .unwrap_or(0);
        let cut = self.buf.len() - keep;
        if cut > 0 {
            let head = self.buf[..cut].to_string();
            self.emit(&head);
            self.buf.drain(..cut);
        }
    }
    fn emit(&mut self, s: &str) {
        let s = s.replace("<|im_end|>", "");
        let s = if self.printed_any {
            s
        } else {
            s.trim_start().to_string()
        };
        if s.is_empty() {
            return;
        }
        if !self.printed_any {
            // cyan arrow, cyan text
            self.con.write(&format!(
                "\n{} {}",
                self.con.c(BCYAN, "<-"),
                if self.con.color { CYAN } else { "" }
            ));
            self.printed_any = true;
        }
        self.write_md(&s);
    }
    fn write_md(&mut self, s: &str) {
        self.md_buf.push_str(s);
        while let Some(i) = self.md_buf.find('\n') {
            let line: String = self.md_buf.drain(..=i).collect();
            let (text, nl) = line.split_at(line.len() - 1);
            let rendered = render_md_line(text, &mut self.in_fence, self.con.color);
            self.con.write(&rendered);
            self.con.write(nl);
        }
    }
    fn flush_md(&mut self) {
        if self.md_buf.is_empty() {
            return;
        }
        let line = std::mem::take(&mut self.md_buf);
        let rendered = render_md_line(&line, &mut self.in_fence, self.con.color);
        self.con.write(&rendered);
    }
    fn flush(&mut self) {
        self.end_remote_thought();
        if !self.hidden && !self.buf.is_empty() {
            let b = std::mem::take(&mut self.buf);
            self.emit(&b);
        }
        self.flush_md();
        if self.printed_any {
            self.con.write(RESET);
        }
    }
}

fn first_line(s: &str) -> String {
    let l = s.lines().next().unwrap_or("");
    if l.len() > 90 {
        format!("{}...", trunc_bytes(l, 90))
    } else {
        l.to_string()
    }
}

/// Truncate to at most `max` bytes without splitting a UTF-8 char (e.g. '—').
fn trunc_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        s
    } else {
        &s[..s.floor_char_boundary(max)]
    }
}

/// Who the messages of a span are from: envelopes only. A tool's output or bia's own words are
/// not (whole profiles and file texts once went into the memory as "identities").
fn span_identities(span: &[Msg]) -> Vec<String> {
    let mut v = vec![];
    for m in span.iter().filter(|m| m.role == Role::User) {
        let f: Vec<&str> = m.content.splitn(6, '|').collect();
        if f.len() == 6 && !f[0].is_empty() && !f[0].contains('\n') && !v.iter().any(|x| x == f[0]) {
            v.push(f[0].to_string());
        }
    }
    v
}

fn span_tools(span: &[Msg]) -> Vec<String> {
    let mut v = vec![];
    for m in span {
        if m.role == Role::Tool && !m.name.is_empty() && !v.iter().any(|x| x == &m.name) {
            v.push(m.name.clone());
        }
        for c in &m.tool_calls {
            if !v.iter().any(|x| x == &c.name) {
                v.push(c.name.clone());
            }
        }
    }
    v
}

pub fn human_count(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.1}B", n as f64 / 1e9)
    } else {
        format!("{:.0}M", n as f64 / 1e6)
    }
}

#[cfg(test)]
mod channel_tests {
    use super::*;

    fn ib(identity: &str, channel: &str, text: &str) -> Inbound {
        Inbound {
            identity: identity.into(),
            channel: channel.into(),
            issued: std::time::SystemTime::now(),
            id: "b1".into(),
            text: text.into(),
            sender: String::new(),
            group: false,
        }
    }

    #[test]
    fn only_the_physical_console_is_local() {
        assert!(local_channel("console"));
        for ch in ["web", "web:trip", "telegram:1", "whatsapp:420", "schedule"] {
            assert!(!local_channel(ch), "{ch}");
        }
    }

    #[test]
    fn console_call_arguments() {
        let int = serde_json::json!({"type": "integer"});
        assert_eq!(parse_arg("  ", &int), Ok(None));
        assert_eq!(parse_arg("4096", &int), Ok(Some(Value::from(4096))));
        assert!(parse_arg("lots", &int).is_err());
        let b = serde_json::json!({"type": "boolean"});
        assert_eq!(parse_arg("yes", &b), Ok(Some(Value::Bool(true))));
        let s = serde_json::json!({"type": "string"});
        assert_eq!(
            parse_arg(" sk-or-1 ", &s),
            Ok(Some(Value::from(" sk-or-1 ")))
        );
        let e = serde_json::json!({"type": "string", "enum": ["user", "agent"]});
        assert!(parse_arg("root", &e).is_err());
        let arr = serde_json::json!({"type": "array"});
        assert_eq!(
            parse_arg("a, b", &arr),
            Ok(Some(serde_json::json!(["a", "b"])))
        );
        assert_eq!(
            parse_arg("[1,2]", &arr),
            Ok(Some(serde_json::json!([1, 2])))
        );
        let m =
            masked_args(&serde_json::json!({"provider": "openrouter", "api_key": "sk-or-secret"}));
        assert!(m.contains("openrouter") && !m.contains("secret"), "{m}");
        assert!(is_model_tool("system_model_back") && !is_model_tool("system_app_link"));
        let n = fallback_notice(
            "#2 openrouter/z-ai/glm-5",
            "anthropic claude-opus-5-5",
            "HTTP 401\n  invalid x-api-key",
            &[],
            "cloud brain openrouter z-ai/glm-5",
            &[],
        );
        assert!(n.starts_with("Brain switched to #2 openrouter/z-ai/glm-5: the brain anthropic claude-opus-5-5 stopped working with error: HTTP 401 invalid x-api-key. Now answering"), "{n}");
        assert!(
            n.contains("Now answering: cloud brain openrouter z-ai/glm-5.")
                && n.contains("Tell root")
                && n.contains("model_back"),
            "{n}"
        );
        let n = fallback_notice(
            "#4 deepseek/deepseek-chat",
            "a",
            "e",
            &["previous: fails\n with this conversation (429)".into()],
            "local model q",
            &[(3, "openrouter/old".into(), 12, "HTTP 401\n key revoked".into())],
        );
        assert!(
            n.contains("to #4 deepseek/deepseek-chat:")
                && n.contains("Also failed: previous: fails with this conversation (429)."),
            "{n}"
        );
        assert!(
            n.contains("Brains that keep failing: #3 openrouter/old (12 failures in a row, last: HTTP 401 key revoked)")
                && n.contains("model_delete"),
            "{n}"
        );
        assert!(fallback_notice("previous", "a", &"x".repeat(5000), &[], "b", &[]).len() < 1200);
        let m = no_brain_message("openai/route-llm", "HTTP 500:\n Empty response", &["previous: unreachable".into()]);
        assert!(
            m.contains("no brain answers") && m.contains("openai/route-llm fails: HTTP 500: Empty response")
                && m.contains("Saved brains tried as well: previous: unreachable"),
            "{m}"
        );
    }

    #[test]
    fn slash_commands_only_on_the_console() {
        assert_eq!(
            console_command(&ib("root", "console", "/status")),
            Some("status")
        );
        // root on web is a person in a chat: "/status" is a message for the model
        assert_eq!(console_command(&ib("root", "web", "/status")), None);
        assert_eq!(console_command(&ib("root", "web:x", "/reboot")), None);
        assert_eq!(console_command(&ib("alex", "telegram:5", "/forget")), None);
    }

    #[test]
    fn console_lines_pass_waiting_chats() {
        let con = Console::for_test();
        for (who, ch, text) in [
            ("alex", "telegram:5", "hi"),
            ("root", "console", ""),
            ("root", "console", "/call f"),
            ("root", "console", "value"),
        ] {
            con.push_inbound(ib(who, ch, text));
        }
        let cmd = |ib: &Inbound| console_command(ib).is_some();
        assert!(con.any_waiting(cmd));
        con.drain(); // only the empty line goes
        assert_eq!(con.read_line().as_deref(), Some("/call f"));
        assert!(!con.any_waiting(cmd));
        assert_eq!(con.read_line().as_deref(), Some("value"));
        assert_eq!(con.try_read_inbound().unwrap().channel, "telegram:5");
        assert!(con.try_read_inbound().is_none());
    }

    #[test]
    fn mistyped_functions_find_their_neighbours() {
        let all = ["set_model_system", "system_model_use", "system_model_back", "system_wifi", "chrome_open"];
        assert_eq!(near_names("model_", &all), ["set_model_system", "system_model_use", "system_model_back"]);
        assert_eq!(near_names("system_model_pick", &all), ["system_model_use", "system_model_back", "set_model_system"]);
        assert!(near_names("xyz", &all).is_empty());
    }

    #[test]
    fn web_messages_are_tracked_like_any_bus() {
        assert!(needs_answer(&ib("root", "web", "/status")));
        assert!(needs_answer(&ib("alex", "web:trip", "hi")));
        assert!(
            needs_answer(&ib("fred", "web", "can you check?")),
            "another bia talks like anyone"
        );
        assert!(!needs_answer(&ib("root", "console", "hi")));
        assert!(!needs_answer(&ib("system", "web", "[call ended]")));
    }

    #[test]
    fn a_blank_web_message_does_not_stop_generation() {
        let con = Console::for_test();
        let queued = std::cell::RefCell::new(vec![]);
        con.push_inbound(ib("root", "web", ""));
        assert!(
            keep_generating(&con, &queued, true),
            "web is not the console's Enter key"
        );
        con.push_inbound(ib("root", "console", ""));
        assert!(
            !keep_generating(&con, &queued, true),
            "blank Enter on the console stops"
        );
        con.push_inbound(ib("root", "web", "/reboot"));
        assert!(
            keep_generating(&con, &queued, true),
            "a web slash line is just queued"
        );
        assert_eq!(queued.borrow().len(), 2);
    }
}

/// Root writes it here, but backups made as user bia must read it: hand it to the owner of
/// `files` (the agent gives all of /home/bia to bia at boot anyway).
pub(crate) fn own_like_files(p: &std::path::Path, files: &std::path::Path) {
    use std::os::unix::fs::MetadataExt;
    if let Ok(m) = std::fs::metadata(files) {
        let _ = std::os::unix::fs::chown(p, Some(m.uid()), Some(m.gid()));
    }
}

fn sampling_line(s: &crate::config::SamplingCfg) -> String {
    format!(
        "temperature {} top_p {} top_k {} min_p {} repeat_penalty {} repeat_last_n {}",
        s.temperature, s.top_p, s.top_k, s.min_p, s.repeat_penalty, s.repeat_last_n
    )
}

#[cfg(test)]
mod for_ids_tests {
    use super::*;
    use crate::jobs::ForMsg;
    use crate::unanswered::Set;
    use serde_json::json;

    #[test]
    fn the_learned_rate_never_counts_more_than_the_brain_did() {
        let whole = |rate: f64, est: usize| (est as f64 * rate).ceil() as usize;
        // a small growth that cost many tokens (2026-12-31: reflected at 111k of 131k)
        let r = learned_rate(1.1, (109_133, 82_000), 110_742, 82_600, 9_000);
        assert!(whole(r, 82_600) <= 110_742 - 9_000 + 1, "{r}");
        // the same with no growth to learn from: an older rate too high for this history
        let r = learned_rate(3.0, (0, 0), 60_000, 40_000, 9_000);
        assert!(whole(r, 40_000) <= 60_000 - 9_000 + 1, "{r}");
        // an ordinary growth is learned as it is, a fixed part of the server's own left out
        let r = learned_rate(1.0, (50_000, 20_000), 51_300, 21_000, 9_000);
        assert!((r - 1.3).abs() < 1e-9, "{r}");
        // text that costs much from the start stays counted high
        let r = learned_rate(1.0, (30_000, 9_000), 32_000, 10_000, 9_000);
        assert!((r - 2.0).abs() < 1e-9, "{r}");
        // nothing to go by
        assert_eq!(learned_rate(1.2, (0, 0), 9_500, 0, 9_000), 1.2);
        assert!(learned_rate(1.2, (0, 0), 5_000, 4_000, 9_000) >= 0.5);
    }

    #[test]
    fn one_reflection_is_not_folded_into_itself() {
        let stub = |id: &str, b: &str| Msg::user(format!("system|console|a|b|x|reflection a .. b [id={id} category=facts depth=0 bundle={b}]\nx"));
        assert!(!super::worth_folding(&[stub("r1", "b1"), stub("r2", "b1")]));
        assert!(super::worth_folding(&[stub("r1", "b1"), stub("r2", "b2")]));
        assert!(super::worth_folding(&[stub("n1", "calendar"), stub("n2", "calendar")]));
    }

    #[test]
    fn a_plain_reflection_names_people_and_no_tool_output() {
        let span = [
            Msg::user("Anna|telegram:5|a|b|1|hello".into()),
            Msg::tool("discover".into(), "c1".into(), "contacts — [profile contact:anna v5]\nrules: x (system|profile)".into()),
            Msg::user("no envelope".into()),
            Msg::user("Anna|telegram:5|a|b|2|again".into()),
        ];
        assert_eq!(super::span_identities(&span), ["Anna"]);
    }

    #[test]
    fn a_rewritten_context_keeps_the_newest_profile_of_those_still_in_it() {
        let note = |t: &str| Msg::user(format!("system|profile|a|b|x|{t}"));
        let mut h = vec![
            note("[profile everyone v1] General"),
            note("[profile contact:anna v2] Anna"),
            Msg::user("Anna|telegram:5|a|b|1|[profile contact:ben v9] said by her".into()),
            note("[profile contact:ben v3+a1b2c3] Ben, whose messages are gone"),
            note("[profile everyone v4] General, newer"),
            note("[profile contact:anna v5] Anna, newer"),
            note("New contact Eve (telegram:8); no profile of their own yet."),
        ];
        let here = ["everyone", "contact:anna"].map(String::from).into();
        super::stale_profiles(&mut h, &here);
        let left: Vec<&str> = h.iter().map(|m| m.content.split('|').nth(5).unwrap()).collect();
        assert_eq!(left, [
            "[profile contact:ben v9] said by her",
            "[profile everyone v4] General, newer",
            "[profile contact:anna v5] Anna, newer",
            "New contact Eve (telegram:8); no profile of their own yet.",
        ]);
        assert!(!super::is_profile_note(&h[0]) && super::is_profile_note(&h[1]));
    }

    #[test]
    fn big_reflections_are_folded_before_a_small_tail() {
        let m = |n: usize| Msg::user("x".repeat(n));
        let stubs: Vec<Msg> = (0..20).map(|_| m(2000)).collect();
        assert!(spine_outweighs(&stubs, &[m(500), m(9000)]));
        assert!(!spine_outweighs(&stubs[..2], &[m(500), m(9000)]));
    }

    fn fm(id: &str, ch: &str, who: &str) -> ForMsg {
        ForMsg {
            id: id.into(),
            channel: ch.into(),
            identity: who.into(),
        }
    }

    #[test]
    fn for_ids_is_taken_out_of_the_call() {
        let mut a = json!({"command": "ls", "for_ids": ["m1"]});
        assert_eq!(take_for_ids(&mut a), Some(json!(["m1"])));
        assert_eq!(a, json!({"command": "ls"}));
        let mut w = json!({"call": "bash", "arguments": {"command": "ls", "for_ids": "m2"}});
        assert_eq!(take_for_ids(&mut w), Some(json!("m2")));
        assert_eq!(w, json!({"call": "bash", "arguments": {"command": "ls"}}));
        let mut none = json!({"command": "ls"});
        assert_eq!(take_for_ids(&mut none), None);
        assert_eq!(
            crate::tools::without_for_ids(&json!({"q": 1, "for_ids": []})),
            json!({"q": 1})
        );
    }

    #[test]
    fn call_markers() {
        assert_eq!(call_state("[call ready]"), Some(true));
        assert_eq!(call_state("[call started] (they called you)"), Some(true));
        assert_eq!(call_state("[call ended] (2m)"), Some(false));
        assert_eq!(call_state("[missed call] from +34"), Some(false));
        assert_eq!(call_state("[speech en] call me later"), None);
        assert_eq!(call_state("[incoming call] from +34"), None);
    }

    /// One person's burst: a call without for_ids works for all their open messages in
    /// that chat; someone else's open messages there are not taken along.
    #[test]
    fn default_is_the_last_writers_open_messages() {
        let mut s = Set::mem();
        s.add_msg("1", "telegram:-5", "anna", 0, true, "");
        s.add_msg("2", "telegram:-5", "anna", 1, true, "");
        s.add_msg("3", "telegram:-5", "ben", 2, true, "");
        let turn = TurnFor::Chat {
            identity: "anna".into(),
            channel: "telegram:-5".into(),
        };
        let got = resolve_for(&s, Some(&turn), None);
        assert_eq!(
            got,
            [
                fm("1", "telegram:-5", "anna"),
                fm("2", "telegram:-5", "anna")
            ]
        );
        assert!(resolve_for(&s, None, None).is_empty());
    }

    /// Explicit ids: several people for one task, the turn's chat first for ids that
    /// repeat across chats, unknown or closed ids dropped, [] = bia's own work.
    #[test]
    fn explicit_ids_resolve() {
        let mut s = Set::mem();
        s.add_msg("12", "telegram:-5", "anna", 0, true, "");
        s.add_msg("16", "telegram:-5", "ben", 1, true, "");
        s.add_msg("12", "whatsapp:9", "carl", 2, false, "");
        let turn = TurnFor::Chat {
            identity: "ben".into(),
            channel: "telegram:-5".into(),
        };
        let got = resolve_for(&s, Some(&turn), Some(&json!(["12", "16", "nope"])));
        assert_eq!(
            got,
            [
                fm("12", "telegram:-5", "anna"),
                fm("16", "telegram:-5", "ben")
            ]
        );
        // a string list and a single number work too
        assert_eq!(
            resolve_for(&s, Some(&turn), Some(&json!("12, 16"))).len(),
            2
        );
        assert_eq!(
            resolve_for(&s, Some(&turn), Some(&json!(16))),
            [fm("16", "telegram:-5", "ben")]
        );
        assert!(resolve_for(&s, Some(&turn), Some(&json!([]))).is_empty());
    }

    /// After a job result, the next calls work for that job's people, as long as their
    /// messages are open.
    #[test]
    fn job_turn_carries_its_people() {
        let mut s = Set::mem();
        s.add_msg("m1", "web", "root", 0, false, "");
        let turn = TurnFor::Msgs(vec![fm("m1", "web", "root"), fm("gone", "web", "root")]);
        assert_eq!(
            resolve_for(&s, Some(&turn), None),
            [fm("m1", "web", "root")]
        );
        s.on_reply("web", &["m1".into()], 5);
        assert!(resolve_for(&s, Some(&turn), None).is_empty());
    }

    #[test]
    fn job_result_names_who_and_asks_for_a_late_status() {
        let mut s = Set::mem();
        s.add_msg("m12", "telegram:-5", "anna", 100, true, "");
        let msgs = vec![fm("m12", "telegram:-5", "anna")];
        // soon after the message: who it is for, nothing to do yet
        let n = for_note(&mut s, msgs.clone(), 110);
        assert_eq!(n, "\n[for m12 (anna on telegram:-5)]");
        // the status is due at 20s: the first result asks for it...
        let n = for_note(&mut s, msgs.clone(), 125);
        assert!(n.contains("telegram:-5 has heard nothing for 25s: before the next step, say a short status there"), "{n}");
        // ...and a second result, or the reminder, a moment later do not ask again
        assert!(!for_note(&mut s, msgs.clone(), 126).contains("heard nothing"));
        assert!(
            s.check(126).nudge.is_empty(),
            "asking in a job result counts as the reminder"
        );
        // answered: nothing to note
        s.on_reply("telegram:-5", &["m12".into()], 132);
        assert_eq!(for_note(&mut s, msgs, 140), "");
    }

    /// In a call nothing is asked while bia speaks; the 10 s count from when it finished.
    #[test]
    fn nothing_is_asked_over_bias_own_words() {
        let mut s = Set::mem();
        s.set_call("phone:+1", true, 0);
        s.add_msg("p1", "phone:+1", "alex", 100, false, "en");
        let msgs = vec![fm("p1", "phone:+1", "alex")];
        s.speaking_started("phone:+1", 103);
        let n = for_note(&mut s, msgs.clone(), 112);
        assert!(!n.contains("heard nothing"), "{n}");
        assert!(
            n.contains(
                "still speaking into the call on phone:+1: wait for [you finished speaking]"
            ),
            "{n}"
        );
        assert!(
            s.check(112).nudge.is_empty() && s.check(112).fallback.is_empty(),
            "no reminder, no fallback while speaking"
        );
        // finished at 115: due 10s later, not before
        s.speaking_done("phone:+1", 115);
        assert!(!for_note(&mut s, msgs.clone(), 124).contains("heard nothing"));
        let n = for_note(&mut s, msgs.clone(), 125);
        assert!(
            n.contains("phone:+1 has heard nothing for 10s (in a voice call)"),
            "{n}"
        );
        assert!(
            speech_done("[you finished speaking]")
                && speech_done("[voice cancelled]")
                && speech_done("[voice failed: x]")
                && speech_done("[interrupted: they started talking while you were speaking]")
        );
        // a call wants a quarter of the context free, at least 8k (never more than all of it)
        assert_eq!(call_reserve(128_000), 32_000);
        assert_eq!(call_reserve(16_000), 8_192);
        assert_eq!(call_reserve(4_000), 4_000);
        assert_eq!(
            crate::unanswered::think_text("ru-RU"),
            "Минутку, мне нужно подумать."
        );
        assert_eq!(
            crate::unanswered::think_text(""),
            "One moment, please, let me think."
        );
        assert!(!speech_done("[speech en] done"));
    }
}
