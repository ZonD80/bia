//! `models.json`: every brain bia can think with, in one ordered list.
//!
//! A brain is one entry: the API it speaks (`openai` chat completions, `anthropic` Messages,
//! `chatgpt` Responses with a ChatGPT sign-in), its address, key, model ID and context. Cloud
//! providers, root's home computer (bllm), bia's own local model (llama-server on 127.0.0.1)
//! and any other API (a proxy, Strata, vLLM, LiteLLM) are all entries alike. The first entry is
//! the brain; the others are the fallbacks, tried in order when it fails. There is no on/off:
//! switching brains moves an entry to the top.
//!
//! Provider names (openrouter, deepseek, …) are presets that fill `api` and `base_url`; an
//! entry keeps one as a label. Older files (`fmm.json`: a single object with `provider` and
//! `enabled`) are read as one entry.
//!
//! Shared by the agent, its MCPs and bia-deploy (desktop, phone, the rescue installer).
mod keys;
pub use keys::*;
#[cfg(feature = "detect")]
pub mod detect;
pub mod defaults;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

/// In bia's `files/state/`.
pub const FILE: &str = "models.json";
/// What bia-deploy writes on a new disk's ESP; bia moves it into its state at first start.
pub const ESP_REL: &str = "EFI/bia/models.json";
/// The ESP file written by bia-deploy before 2.9.0 (one `fmm.json` object).
pub const ESP_OLD_REL: &str = "EFI/bia/fmm.json";
/// QEMU fw_cfg item for tests (`-fw_cfg name=opt/bia/models.json,file=…`).
pub const QEMU_ITEM: &str = "opt/bia/models.json";
/// Context budget when an entry names none.
pub const DEFAULT_CTX: u32 = 131_072;

/// `openai`: OpenAI-style chat completions (most APIs). `anthropic`: the Messages API.
/// `chatgpt`: the Responses API with the ChatGPT sign-in kept in [`Models::chatgpt`].
pub const APIS: &[&str] = &["openai", "anthropic", "chatgpt"];

pub struct Preset {
    pub provider: &'static str,
    pub api: &'static str,
    pub base_url: &'static str,
    pub default_model: &'static str,
}

