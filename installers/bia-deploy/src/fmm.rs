use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Same relative path the agent seeds its brains from (`bia_models::ESP_REL`).
pub const ESP_FMM_REL: &str = bia_models::ESP_REL;

/// Host-local lookup order for test / flash keys (never commit these): models.json, else the
/// older single-brain files.
pub const LOCAL_FMM_CANDIDATES: &[&str] = &[
    "models.json",
    "source/flash/files/state/models.json",
    "remote_models.json",
    "fmm.json",
];

/// Where a non-technical user gets a key, for the flasher's help (GUI panel, `bia-deploy keys`).
pub struct KeyGuide {
    pub provider: &'static str,
    pub name: &'static str,
    /// One plain sentence: what it is and anything surprising.
    pub about: &'static str,
    /// Page where keys are created (sign-up/sign-in comes first if needed).
    pub key_url: &'static str,
    /// Page to add credit, when it differs from the key page.
    pub pay_url: Option<&'static str>,
}

/// The same three steps work everywhere.
pub const KEY_STEPS: &[&str] = &[
    "Open the provider's page and sign up (or sign in).",
    "Add a little credit with a card. A few dollars lasts a long time.",
    "Press \"Create key\", copy the key, and paste it into bia deploy.",
];

pub const KEY_GUIDES: &[KeyGuide] = &[
    KeyGuide {
        provider: "openrouter",
        name: "OpenRouter (easiest)",
        about: "One key for almost every AI: Grok, Claude, GPT, DeepSeek, Qwen and more. Best place to start.",
        key_url: "https://openrouter.ai/settings/keys",
        pay_url: Some("https://openrouter.ai/settings/credits"),
    },
    KeyGuide {
        provider: "openai",
        name: "OpenAI (GPT)",
        about: "The makers of ChatGPT. Have ChatGPT Plus or Pro? Skip the key and press Continue with ChatGPT instead. An API key is billed separately.",
        key_url: "https://platform.openai.com/api-keys",
        pay_url: Some("https://platform.openai.com/settings/organization/billing/overview"),
    },
    KeyGuide {
        provider: "anthropic",
        name: "Anthropic (Claude)",
        about: "The makers of Claude. Some paid Claude.ai plans include a little API credit, but usually API credit is bought separately.",
        key_url: "https://platform.claude.com/settings/keys",
        pay_url: Some("https://platform.claude.com/settings/billing"),
    },
    KeyGuide {
        provider: "gemini",
        name: "Google (Gemini)",
        about: "Google's Gemini models. Create the key in Google AI Studio. The free tier is slow and limited; turn on billing there for real use.",
        key_url: "https://aistudio.google.com/apikey",
        pay_url: None,
    },
    KeyGuide {
        provider: "xai",
        name: "xAI (Grok)",
        about: "The makers of Grok. Add credit in the console, then create a key.",
        key_url: "https://console.x.ai",
        pay_url: None,
    },
    KeyGuide {
        provider: "deepseek",
        name: "DeepSeek",
        about: "Low prices. Top up first, then create a key.",
        key_url: "https://platform.deepseek.com/api_keys",
        pay_url: Some("https://platform.deepseek.com/top_up"),
    },
    KeyGuide {
        provider: "qwen",
        name: "Qwen (Alibaba Cloud Model Studio)",
        about: "Alibaba's Qwen models. Create the key in Model Studio; new accounts may get free trial tokens.",
        key_url: "https://modelstudio.console.alibabacloud.com/?tab=playground#/api-key",
        pay_url: None,
    },
];

pub const PROVIDERS: &[&str] = &[
    "openrouter",
    "openai",
    "anthropic",
    "gemini",
    "xai",
    "deepseek",
    "qwen",
];

pub use bia_models::defaults::is_default;
pub use bia_models::{is_deepseek_or_qwen_key, provider_for_key};

/// Qwen keys from the mainland China region only work against this address.
const QWEN_CN: &str = bia_models::detect::QWEN_CN;