/// Known providers. Their keys are told apart by format (see bia-deploy), so a key alone
/// picks the preset; any other API needs its address.
pub const PRESETS: &[Preset] = &[
    Preset { provider: "openrouter", api: "openai", base_url: "https://openrouter.ai/api/v1", default_model: "deepseek/deepseek-v4.1-flash-1214" },
    Preset { provider: "openai", api: "openai", base_url: "https://api.openai.com/v1", default_model: "gpt-5" },
    Preset { provider: "anthropic", api: "anthropic", base_url: "https://api.anthropic.com", default_model: "claude-opus-4-6" },
    Preset { provider: "gemini", api: "openai", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", default_model: "gemini-4-argon" },
    Preset { provider: "xai", api: "openai", base_url: "https://api.x.ai/v1", default_model: "grok-4.6" },
    Preset { provider: "deepseek", api: "openai", base_url: "https://api.deepseek.com/v1", default_model: "deepseek-chat" },
    // International (Singapore) endpoint; mainland China keys carry their own base_url.
    Preset { provider: "qwen", api: "openai", base_url: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1", default_model: "qwen-max" },
    Preset { provider: "chatgpt", api: "chatgpt", base_url: "https://api.openai.com/v1", default_model: "gpt-5" },
];

/// The preset a provider name (or alias) stands for.
pub fn preset(provider: &str) -> Option<&'static Preset> {
    let p = match provider.trim().to_ascii_lowercase().as_str() {
        "claude" => "anthropic".to_string(),
        "google" => "gemini".to_string(),
        p => p.to_string(),
    };
    PRESETS.iter().find(|x| x.provider == p)
}

fn port_env(var: &str, default: u16) -> u16 {
    std::env::var(var)
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

/// Where the web MCP serves root's home computer (bllm): `BIA_BLLM_PORT`, 4792.
pub fn bllm_url() -> String {
    format!("http://127.0.0.1:{}/v1", port_env("BIA_BLLM_PORT", 4792))
}

/// Port of bia's own local model (llama-server): `BIA_LOCAL_PORT`, 4793.
pub fn local_port() -> u16 {
    port_env("BIA_LOCAL_PORT", 4793)
}

pub fn local_url() -> String {
    format!("http://127.0.0.1:{}/v1", local_port())
}

/// A ChatGPT sign-in (Login with ChatGPT): the plan pays; bia rotates the tokens.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct ChatGptAuth {
    pub client_id: String,
    /// This machine's stable host ID (bia replaces the flasher's when seeding).
    pub host_id: String,
    pub access_token: String,
    pub refresh_token: String,
    #[serde(default)]
    pub id_token: String,
    /// Unix seconds.
    pub expires_at: u64,
    #[serde(default)]
    pub refreshed_at: u64,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub scopes: Vec<String>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

fn is_zero32(n: &u32) -> bool {
    *n == 0
}

/// One brain.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Entry {
    /// A label: the preset it came from (openrouter, anthropic, chatgpt, …), `bllm` (root's
    /// home computer), `local` (bia's own GGUF), or empty for any other API.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub provider: String,
    /// openai | anthropic | chatgpt.
    #[serde(default)]
    pub api: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub model: String,
    /// Context budget in tokens; 0 = [`DEFAULT_CTX`].
    #[serde(default, skip_serializing_if = "is_zero32")]
    pub ctx: u32,
    /// bia's own local model: the GGUF that bia runs with llama-server at `base_url`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub gguf: String,
    /// Failed attempts in a row (the fallback counts them), the last error and when.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub fails: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_error: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failed_at: u64,
    /// When it last answered (Unix seconds); 0 = never yet.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub worked_at: u64,
}

impl Entry {
    /// Fill `api`, `base_url` and `model` from the provider preset where they are empty, and
    /// check the result. An entry with no preset needs `api` and `base_url`.
    pub fn normalize(&mut self) -> Result<(), String> {
        self.provider = self.provider.trim().to_ascii_lowercase();
        match self.provider.as_str() {
            "claude" => self.provider = "anthropic".into(),
            "google" => self.provider = "gemini".into(),
            _ => {}
        }
        self.api = self.api.trim().to_ascii_lowercase();
        self.base_url = api_base(&self.base_url);
        self.api_key = self.api_key.trim().to_string();
        self.model = self.model.trim().to_string();
        if let Some(p) = preset(&self.provider) {
            if self.api.is_empty() {
                self.api = p.api.into();
            }
            if self.base_url.is_empty() {
                self.base_url = p.base_url.into();
            }
            if self.model.is_empty() {
                self.model = p.default_model.into();
            }
        }
        match self.provider.as_str() {
            "bllm" => {
                if self.api.is_empty() {
                    self.api = "openai".into();
                }
                if self.model.is_empty() {
                    // the home computer's first model (the web MCP fills it in)
                    self.model = "default".into();
                }
            }
            "local" => {
                if self.api.is_empty() {
                    self.api = "openai".into();
                }
                if self.base_url.is_empty() {
                    self.base_url = local_url();
                }
            }
            _ => {}
        }
        if self.api.is_empty() {
            self.api = "openai".into();
        }
        if !APIS.contains(&self.api.as_str()) {
            return Err(format!("api must be one of {}, not {}", APIS.join(", "), self.api));
        }
        if self.base_url.is_empty() && self.provider != "bllm" {
            return Err(format!(
                "{} needs base_url, the address of its API",
                if self.provider.is_empty() { "a brain with no provider" } else { &self.provider }
            ));
        }
        if !self.base_url.is_empty()
            && !self.base_url.starts_with("http://")
            && !self.base_url.starts_with("https://")
        {
            self.base_url = format!("https://{}", self.base_url);
        }
        if self.model.is_empty() {
            return Err("model is required (its ID at that API)".into());
        }
        if self.api != "chatgpt"
            && self.api_key.is_empty()
            && PRESETS.iter().any(|p| host_of(p.base_url) == host_of(&self.base_url))
        {
            // only the known providers always want one: root's own server may have none
            return Err("api_key is required".into());
        }
        Ok(())
    }

    /// The address its requests go to (bllm's comes from the web MCP's port).
    pub fn url(&self) -> String {
        if self.provider == "bllm" && self.base_url.is_empty() {
            bllm_url()
        } else {
            self.base_url.clone()
        }
    }

    /// Context budget in tokens.
    pub fn ctx(&self) -> u32 {
        ctx_or_default(self.ctx)
    }

    /// `provider/model`, or `host/model` for an API with no preset.
    pub fn label(&self) -> String {
        format!("{}/{}", self.kind(), self.model)
    }

    /// The provider label, or else the API's host (quirks such as OpenRouter's and Gemini's
    /// follow the address, so a hand-made entry for them gets them too).
    pub fn kind(&self) -> String {
        if !self.provider.is_empty() {
            return self.provider.clone();
        }
        let host = host_of(&self.base_url);
        for p in PRESETS {
            if p.provider != "chatgpt" && host_of(p.base_url) == host {
                return p.provider.into();
            }
        }
        if host.is_empty() {
            "custom".into()
        } else {
            host
        }
    }

    /// The same brain: kind, address, model, and key (a ChatGPT entry is its model only: the
    /// sign-in is one per file).
    pub fn same(&self, o: &Entry) -> bool {
        self.api == o.api
            && self.kind() == o.kind()
            && self.url() == o.url()
            && self.model == o.model
            && self.gguf == o.gguf
            && (self.api == "chatgpt" || self.api_key == o.api_key)
    }

    /// For listings: the key shortened.
    pub fn masked_key(&self) -> String {
        mask(&self.api_key)
    }

    /// The entry without bookkeeping (what a switch compares and a listing shows).
    pub fn settings(&self) -> Entry {
        Entry { fails: 0, last_error: String::new(), failed_at: 0, worked_at: 0, ..self.clone() }
    }
}

pub fn ctx_or_default(n: u32) -> u32 {
    if n == 0 {
        DEFAULT_CTX
    } else {
        n.clamp(512, 2_000_000)
    }
}

pub fn mask(k: &str) -> String {
    let n = k.chars().count();
    if n > 8 {
        let head: String = k.chars().take(4).collect();
        let tail: String = k.chars().skip(n - 4).collect();
        format!("{head}…{tail}")
    } else if n == 0 {
        "(none)".into()
    } else {
        "****".into()
    }
}

/// Host (and port) of a URL, lowercase.
pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or(host);
    host.to_ascii_lowercase()
}

/// The host of `url` without its port or brackets.
fn bare_host(url: &str) -> String {
    let h = host_of(url);
    match h.strip_prefix('[') {
        Some(x) => x.split(']').next().unwrap_or(x).to_string(),
        None => h.split(':').next().unwrap_or(&h).to_string(),
    }
}

/// Whether `url` points at this machine.
pub fn is_loopback(url: &str) -> bool {
    let h = bare_host(url);
    h == "localhost" || h == "::1" || h.starts_with("127.")
}

/// Whether `url` points at this machine or the local network: a private address, a
/// `.local`/`.lan` name or a name with no dot.
pub fn is_lan(url: &str) -> bool {
    let h = bare_host(url);
    if is_loopback(url) {
        return true;
    }
    match h.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(a)) => a.is_private() || a.is_link_local(),
        Ok(std::net::IpAddr::V6(a)) => matches!(a.segments()[0] & 0xfe00, 0xfc00) || a.segments()[0] & 0xffc0 == 0xfe80,
        Err(_) => !h.is_empty() && (!h.contains('.') || h.ends_with(".local") || h.ends_with(".lan")),
    }
}

/// The API's base of an address given as one of its endpoints
/// (`http://host:8080/v1/chat/completions` → `http://host:8080/v1`).
pub fn api_base(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    for end in ["/chat/completions", "/completions", "/messages", "/responses", "/models"] {
        if let Some(b) = u.strip_suffix(end) {
            return b.trim_end_matches('/').to_string();
        }
    }
    u.to_string()
}