/// Ask DeepSeek, then Qwen international, then Qwen mainland China, which one accepts
/// `key`. Returns the provider, its base_url (set only for a China key) and its models.
pub fn probe_key(key: &str) -> Result<(&'static str, String, Vec<CloudModel>)> {
    for (provider, base) in [("deepseek", ""), ("qwen", ""), ("qwen", QWEN_CN)] {
        if let Ok(models) = list_models(provider, key, base) {
            return Ok((provider, base.to_string(), models));
        }
    }
    bail!("neither DeepSeek nor Qwen (DashScope) accepts this key; set provider")
}

/// A key whose format names no provider needs the address of its API (and the model ID).
pub fn needs_base_url(key: &str) -> bool {
    bia_models::needs_address(key)
}

/// The API at `base` (a proxy, Strata, vLLM, LiteLLM, a self-hosted server), found by its
/// first answer to a one-token chat request for `model`: (`openai` or `anthropic`, base_url).
pub fn detect_api(base: &str, key: &str, model: &str) -> Result<(&'static str, String)> {
    bia_models::detect::detect_api(base, key, model).map_err(anyhow::Error::msg)
}

/// API root for `provider` (the agent's defaults in `remote::Remote::from_config`).
pub fn api_base(provider: &str) -> &'static str {
    match provider {
        "openrouter" => "https://openrouter.ai/api/v1",
        "xai" => "https://api.x.ai/v1",
        "anthropic" | "claude" => "https://api.anthropic.com",
        "deepseek" => "https://api.deepseek.com/v1",
        "chatgpt" => crate::chatgpt::RESOURCE,
        "qwen" => "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        "gemini" | "google" => "https://generativelanguage.googleapis.com/v1beta/openai",
        _ => "https://api.openai.com/v1",
    }
}

#[derive(Debug, Clone)]
pub struct CloudModel {
    pub id: String,
    /// Display name when the provider gives one, else the id.
    pub name: String,
    /// Context window in tokens when the provider reports it (OpenRouter), else 0.
    pub ctx: u32,
}

/// Models `key` can use at `provider` (its `/models` list). OpenRouter's come most popular first,
/// as it ranks them; everyone else's sorted by id, as they have no such ranking.
pub fn list_models(provider: &str, key: &str, base_url: &str) -> Result<Vec<CloudModel>> {
    #[derive(Deserialize)]
    struct Item {
        id: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        display_name: Option<String>,
        #[serde(default)]
        context_length: Option<u64>,
    }
    #[derive(Deserialize)]
    struct List {
        data: Vec<Item>,
    }
    let base = match base_url.trim().trim_end_matches('/') {
        "" => {
            bia_models::defaults::refresh(); // the starting model is picked from this list
            api_base(provider)
        }
        b => b,
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .user_agent("bia-deploy")
        .build()
        .into();
    let req = if matches!(provider, "anthropic" | "claude") {
        agent
            .get(&format!("{base}/v1/models?limit=1000"))
            .header("x-api-key", key.trim())
            .header("anthropic-version", "2023-06-01")
    } else if provider == "openrouter" {
        agent
            .get(&format!("{base}/models"))
            .query("sort", "most-popular")
            .header("Authorization", &format!("Bearer {}", key.trim()))
    } else {
        agent
            .get(&format!("{base}/models"))
            .header("Authorization", &format!("Bearer {}", key.trim()))
    };
    let resp = req.call().map_err(|e| match e {
        ureq::Error::StatusCode(401 | 403) => anyhow::anyhow!("{provider} rejected this key"),
        e => anyhow::anyhow!("list {provider} models: {e}"),
    })?;
    let list: List = serde_json::from_reader(resp.into_body().into_reader())
        .with_context(|| format!("parse {provider} model list"))?;
    let mut out: Vec<CloudModel> = list
        .data
        .into_iter()
        .map(|i| {
            // Gemini lists "models/gemini-…"; chat requests take the bare id
            let id =
                i.id.strip_prefix("models/")
                    .map(str::to_string)
                    .unwrap_or(i.id);
            CloudModel {
                name: i.display_name.or(i.name).unwrap_or_else(|| id.clone()),
                ctx: i
                    .context_length
                    .map_or(0, |n| n.min(u32::MAX as u64) as u32),
                id,
            }
        })
        .collect();
    if provider != "openrouter" {
        out.sort_by(|a, b| a.id.cmp(&b.id));
    }
    Ok(out)
}

/// Models whose id or name contains every word of `query` (case-insensitive).
pub fn filter_models<'a>(models: &'a [CloudModel], query: &str) -> Vec<&'a CloudModel> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    models
        .iter()
        .filter(|m| {
            let hay = format!("{} {}", m.id, m.name).to_lowercase();
            words.iter().all(|w| hay.contains(w))
        })
        .collect()
}