/// The whole file.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Models {
    /// The brain first, then the fallbacks in the order they are tried.
    #[serde(default)]
    pub models: Vec<Entry>,
    /// The ChatGPT sign-in every `chatgpt` entry uses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chatgpt: Option<ChatGptAuth>,
    /// GGUF files already given an entry (one removed on purpose is not added back).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gguf_seen: Vec<String>,
    /// Voice models (calls and voice notes); left out = the defaults.
    #[serde(default, skip_serializing_if = "Voice::is_default")]
    pub voice: Voice,
}

/// How bia hears and speaks. With an OpenRouter key in the list (or `api_key` here) the
/// cloud does it, else this machine's speech models; empty fields take the defaults.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Voice {
    /// false: only this machine's speech models, even with an OpenRouter key.
    #[serde(default = "yes")]
    pub cloud: bool,
    /// Realtime speech-to-text for calls (OpenRouter model ID).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stt: String,
    /// Speech-to-text for voice notes and other recordings.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stt_file: String,
    /// Text-to-speech model.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tts: String,
    /// The voice's name for the TTS model; empty = one of bia's gender.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub voice: String,
    /// Quiet that ends a phrase in a call, seconds (0 = default).
    #[serde(default, skip_serializing_if = "is_zero_f64")]
    pub silence_secs: f64,
    /// An OpenRouter key for speech only; empty = the brain list's OpenRouter key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub api_key: String,
}

impl Default for Voice {
    fn default() -> Self {
        Voice {
            cloud: true,
            stt: String::new(),
            stt_file: String::new(),
            tts: String::new(),
            voice: String::new(),
            silence_secs: 0.0,
            api_key: String::new(),
        }
    }
}

impl Voice {
    pub const STT: &'static str = "elevenlabs/scribe-v2-realtime";
    pub const STT_FILE: &'static str = "elevenlabs/scribe-v2";
    pub const TTS: &'static str = "elevenlabs/eleven-flash-v2.5";
    pub const SILENCE_SECS: f64 = 0.8;

    pub fn is_default(&self) -> bool {
        *self == Voice::default()
    }
}

fn is_zero_f64(x: &f64) -> bool {
    *x == 0.0
}

impl Models {
    /// The OpenRouter key speech uses: the voice section's own, else the first entry at
    /// openrouter.ai that has one.
    pub fn openrouter_key(&self) -> Option<String> {
        if !self.voice.api_key.is_empty() {
            return Some(self.voice.api_key.clone());
        }
        self.models
            .iter()
            .find(|e| host_of(&e.url()).contains("openrouter.ai") && !e.api_key.is_empty())
            .map(|e| e.api_key.clone())
    }
}

/// An old `fmm.json` object (bia before 2.9.0, bia-deploy's `--fmm` input).
#[derive(Deserialize)]
struct OldConfig {
    #[serde(default)]
    provider: String,
    #[serde(default)]
    api: String,
    #[serde(default)]
    base_url: String,
    #[serde(default)]
    api_key: String,
    #[serde(default)]
    model: String,
    #[serde(default = "yes")]
    enabled: bool,
    #[serde(default)]
    ctx: u32,
    #[serde(default)]
    chatgpt: Option<ChatGptAuth>,
}

fn yes() -> bool {
    true
}

/// What [`Models::parse`] made of the input.
#[derive(Default, Debug)]
pub struct Parsed {
    pub models: Models,
    /// Entries left out, and why.
    pub skipped: Vec<String>,
    /// An old single object with `enabled: false`: its owner had chosen bia's local model.
    pub old_disabled: bool,
}

impl Models {
    /// Read `models.json` (`{"models": [...]}`), a bare list of entries, or an old `fmm.json`
    /// object. Every entry is normalized; one that cannot be is left out (see `skipped`).
    pub fn parse(bytes: &[u8]) -> Result<Parsed, String> {
        let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("not JSON: {e}"))?;
        let mut out = Parsed::default();
        let raw: Vec<Value> = match &v {
            Value::Object(o) if o.contains_key("models") => {
                let m: Models = serde_json::from_value(v.clone()).map_err(|e| format!("{e}"))?;
                out.models.chatgpt = m.chatgpt;
                out.models.gguf_seen = m.gguf_seen;
                out.models.voice = m.voice;
                o["models"].as_array().cloned().unwrap_or_default()
            }
            Value::Array(a) => a.clone(),
            Value::Object(_) => {
                let old: OldConfig = serde_json::from_value(v.clone()).map_err(|e| format!("{e}"))?;
                out.old_disabled = !old.enabled;
                if let Some(a) = old.chatgpt {
                    out.models.chatgpt = Some(a);
                }
                vec![json!({
                    "provider": old.provider, "api": old.api, "base_url": old.base_url,
                    "api_key": old.api_key, "model": old.model, "ctx": old.ctx,
                })]
            }
            _ => return Err("expected an object or a list".into()),
        };
        for r in raw {
            let mut e: Entry = match serde_json::from_value(r.clone()) {
                Ok(e) => e,
                Err(err) => {
                    out.skipped.push(format!("{r}: {err}"));
                    continue;
                }
            };
            // an old ChatGPT entry carried the access token as its key
            if e.provider == "chatgpt" || e.api == "chatgpt" {
                e.api_key.clear();
            }
            match e.normalize() {
                Ok(()) if !out.models.models.iter().any(|o| o.same(&e)) => out.models.models.push(e),
                Ok(()) => {}
                Err(err) => out.skipped.push(format!("{}: {err}", e.label())),
            }
        }
        Ok(out)
    }

    pub fn load(path: &Path) -> Option<Models> {
        let b = std::fs::read(path).ok()?;
        Models::parse(&b).ok().map(|p| p.models)
    }

    /// The JSON written to disk.
    pub fn to_bytes(&self) -> Vec<u8> {
        serde_json::to_vec_pretty(self).unwrap_or_default()
    }

    /// Write atomically, owner-only, with the owner of the file it replaces (else of its
    /// folder), and flush to disk.
    ///
    /// The ChatGPT sign-in's tokens rotate: a copy loaded before the last refresh would write
    /// a spent refresh token back and end the sign-in, so newer tokens on disk are kept.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let disk = Models::load(path).and_then(|m| m.chatgpt);
        match (&self.chatgpt, disk) {
            (Some(mine), Some(d)) if d.client_id == mine.client_id && d.refreshed_at > mine.refreshed_at => {
                let mut m = self.clone();
                m.chatgpt = Some(d);
                write_private(path, &m.to_bytes())
            }
            _ => write_private(path, &self.to_bytes()),
        }
    }

    pub fn first(&self) -> Option<&Entry> {
        self.models.first()
    }

    pub fn find(&self, e: &Entry) -> Option<usize> {
        self.models.iter().position(|o| o.same(e))
    }

    /// Move entry `i` to the top: it becomes the brain; the others keep their order (so the
    /// brain before it is now second, where `back` finds it).
    pub fn promote(&mut self, i: usize) {
        if i < self.models.len() && i > 0 {
            let e = self.models.remove(i);
            self.models.insert(0, e);
        }
    }

    /// `e` becomes the brain; an entry for the same brain is replaced (keeping its record).
    pub fn put_first(&mut self, mut e: Entry) {
        if let Some(i) = self.find(&e) {
            let old = self.models.remove(i);
            e.worked_at = e.worked_at.max(old.worked_at);
        }
        self.models.insert(0, e);
    }

    /// `e` as the last fallback, unless the same brain is listed.
    pub fn push_last(&mut self, e: Entry) -> bool {
        if self.find(&e).is_some() {
            return false;
        }
        self.models.push(e);
        true
    }

    /// Swap the brain and the one before it (the first two entries).
    pub fn back(&mut self) -> bool {
        if self.models.len() < 2 {
            return false;
        }
        self.models.swap(0, 1);
        true
    }

    /// The brain answered: no failures in a row, and when.
    pub fn note_worked(&mut self, i: usize, now: u64) {
        if let Some(e) = self.models.get_mut(i) {
            e.fails = 0;
            e.last_error.clear();
            e.failed_at = 0;
            e.worked_at = now;
        }
    }

    /// One more failure in a row for entry `i`, with its error.
    pub fn note_failed(&mut self, i: usize, err: &str, now: u64) {
        if let Some(e) = self.models.get_mut(i) {
            e.fails += 1;
            let flat = err.split_whitespace().collect::<Vec<_>>().join(" ");
            e.last_error = flat.chars().take(300).collect();
            e.failed_at = now;
        }
    }

    /// The key a request to entry `e` sends: its own, the ChatGPT sign-in's access token,
    /// or a placeholder for a key-less local or home API.
    pub fn key_for(&self, e: &Entry) -> String {
        if e.api == "chatgpt" {
            return self.chatgpt.as_ref().map(|a| a.access_token.clone()).unwrap_or_default();
        }
        if e.api_key.is_empty() {
            return "none".into();
        }
        e.api_key.clone()
    }
}