/// The model for a key that comes without one, as known now: the site's default-models.json once
/// `list_models` or `resolve` has read it, else the built-in one. Does not wait.
pub fn default_model(provider: &str) -> String {
    bia_models::defaults::default_model(provider).unwrap_or_else(|| "gpt-5".into())
}

/// The model to start from once the key's list is in: OpenRouter's `default_model` if listed, else
/// its top (it ranks its list by popularity). Others' lists are only sorted by id, so they keep
/// `default_model`.
pub fn starting_model<'a>(provider: &str, models: &'a [CloudModel]) -> Option<&'a CloudModel> {
    if provider == "openrouter" {
        let d = default_model(provider);
        let built_in = bia_models::preset(provider).map_or("", |p| p.default_model);
        models
            .iter()
            .find(|m| m.id == d)
            .or_else(|| models.iter().find(|m| m.id == built_in))
            .or_else(|| models.first())
    } else {
        None
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FmmInput {
    /// Empty: taken from the key's prefix.
    #[serde(default)]
    pub provider: String,
    pub api_key: String,
    /// Empty: the provider's default model.
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
    /// The API's wire format: `openai`, `anthropic` or `chatgpt`. Empty: the provider's, or
    /// found by asking `base_url` for a key no provider issues.
    #[serde(default)]
    pub api: String,
    #[serde(default = "default_ctx")]
    pub ctx: u32,
    /// Accepted from agent-shaped files; always written as true onto the stick.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Provider `chatgpt`: tokens from "Continue with ChatGPT" (`api_key` mirrors the access token).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chatgpt: Option<crate::chatgpt::ChatGptAuth>,
}

fn default_ctx() -> u32 {
    131_072
}

impl FmmInput {
    /// A models.json (its first brain), or an older single-brain fmm.json / remote_models.json.
    pub fn load(path: &Path) -> Result<FmmInput> {
        let data = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
        let p = bia_models::Models::parse(&data)
            .map_err(anyhow::Error::msg)
            .with_context(|| format!("parse {}", path.display()))?;
        let Some(e) = p.models.first() else {
            bail!("{} lists no brain{}", path.display(), p.skipped.first().map(|s| format!(" ({s})")).unwrap_or_default());
        };
        let mut c = FmmInput::from_entry(e);
        if e.api == "chatgpt" {
            if let Some(a) = &p.models.chatgpt {
                c.chatgpt = serde_json::from_value(serde_json::to_value(a)?).ok();
                c.api_key = a.access_token.clone();
            }
        }
        c.resolve()
    }

    pub fn from_entry(e: &bia_models::Entry) -> FmmInput {
        FmmInput {
            provider: e.provider.clone(),
            api_key: e.api_key.clone(),
            model: e.model.clone(),
            base_url: e.base_url.clone(),
            api: e.api.clone(),
            ctx: e.ctx,
            enabled: Some(true),
            chatgpt: None,
        }
    }

    /// The models.json entry (the ChatGPT tokens go beside it, in `chatgpt`).
    pub fn to_entry(&self) -> bia_models::Entry {
        let chatgpt = self.provider == "chatgpt";
        bia_models::Entry {
            provider: self.provider.clone(),
            api: if chatgpt { "chatgpt".into() } else { self.api.clone() },
            base_url: self.base_url.clone(),
            api_key: if chatgpt { String::new() } else { self.api_key.clone() },
            model: self.model.clone(),
            ctx: self.ctx,
            ..Default::default()
        }
    }

    /// Validate and normalize, asking the APIs when only they can name the provider or the
    /// API (bia_models::detect::resolve: the same rules as bia's model_use).
    pub fn resolve(mut self) -> Result<FmmInput> {
        self.validate()?;
        if self.provider.trim() == "chatgpt" {
            return Ok(self.normalize());
        }
        let e = bia_models::detect::resolve(self.to_entry()).map_err(anyhow::Error::msg)?;
        self.provider = e.provider.clone();
        self.api = e.api.clone();
        self.base_url = e.base_url.clone();
        self.model = e.model.clone();
        Ok(self.normalize())
    }

    /// What it is, for lines like "openrouter x-ai/grok-4.6": the provider, else the API's host.
    pub fn label(&self) -> String {
        if self.provider.is_empty() {
            self.to_entry().kind()
        } else {
            self.provider.clone()
        }
    }

    /// FMM settings for a ChatGPT sign-in: the user's plan pays, bia rotates the tokens.
    pub fn from_chatgpt(auth: crate::chatgpt::ChatGptAuth, model: &str, ctx: u32) -> FmmInput {
        FmmInput {
            provider: "chatgpt".into(),
            api_key: auth.access_token.clone(),
            model: model.trim().to_string(),
            base_url: String::new(),
            api: "chatgpt".into(),
            ctx,
            enabled: Some(true),
            chatgpt: Some(auth),
        }
    }

    /// For a ChatGPT sign-in, renew the access token if it is about to expire. Call once
    /// before testing and writing, and keep the result: the refresh token rotates.
    pub fn refresh_chatgpt(&mut self) -> Result<()> {
        if let Some(a) = self.chatgpt.as_mut() {
            crate::chatgpt::ensure_fresh(a)
                .context("ChatGPT sign-in expired; press Continue with ChatGPT again")?;
            self.api_key = a.access_token.clone();
        }
        Ok(())
    }

    /// First existing path among `explicit`, then [`LOCAL_FMM_CANDIDATES`].
    pub fn find_local(explicit: Option<&Path>) -> Option<std::path::PathBuf> {
        if let Some(p) = explicit {
            if p.is_file() {
                return Some(p.to_path_buf());
            }
            return None;
        }
        for rel in LOCAL_FMM_CANDIDATES {
            let p = Path::new(rel);
            if p.is_file() {
                return Some(p.to_path_buf());
            }
        }
        None
    }

    pub fn validate(&self) -> Result<()> {
        if self.provider.trim() == "chatgpt" {
            match &self.chatgpt {
                Some(a) if !a.refresh_token.is_empty() && !a.client_id.is_empty() => {}
                _ => bail!("ChatGPT is not signed in; press Continue with ChatGPT"),
            }
            if self.model.trim().is_empty() {
                bail!("pick a ChatGPT model");
            }
            return Ok(());
        }
        // the user's own server may want no key (resolve() still asks for a known provider's)
        if self.api_key.trim().is_empty() && self.base_url.trim().is_empty() {
            bail!("an API key is required, or the address of your own server (base URL) if it needs none");
        }
        let mut p = self.provider.trim().to_lowercase();
        match p.as_str() {
            "claude" => p = "anthropic".into(),
            "google" => p = "gemini".into(),
            _ => {}
        }
        let detected = provider_for_key(&self.api_key);
        if p.is_empty() {
            // a key whose format names no provider: resolve() asks them all
            return Ok(());
        }
        if !PROVIDERS.contains(&p.as_str()) {
            bail!("provider must be one of {}", PROVIDERS.join(", "));
        }
        // A custom base_url may be a proxy that takes any key.
        if let Some(d) = detected.filter(|d| *d != p && self.base_url.trim().is_empty()) {
            bail!("this looks like a {d} key, but provider is {p}");
        }
        Ok(())
    }

    pub fn normalize(mut self) -> Self {
        self.provider = self.provider.trim().to_lowercase();
        match self.provider.as_str() {
            "claude" => self.provider = "anthropic".into(),
            "google" => self.provider = "gemini".into(),
            _ => {}
        }
        self.api_key = self.api_key.trim().to_string();
        if self.provider.is_empty() {
            self.provider = provider_for_key(&self.api_key).unwrap_or_default().into();
        }
        self.model = self.model.trim().to_string();
        if self.model.is_empty() && !self.provider.is_empty() {
            self.model = default_model(&self.provider);
        }
        self.base_url = self.base_url.trim().to_string();
        if self.ctx == 0 {
            self.ctx = default_ctx();
        }
        self.ctx = self.ctx.max(512).min(2_000_000);
        self
    }
}

/// models.json for the stick or the server: one brain (and the ChatGPT tokens, if any).
pub fn fmm_config_json(input: &FmmInput) -> Result<Vec<u8>> {
    let c = input.clone().resolve()?;
    let mut m = bia_models::Models::default();
    m.models.push(c.to_entry());
    if let Some(a) = &c.chatgpt {
        m.chatgpt = Some(serde_json::from_value(serde_json::to_value(a)?)?);
    }
    Ok(m.to_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starting_model_is_top_of_openrouters_list_only() {
        let m = |id: &str| CloudModel {
            id: id.into(),
            name: id.into(),
            ctx: 1000,
        };
        let list = [m("top/model"), m("x-ai/grok-4.6")];
        assert_eq!(starting_model("openrouter", &list).unwrap().id, "top/model");
        assert!(starting_model("openrouter", &[]).is_none());
        let with_default = [m("top/model"), m(&default_model("openrouter"))];
        assert_eq!(
            starting_model("openrouter", &with_default).unwrap().id,
            default_model("openrouter")
        );
        assert!(starting_model("xai", &list).is_none());
    }

    #[test]
    fn json_enabled_true() {
        let j = fmm_config_json(&FmmInput {
            provider: "OpenRouter".into(),
            api_key: "sk-or-test".into(),
            model: "x-ai/grok-4.6".into(),
            base_url: String::new(),
            api: String::new(),
            ctx: 0,
            enabled: None,
            chatgpt: None,
        })
        .unwrap();
        let v: serde_json::Value = serde_json::from_slice(&j).unwrap();
        let e = &v["models"][0];
        assert_eq!(e["provider"], "openrouter");
        assert_eq!(e["api_key"], "sk-or-test");
        assert_eq!(bia_models::ctx_or_default(e["ctx"].as_u64().unwrap_or(0) as u32), 131072);
    }

    #[test]
    fn provider_from_key() {
        let input = |provider: &str, key: &str| FmmInput {
            provider: provider.into(),
            api_key: key.into(),
            model: String::new(),
            base_url: String::new(),
            api: String::new(),
            ctx: 0,
            enabled: None,
            chatgpt: None,
        };
        assert_eq!(provider_for_key("sk-or-v1-abc"), Some("openrouter"));
        assert_eq!(provider_for_key(" sk-ant-api03-abc"), Some("anthropic"));
        assert_eq!(provider_for_key("xai-abc"), Some("xai"));
        assert_eq!(provider_for_key("AIzaSyA-abc"), Some("gemini"));
        assert_eq!(
            input("google", "AIzaSyA-abc").normalize().provider,
            "gemini"
        );
        assert_eq!(provider_for_key("sk-proj-abc"), Some("openai"));
        // Built at runtime: a literal sk-…T3BlbkFJ… trips GitHub secret scanning.
        let legacy_openai = format!("sk-abc{}{}xyz", "T3Blbk", "FJ");
        assert_eq!(provider_for_key(&legacy_openai), Some("openai"));
        assert_eq!(provider_for_key("abc"), None);
        let ds = "sk-0123456789abcdef0123456789abcdef";
        assert_eq!(provider_for_key(ds), None);
        assert!(is_deepseek_or_qwen_key(ds));
        assert!(input("", ds).validate().is_ok());
        assert!(input("qwen", ds).validate().is_ok());
        let v: serde_json::Value =
            serde_json::from_slice(&fmm_config_json(&input("", "sk-ant-api03-x")).unwrap())
                .unwrap();
        assert_eq!(v["models"][0]["provider"], "anthropic");
        assert_eq!(v["models"][0]["model"], "claude-opus-4-6");
        assert!(input("openrouter", "sk-ant-api03-x").validate().is_err());
        // unknown formats are not refused here: resolve() asks the providers
        assert!(input("", "abc").validate().is_ok());
        assert!(input("openai", "abc").validate().is_ok());
    }

    /// A server that answers `ok_path` with 200 (when the key is right) and anything else 404.
    fn fake_api(ok_path: &'static str, key_header: &'static str) -> String {
        use std::io::{BufRead, BufReader, Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let mut r = BufReader::new(c.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                let (mut len, mut keyed) = (0usize, key_header.is_empty());
                loop {
                    let mut h = String::new();
                    if r.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                    let lower = h.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    if lower.starts_with(key_header) && h.contains("test") {
                        keyed = true;
                    }
                }
                let mut body = vec![0u8; len];
                let _ = r.read_exact(&mut body);
                let (st, b) = if path == ok_path && keyed {
                    (200, r#"{"ok":true}"#)
                } else if path == ok_path {
                    (401, r#"{"error":"bad key"}"#)
                } else {
                    (404, "no")
                };
                let mut c = c;
                let _ = write!(c, "HTTP/1.1 {st} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn own_server_needs_no_key() {
        let api = fake_api("/v1/chat/completions", "");
        let i = |provider: &str, base: &str| FmmInput {
            provider: provider.into(),
            model: "m".into(),
            base_url: base.into(),
            ..Default::default()
        };
        let r = i("", &api).resolve().unwrap();
        assert_eq!((r.api.as_str(), r.base_url.clone(), r.api_key.as_str()), ("openai", format!("{api}/v1"), ""));
        let j = fmm_config_json(&i("", &api)).unwrap();
        let p = bia_models::Models::parse(&j).unwrap();
        assert_eq!((p.models.models.len(), p.skipped.len()), (1, 0), "the agent takes the entry");
        // no address, or a known provider's: a key is still needed
        assert!(i("", "").resolve().is_err());
        assert!(i("openrouter", "").resolve().is_err());
        assert!(i("", "https://openrouter.ai/api/v1").resolve().is_err());
    }

    #[test]
    fn unknown_keys_find_their_api() {
        let oa = fake_api("/v1/chat/completions", "authorization:");
        assert_eq!(detect_api(&oa, "test", "m").unwrap(), ("openai", format!("{oa}/v1")));
        assert_eq!(detect_api(&format!("{oa}/v1/"), "test", "m").unwrap(), ("openai", format!("{oa}/v1")));
        let an = fake_api("/v1/messages", "x-api-key:");
        assert_eq!(detect_api(&format!("{an}/v1"), "test", "m").unwrap(), ("anthropic", an.clone()));
        let e = detect_api(&oa, "wrong", "m").unwrap_err().to_string();
        assert!(e.contains("HTTP 401"), "{e}");
        assert!(detect_api(&oa, "test", "").is_err());
        // resolve: an unknown key needs the address, and then takes the API's provider
        let i = |base: &str| FmmInput {
            provider: String::new(),
            api_key: "test".into(),
            model: "m".into(),
            base_url: base.into(),
            api: String::new(),
            ctx: 0,
            enabled: Some(true),
            chatgpt: None,
        };
        assert!(i("").resolve().unwrap_err().to_string().contains("base URL"));
        let r = i(&oa).resolve().unwrap();
        assert_eq!((r.api.as_str(), r.base_url.clone(), r.model.as_str()), ("openai", format!("{oa}/v1"), "m"));
        assert_eq!(i(&an).resolve().unwrap().api, "anthropic");
        // written as models.json, read back the same
        let j = fmm_config_json(&i(&oa)).unwrap();
        let dir = std::env::temp_dir().join(format!("bia-deploy-models-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("models.json"), &j).unwrap();
        let back = FmmInput::load(&dir.join("models.json")).unwrap();
        assert_eq!((back.api.as_str(), back.base_url, back.api_key.as_str()), ("openai", format!("{oa}/v1"), "test"));
        let _ = std::fs::remove_dir_all(&dir);
    }

}