/// Write `bytes` to `path` atomically, owner-only (0600 on Unix), keeping the owner of the
/// file it replaces (or of its folder), and flush.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("json.tmp");
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        let owner = std::fs::metadata(path)
            .ok()
            .or_else(|| path.parent().and_then(|d| std::fs::metadata(d).ok()));
        if let Some(m) = owner {
            let _ = std::os::unix::fs::chown(&tmp, Some(m.uid()), Some(m.gid()));
        }
    }
    std::fs::rename(&tmp, path)
}

/// What [`migrate`] did.
#[derive(Default, Debug)]
pub struct Migrated {
    pub entries: usize,
    /// The old brain was turned off: bia's local model came first.
    pub local_first: bool,
    pub files: Vec<String>,
}

/// bia before 2.9.0 kept its brains in `fmm.json` (with `enabled`), `fmm.prev.json`,
/// `fmm.working.json` (every brain that worked, with failure counts) and `fmm.vendored.json`
/// (the first settings); some 2.9.0 test builds named them `remote_models.*`. When
/// `models.json` is missing, make it from them in fallback order (current, previous,
/// working newest first, original) and rename each old file to `<name>.old`.
pub fn migrate(state_dir: &Path) -> Option<Migrated> {
    let target = state_dir.join(FILE);
    if target.exists() {
        return None;
    }
    let mut out = Migrated::default();
    let mut models = Models::default();
    let add = |models: &mut Models, bytes: &[u8], rec: Option<&Value>| -> bool {
        let Ok(p) = Models::parse(bytes) else { return false };
        if models.chatgpt.is_none() {
            models.chatgpt = p.models.chatgpt.clone();
        } else if let (Some(a), Some(b)) = (&models.chatgpt, &p.models.chatgpt) {
            if b.client_id == a.client_id && b.refreshed_at > a.refreshed_at {
                models.chatgpt = p.models.chatgpt.clone();
            }
        }
        for mut e in p.models.models {
            if let Some(r) = rec {
                e.fails = r.get("fails").and_then(Value::as_u64).unwrap_or(0);
                e.last_error = r.get("last_error").and_then(Value::as_str).unwrap_or("").into();
                e.failed_at = r.get("failed_at").and_then(Value::as_u64).unwrap_or(0);
                e.worked_at = r.get("at").and_then(Value::as_u64).unwrap_or(0);
            }
            if let Some(i) = models.find(&e) {
                let m = &mut models.models[i];
                if m.worked_at == 0 {
                    m.worked_at = e.worked_at;
                    m.fails = e.fails;
                    m.last_error = e.last_error;
                    m.failed_at = e.failed_at;
                }
            } else {
                models.models.push(e);
            }
        }
        p.old_disabled
    };
    for stem in ["fmm", "remote_models"] {
        let read = |n: &str| std::fs::read(state_dir.join(format!("{stem}.{n}"))).ok();
        let mut any = false;
        if let Some(b) = read("json") {
            out.local_first |= add(&mut models, &b, None);
            any = true;
        }
        if let Some(b) = read("prev.json") {
            add(&mut models, &b, None);
            any = true;
        }
        if let Some(b) = read("working.json") {
            for r in serde_json::from_slice::<Vec<Value>>(&b).unwrap_or_default() {
                if let Some(c) = r.get("config") {
                    add(&mut models, c.to_string().as_bytes(), Some(&r));
                }
            }
            any = true;
        }
        if let Some(b) = read("vendored.json") {
            add(&mut models, &b, None);
            any = true;
        }
        if any {
            for n in ["json", "prev.json", "working.json", "vendored.json"] {
                let p = state_dir.join(format!("{stem}.{n}"));
                if p.exists() {
                    let _ = std::fs::rename(&p, state_dir.join(format!("{stem}.{n}.old")));
                    out.files.push(format!("{stem}.{n}"));
                }
            }
        }
    }
    if out.files.is_empty() {
        return None;
    }
    out.entries = models.models.len();
    models.save(&target).ok()?;
    Some(out)
}

#[cfg(test)]
mod voice_tests {
    use super::*;

    #[test]
    fn voice_section_round_trips_and_stays_out_when_default() {
        let m = Models::parse(br#"{"models":[{"provider":"openrouter","api_key":"sk-or-1","model":"x/y"}]}"#).unwrap().models;
        assert!(m.voice.cloud);
        assert!(!String::from_utf8(m.to_bytes()).unwrap().contains("voice"));
        assert_eq!(m.openrouter_key().as_deref(), Some("sk-or-1"));
        let m = Models::parse(br#"{"models":[],"voice":{"cloud":false,"tts":"microsoft/mai-voice-2.1-flash"}}"#).unwrap().models;
        assert!(!m.voice.cloud);
        assert_eq!(m.voice.tts, "microsoft/mai-voice-2.1-flash");
        let again = Models::parse(&m.to_bytes()).unwrap().models;
        assert_eq!(again.voice, m.voice);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_fill_and_custom_needs_address() {
        let mut e = Entry { provider: "claude".into(), api_key: "k".into(), ..Default::default() };
        e.normalize().unwrap();
        assert_eq!((e.api.as_str(), e.base_url.as_str(), e.model.as_str()), ("anthropic", "https://api.anthropic.com", "claude-opus-4-6"));
        let mut c = Entry { api_key: "test".into(), model: "m".into(), ..Default::default() };
        assert!(c.normalize().unwrap_err().contains("base_url"));
        c.base_url = "llm.example.com/v1/".into();
        c.normalize().unwrap();
        assert_eq!((c.api.as_str(), c.base_url.as_str()), ("openai", "https://llm.example.com/v1"));
        assert_eq!(c.label(), "llm.example.com/m");
        // a hand-made entry at OpenRouter's address is OpenRouter (its quirks follow)
        let mut o = Entry { api: "openai".into(), base_url: "https://openrouter.ai/api/v1".into(), api_key: "k".into(), model: "x".into(), ..Default::default() };
        o.normalize().unwrap();
        assert_eq!(o.kind(), "openrouter");
        // a local engine needs no key
        let mut l = Entry { base_url: "http://127.0.0.1:8080/v1".into(), model: "q".into(), ..Default::default() };
        l.normalize().unwrap();
        // nor does root's server on the network, given as its endpoint; a provider does
        let mut n = Entry { base_url: "http://192.168.1.50:8080/v1/chat/completions".into(), model: "q".into(), ..Default::default() };
        n.normalize().unwrap();
        assert_eq!(n.base_url, "http://192.168.1.50:8080/v1");
        let mut p = Entry { provider: "openai".into(), ..Default::default() };
        assert_eq!(p.normalize().unwrap_err(), "api_key is required");
        for (u, lan) in [("https://192.168.1.50:8080/v1", true), ("http://mypc:1234", true), ("http://[fd00::1]:80", true), ("https://llm.example.com", false), ("http://8.8.8.8", false)] {
            assert_eq!(is_lan(u), lan, "{u}");
        }
        let mut b = Entry { provider: "bllm".into(), ..Default::default() };
        b.normalize().unwrap();
        assert_eq!((b.model.as_str(), b.url()), ("default", bllm_url()));
    }

    #[test]
    fn old_object_becomes_one_entry() {
        let p = Models::parse(br#"{"provider":"chatgpt","api_key":"tok","model":"gpt-5","enabled":false,"chatgpt":{"client_id":"c","host_id":"h","access_token":"tok","refresh_token":"r","expires_at":5}}"#).unwrap();
        assert!(p.old_disabled);
        let e = &p.models.models[0];
        assert_eq!((e.api.as_str(), e.api_key.as_str()), ("chatgpt", ""));
        assert_eq!(p.models.key_for(e), "tok");
        let list = Models::parse(br#"[{"provider":"openrouter","api_key":"a"},{"provider":"openrouter","api_key":"a"},{"api_key":"x","model":"m"}]"#).unwrap();
        assert_eq!(list.models.models.len(), 1);
        assert_eq!(list.skipped.len(), 1);
    }

    #[test]
    fn order_ops() {
        let e = |k: &str| {
            let mut e = Entry { provider: "openrouter".into(), api_key: k.into(), ..Default::default() };
            e.normalize().unwrap();
            e
        };
        let mut m = Models::default();
        m.put_first(e("a"));
        m.put_first(e("b"));
        m.put_first(e("c"));
        let keys = |m: &Models| m.models.iter().map(|x| x.api_key.clone()).collect::<Vec<_>>().join("");
        assert_eq!(keys(&m), "cba");
        m.promote(2);
        assert_eq!(keys(&m), "acb");
        assert!(m.back());
        assert_eq!(keys(&m), "cab");
        m.put_first(e("b"));
        assert_eq!(keys(&m), "bca");
        assert!(!m.push_last(e("a")));
        m.note_failed(1, "boom\n  x", 9);
        assert_eq!((m.models[1].fails, m.models[1].last_error.as_str()), (1, "boom x"));
        m.note_worked(1, 10);
        assert_eq!((m.models[1].fails, m.models[1].worked_at), (0, 10));
    }

    #[test]
    fn save_keeps_newer_chatgpt_tokens() {
        let d = std::env::temp_dir().join(format!("bia-models-rot-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let path = d.join(FILE);
        let auth = |rt: &str, at: u64| ChatGptAuth { client_id: "c1".into(), access_token: format!("a-{rt}"), refresh_token: rt.into(), refreshed_at: at, ..Default::default() };
        let mut m = Models { chatgpt: Some(auth("new", 200)), ..Default::default() };
        m.save(&path).unwrap();
        // a stale copy (loaded before the refresh) adds an entry and saves
        m.chatgpt = Some(auth("old", 100));
        m.put_first(Entry { provider: "local".into(), model: "q".into(), base_url: "http://127.0.0.1:1/v1".into(), ..Default::default() });
        m.save(&path).unwrap();
        let got = Models::load(&path).unwrap();
        assert_eq!(got.models.len(), 1);
        assert_eq!(got.chatgpt.unwrap().refresh_token, "new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn migrates_old_files_in_fallback_order() {
        let d = std::env::temp_dir().join(format!("bia-models-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let cfg = |k: &str| format!(r#"{{"provider":"openrouter","api_key":"{k}","model":"m","enabled":true}}"#);
        std::fs::write(d.join("fmm.json"), cfg("cur").replace("true", "false")).unwrap();
        std::fs::write(d.join("fmm.prev.json"), cfg("prev")).unwrap();
        std::fs::write(
            d.join("fmm.working.json"),
            format!(r#"[{{"at":7,"config":{}}},{{"at":3,"fails":4,"last_error":"402","config":{}}}]"#, cfg("prev"), cfg("old")),
        )
        .unwrap();
        std::fs::write(d.join("fmm.vendored.json"), cfg("first")).unwrap();
        let m = migrate(&d).unwrap();
        assert!(m.local_first);
        assert_eq!(m.entries, 4);
        let got = Models::load(&d.join(FILE)).unwrap();
        let keys: Vec<_> = got.models.iter().map(|e| e.api_key.as_str()).collect();
        assert_eq!(keys, ["cur", "prev", "old", "first"]);
        assert_eq!((got.models[1].worked_at, got.models[2].fails), (7, 4));
        assert!(d.join("fmm.json.old").exists() && !d.join("fmm.json").exists());
        assert!(migrate(&d).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }
}
