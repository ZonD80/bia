//! FMM (Frontier Model Mode) configuration: $BIA_FILES/state/fmm.json. The agent reads it after
//! every fmm_* call and at boot (after the network is up) and switches models accordingly.
use anyhow::{bail, Result};
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;

pub fn state_file() -> PathBuf {
    let files = std::env::var("BIA_FILES").unwrap_or_else(|_| "/home/bia/files".into());
    PathBuf::from(files).join("state").join("fmm.json")
}

pub(crate) fn load() -> Option<Value> {
    bia_mcp::statefile::read(&state_file())
}

pub(crate) fn save(v: &Value) -> Result<()> {
    bia_mcp::statefile::write_json(&state_file(), v)?;
    unsafe { libc::sync() };
    Ok(())
}

fn mask(k: &str) -> String {
    let n = k.chars().count();
    if n > 8 {
        let head: String = k.chars().take(4).collect();
        let tail: String = k.chars().skip(n - 4).collect();
        format!("{head}…{tail}")
    } else {
        "****".into()
    }
}

const PROVIDERS: &[&str] = &[
    "openrouter",
    "openai",
    "anthropic",
    "gemini",
    "xai",
    "deepseek",
    "qwen",
];

/// Provider implied by the key's format (same rules as bia-deploy `fmm::provider_for_key`).
fn provider_for_key(key: &str) -> Option<&'static str> {
    let k = key.trim();
    if k.starts_with("sk-or-") {
        Some("openrouter")
    } else if k.starts_with("sk-ant-") {
        Some("anthropic")
    } else if k.starts_with("xai-") {
        Some("xai")
    } else if k.starts_with("AIza") {
        Some("gemini")
    } else if ["sk-proj-", "sk-svcacct-", "sk-admin-"]
        .iter()
        .any(|p| k.starts_with(p))
        || (k.starts_with("sk-") && k.contains("T3BlbkFJ"))
    {
        Some("openai")
    } else {
        None
    }
}

/// DeepSeek and Qwen (DashScope) keys are both `sk-` + 32 hex: ask which API accepts it.
/// Returns the provider and the base_url (set only for a mainland China Qwen key).
fn probe_key(key: &str) -> Result<(&'static str, &'static str)> {
    let hex = key
        .trim()
        .strip_prefix("sk-")
        .is_some_and(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    if !hex {
        bail!(
            "cannot tell the provider from this key; pass provider ({})",
            PROVIDERS.join(", ")
        );
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(15)))
        .build()
        .into();
    for (provider, models, base) in [
        ("deepseek", "https://api.deepseek.com/v1/models", ""),
        (
            "qwen",
            "https://dashscope-intl.aliyuncs.com/compatible-mode/v1/models",
            "",
        ),
        (
            "qwen",
            "https://dashscope.aliyuncs.com/compatible-mode/v1/models",
            "https://dashscope.aliyuncs.com/compatible-mode/v1",
        ),
    ] {
        if agent
            .get(models)
            .header("Authorization", &format!("Bearer {}", key.trim()))
            .call()
            .is_ok()
        {
            return Ok((provider, base));
        }
    }
    bail!("neither DeepSeek nor Qwen accepts this key; pass provider")
}

fn default_model(provider: &str) -> &'static str {
    match provider {
        "anthropic" => "claude-opus-4-6",
        "openrouter" => "deepseek/deepseek-v4.1-flash-1017",
        "xai" => "grok-4.6",
        "deepseek" => "deepseek-chat",
        "qwen" => "qwen-max",
        "gemini" => "gemini-4-argon",
        _ => "gpt-5",
    }
}

/// Model the ChatGPT plan uses when none is named (same default as fmm_chatgpt).
const CHATGPT_DEFAULT_MODEL: &str = "gpt-6.1-sol";

/// The ChatGPT sign-in kept in fmm.json, with the model it last used. It stays there while
/// another provider is active, so switching back needs no new browser sign-in.
fn saved_chatgpt(prev: Option<&Value>) -> Option<Value> {
    let prev = prev?;
    let mut auth = prev.get("chatgpt").filter(|a| a.is_object())?.clone();
    if prev["provider"] == "chatgpt" {
        if let Some(m) = prev["model"].as_str().filter(|m| !m.is_empty()) {
            auth["model"] = json!(m);
        }
    }
    Some(auth)
}

/// Switch back to the saved ChatGPT sign-in (provider=chatgpt, no key).
fn configure_chatgpt(prev: Option<&Value>, model: &str, ctx: Option<u32>) -> Result<String> {
    let Some(auth) = saved_chatgpt(prev) else {
        bail!("no saved ChatGPT sign-in; use fmm_chatgpt to sign in");
    };
    let access = auth["access_token"].as_str().unwrap_or("").to_string();
    if access.is_empty() || auth["refresh_token"].as_str().unwrap_or("").is_empty() {
        bail!("the saved ChatGPT sign-in is incomplete; use fmm_chatgpt to sign in again");
    }
    let model = match model.trim() {
        "" => auth["model"]
            .as_str()
            .filter(|m| !m.is_empty())
            .unwrap_or(CHATGPT_DEFAULT_MODEL)
            .to_string(),
        m => m.to_string(),
    };
    let same = prev.is_some_and(|p| p["provider"] == "chatgpt" && p["model"] == model.as_str());
    let ctx_val = ctx
        .map(|n| n.clamp(512, 2_000_000))
        .or_else(|| {
            same.then(|| prev.and_then(|c| c["ctx"].as_u64()).map(|n| n as u32))
                .flatten()
        })
        .unwrap_or(131072);
    save(&json!({
        "provider": "chatgpt",
        "api_key": access,
        "model": model,
        "base_url": "",
        "enabled": true,
        "ctx": ctx_val,
        "chatgpt": auth,
    }))?;
    Ok(format!(
        "FMM configured: the saved ChatGPT sign-in, model {model}, context {ctx_val} tokens. You now test it with this conversation and switch to it if it answers; the previous settings stay if it does not."
    ))
}

pub fn configure(
    provider: &str,
    api_key: &str,
    model: &str,
    base_url: Option<&str>,
    ctx: Option<u32>,
) -> Result<String> {
    let mut provider = provider.trim().to_lowercase();
    match provider.as_str() {
        "claude" => provider = "anthropic".into(),
        "google" => provider = "gemini".into(),
        _ => {}
    }
    let prev = load();
    if provider == "chatgpt" && api_key.trim().is_empty() {
        return configure_chatgpt(prev.as_ref(), model, ctx);
    }
    if api_key.trim().is_empty() {
        bail!("api_key is required");
    }
    let mut base_url = base_url.unwrap_or("").trim().to_string();
    if provider.is_empty() {
        match provider_for_key(api_key) {
            Some(p) => provider = p.into(),
            None => {
                let (p, b) = probe_key(api_key)?;
                provider = p.into();
                if base_url.is_empty() {
                    base_url = b.into();
                }
            }
        }
    } else if !PROVIDERS.contains(&provider.as_str()) {
        bail!("provider must be one of {}", PROVIDERS.join(", "));
    } else if let Some(d) =
        provider_for_key(api_key).filter(|d| *d != provider && base_url.is_empty())
    {
        bail!("this is a {d} key, not {provider}; call again with provider={d} (or leave provider out)");
    }
    let model = match model.trim() {
        "" => default_model(&provider),
        m => m,
    };
    // Keep the context only for the same provider and model: a window sized for another
    // model (e.g. a ChatGPT plan's) can exceed this one's, and every real request then fails.
    let same = prev
        .as_ref()
        .is_some_and(|p| p["provider"] == provider.as_str() && p["model"] == model);
    let ctx_val = ctx
        .map(|n| n.clamp(512, 2_000_000))
        .or_else(|| {
            same.then(|| {
                prev.as_ref()
                    .and_then(|c| c["ctx"].as_u64())
                    .map(|n| n as u32)
            })
            .flatten()
        })
        .unwrap_or(131072);
    let mut cfg = json!({
        "provider": provider,
        "api_key": api_key.trim(),
        "model": model,
        "base_url": base_url,
        "enabled": true,
        "ctx": ctx_val,
    });
    if let Some(auth) = saved_chatgpt(prev.as_ref()) {
        cfg["chatgpt"] = auth;
    }
    save(&cfg)?;
    Ok(format!(
        "FMM configured: provider {}, model {}, key {}, context {} tokens. You now test it with this conversation and switch to it if it answers; the previous settings stay if it does not, and come back if its first real reply fails. It is enabled again after every boot once the network is up.",
        provider, model, mask(api_key.trim()), ctx_val
    ))
}

pub fn set_enabled(on: bool) -> Result<String> {
    let Some(mut cfg) = load() else {
        bail!("FMM is not configured yet; call fmm_configure first")
    };
    cfg["enabled"] = json!(on);
    save(&cfg)?;
    Ok(if on {
        "FMM enabled: you switch to the configured frontier model; conversation history continues"
            .into()
    } else {
        "FMM disabled: you use the local model; conversation history continues".into()
    })
}

pub fn status() -> String {
    match load() {
        None => "FMM not configured (local model only)".into(),
        Some(c) => {
            format!(
                "FMM {}: provider {}, model {}, key {}, context {} tokens, base_url {}",
                if c["enabled"].as_bool().unwrap_or(false) {
                    "enabled"
                } else {
                    "disabled"
                },
                c["provider"].as_str().unwrap_or("?"),
                {
                    let m = c["model"].as_str().unwrap_or("");
                    if m.is_empty() {
                        "(provider default)"
                    } else {
                        m
                    }
                },
                mask(c["api_key"].as_str().unwrap_or("")),
                {
                    let n = c["ctx"].as_u64().unwrap_or(0);
                    if n == 0 {
                        131072
                    } else {
                        n
                    }
                },
                {
                    let b = c["base_url"].as_str().unwrap_or("");
                    if b.is_empty() {
                        "(default)"
                    } else {
                        b
                    }
                },
            ) + if c["provider"] != "chatgpt" && c["chatgpt"].is_object() {
                "; a ChatGPT sign-in is saved (fmm_configure provider=chatgpt switches back to it)"
            } else {
                ""
            }
        }
    }
}

/// Swap in the settings from before the last switch (the agent saves them as fmm.prev.json);
/// the current ones become the previous ones, so calling it again swaps back.
pub fn back() -> Result<String> {
    let cur_path = state_file();
    let prev_path = cur_path.with_file_name("fmm.prev.json");
    let Ok(prev) = fs::read(&prev_path) else {
        bail!("no previous FMM settings saved")
    };
    let prev_v: Value = serde_json::from_slice(&prev)?;
    if let Ok(cur) = fs::read(&cur_path) {
        fs::write(&prev_path, cur)?;
    }
    save(&prev_v)?;
    Ok(format!(
        "FMM settings from before the last switch are back: provider {}, model {}. You now test them with this conversation and switch if they answer.",
        prev_v["provider"].as_str().unwrap_or("?"),
        prev_v["model"].as_str().unwrap_or("(default)")
    ))
}

fn working_file() -> PathBuf {
    state_file().with_file_name("fmm.working.json")
}

/// The same brain as the agent counts it (remote.rs `same_brain`): provider, address, model
/// and key; a ChatGPT plan by its account.
fn same_brain(a: &Value, b: &Value) -> bool {
    let f = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
    ["provider", "base_url", "model"].iter().all(|k| f(a, k) == f(b, k))
        && if f(a, "provider") == "chatgpt" {
            (f(&a["chatgpt"], "client_id"), f(&a["chatgpt"], "email"))
                == (f(&b["chatgpt"], "client_id"), f(&b["chatgpt"], "email"))
        } else {
            f(a, "api_key") == f(b, "api_key")
        }
}

fn working() -> Vec<Value> {
    fs::read(working_file())
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<Value>>(&b).ok())
        .unwrap_or_default()
}

fn ago(t: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let s = now.saturating_sub(t);
    match s {
        0..=5399 => format!("{} min ago", s / 60),
        5400..=172799 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

/// Every brain that ever answered (fmm.working.json, kept by the agent, newest first): the
/// fallback tries them when the current one fails.
pub fn brains() -> String {
    let list = working();
    if list.is_empty() {
        return "No saved brains yet: a brain is saved the first time it answers.".into();
    }
    let cur = load().unwrap_or_default();
    let mut out = vec![];
    for (i, e) in list.iter().enumerate() {
        let c = &e["config"];
        let mut line = format!(
            "#{} {} {}{} key {}; worked {}",
            i + 1,
            c["provider"].as_str().unwrap_or("?"),
            c["model"].as_str().filter(|m| !m.is_empty()).unwrap_or("(default)"),
            c["base_url"].as_str().filter(|b| !b.is_empty()).map(|b| format!(" at {b}")).unwrap_or_default(),
            if c["provider"] == "chatgpt" {
                c["chatgpt"]["email"].as_str().unwrap_or("ChatGPT sign-in").to_string()
            } else {
                mask(c["api_key"].as_str().unwrap_or(""))
            },
            ago(e["at"].as_u64().unwrap_or(0)),
        );
        if let Some(n) = e["fails"].as_u64().filter(|n| *n > 0) {
            line += &format!(
                "; failed {n} times in a row since, last {} ({})",
                ago(e["failed_at"].as_u64().unwrap_or(0)),
                e["last_error"].as_str().unwrap_or("")
            );
        }
        if same_brain(c, &cur) {
            line += "; in use now";
        }
        out.push(line);
    }
    out.join("\n")
}

/// Delete saved brains by their numbers in `brains()`: from fmm.working.json, and their copies
/// as the previous (fmm.prev.json) and original (fmm.vendored.json) settings, so the fallback
/// never tries them again. The brain in use now stays in use.
pub fn brain_delete(numbers: &[u64]) -> Result<String> {
    let list = working();
    if numbers.is_empty() {
        bail!("give the numbers of the brains to delete, as fmm_brains lists them");
    }
    if let Some(n) = numbers.iter().find(|n| **n == 0 || **n as usize > list.len()) {
        bail!("no saved brain #{n}: fmm_brains lists {} of them", list.len());
    }
    let gone: Vec<&Value> = numbers.iter().map(|n| &list[*n as usize - 1]["config"]).collect();
    let keep: Vec<&Value> = list.iter().enumerate().filter(|(i, _)| !numbers.contains(&(*i as u64 + 1))).map(|(_, e)| e).collect();
    fs::write(working_file(), serde_json::to_vec_pretty(&keep)?)?;
    let mut also = vec![];
    for (name, what) in [("fmm.prev.json", "previous"), ("fmm.vendored.json", "original")] {
        let p = state_file().with_file_name(name);
        let hit = fs::read(&p)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .is_some_and(|v| gone.iter().any(|g| same_brain(g, &v)));
        if hit && fs::remove_file(&p).is_ok() {
            also.push(what);
        }
    }
    unsafe { libc::sync() };
    let cur = load().unwrap_or_default();
    let in_use = gone.iter().any(|g| same_brain(g, &cur));
    let names: Vec<String> = gone
        .iter()
        .map(|c| format!("{} {}", c["provider"].as_str().unwrap_or("?"), c["model"].as_str().unwrap_or("")))
        .collect();
    Ok(format!(
        "Deleted {}: {}.{}{} {} saved brains left.",
        if gone.len() == 1 { "1 saved brain" } else { "saved brains" },
        names.join(", "),
        if also.is_empty() { String::new() } else { format!(" Also removed as the {} settings.", also.join(" and ")) },
        if in_use { " It is the brain in use now: it stays in use and is saved again when it answers." } else { "" },
        keep.len()
    ))
}

pub fn forget() -> String {
    let _ = fs::remove_file(state_file());
    unsafe { libc::sync() };
    "FMM configuration removed; local model only".into()
}

/// What a provider's API said about a key ([`check_key`]).
#[derive(Debug, PartialEq)]
pub enum KeyCheck {
    Accepted,
    Refused(String),
    /// No answer (no internet yet, the provider down): unknown, not wrong.
    Unreachable(String),
}

/// Ask the provider's API whether it accepts `key` (a models list or key info: no tokens spent).
pub fn check_key(provider: &str, key: &str, base_url: &str) -> KeyCheck {
    let key = key.trim();
    let base = |dflt: &str| {
        let b = base_url.trim().trim_end_matches('/');
        if b.is_empty() {
            dflt.to_string()
        } else {
            b.to_string()
        }
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .build()
        .into();
    let bearer = format!("Bearer {key}");
    let res = match provider {
        "anthropic" => agent
            .get(format!("{}/models", base("https://api.anthropic.com/v1")))
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .call(),
        "gemini" => agent
            .get(format!(
                "{}/models",
                base("https://generativelanguage.googleapis.com/v1beta")
            ))
            .header("x-goog-api-key", key)
            .call(),
        p => {
            let url = match p {
                "openrouter" => format!("{}/key", base("https://openrouter.ai/api/v1")),
                "xai" => format!("{}/models", base("https://api.x.ai/v1")),
                "deepseek" => format!("{}/models", base("https://api.deepseek.com/v1")),
                "qwen" => format!(
                    "{}/models",
                    base("https://dashscope-intl.aliyuncs.com/compatible-mode/v1")
                ),
                _ => format!("{}/models", base("https://api.openai.com/v1")),
            };
            agent.get(url).header("Authorization", &bearer).call()
        }
    };
    match res {
        Ok(_) => KeyCheck::Accepted,
        Err(ureq::Error::StatusCode(c)) if c == 401 || c == 403 || c == 400 => {
            KeyCheck::Refused(format!("{provider} refused this key (HTTP {c})"))
        }
        Err(ureq::Error::StatusCode(c)) => {
            KeyCheck::Unreachable(format!("{provider} answered HTTP {c}"))
        }
        Err(e) => KeyCheck::Unreachable(format!("{provider} did not answer: {e}")),
    }
}

/// `bia-mcp-system --configure-fmm [--check]`: the land ISO's new-bia install writes the cloud
/// model into the new disk ($BIA_FILES/state/fmm.json). Key, provider and model come in
/// BIA_FMM_KEY, BIA_FMM_PROVIDER and BIA_FMM_MODEL (not the command line, which ps shows).
/// Exit 0 written, 1 wrong input or refused key (nothing written), 3 written but the provider
/// could not be asked (--check).
pub fn cli(check: bool) -> i32 {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let key = env("BIA_FMM_KEY");
    if let Err(e) = configure(
        &env("BIA_FMM_PROVIDER"),
        &key,
        &env("BIA_FMM_MODEL"),
        None,
        None,
    ) {
        println!("{e:#}");
        return 1;
    }
    let c = load().unwrap_or_default();
    let (provider, model) = (
        c["provider"].as_str().unwrap_or("").to_string(),
        c["model"].as_str().unwrap_or("").to_string(),
    );
    if check {
        match check_key(&provider, &key, c["base_url"].as_str().unwrap_or("")) {
            KeyCheck::Accepted => {}
            KeyCheck::Refused(e) => {
                let f = state_file();
                let _ = fs::remove_file(f.with_extension("json.bak"));
                let _ = fs::remove_file(f);
                println!("{e}");
                return 1;
            }
            KeyCheck::Unreachable(e) => {
                println!("{provider} {model} (not checked: {e})");
                return 3;
            }
        }
    }
    println!("{provider} {model}");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_keep_the_chatgpt_sign_in_and_go_back() {
        let dir = std::env::temp_dir().join(format!("bia-fmm-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        std::env::set_var("BIA_FILES", &dir);
        save(&json!({
            "provider": "chatgpt", "api_key": "at1", "model": "gpt-6.1-sol", "base_url": "",
            "enabled": true, "ctx": 400000,
            "chatgpt": {"client_id": "c", "host_id": "h", "access_token": "at1",
                        "refresh_token": "rt1", "expires_at": 9}
        }))
        .unwrap();

        // to DeepSeek on OpenRouter: the sign-in stays, the ChatGPT window does not carry over
        configure(
            "openrouter",
            "sk-or-v1-abc",
            "deepseek/deepseek-chat",
            None,
            None,
        )
        .unwrap();
        let c = load().unwrap();
        assert_eq!(c["provider"], "openrouter");
        assert_eq!(c["ctx"], 131072);
        assert_eq!(c["chatgpt"]["refresh_token"], "rt1");
        assert_eq!(c["chatgpt"]["model"], "gpt-6.1-sol");
        assert!(status().contains("ChatGPT sign-in is saved"));

        // back to the plan without a key or a new sign-in
        configure("chatgpt", "", "", None, None).unwrap();
        let c = load().unwrap();
        assert_eq!(
            (c["provider"].as_str(), c["model"].as_str()),
            (Some("chatgpt"), Some("gpt-6.1-sol"))
        );
        assert_eq!(c["api_key"], "at1");

        // fmm_back swaps with the agent's fmm.prev.json, both ways
        assert!(back().is_err());
        fs::write(
            state_file().with_file_name("fmm.prev.json"),
            br#"{"provider":"deepseek","api_key":"sk-x","model":"deepseek-chat","ctx":65536}"#,
        )
        .unwrap();
        back().unwrap();
        assert_eq!(load().unwrap()["provider"], "deepseek");
        back().unwrap();
        assert_eq!(load().unwrap()["provider"], "chatgpt");

        // saved brains: listed with failures, deleted by number with their prev copy
        let w = |k: &str| json!({"provider": "openrouter", "api_key": k, "model": "m", "base_url": ""});
        fs::write(
            state_file().with_file_name("fmm.working.json"),
            serde_json::to_vec(&json!([
                {"at": 1, "config": w("sk-or-v1-aaaaaaaa")},
                {"at": 1, "config": w("sk-or-v1-bbbbbbbb"), "fails": 11, "failed_at": 2, "last_error": "HTTP 401 key revoked"},
            ]))
            .unwrap(),
        )
        .unwrap();
        fs::write(state_file().with_file_name("fmm.prev.json"), w("sk-or-v1-bbbbbbbb").to_string()).unwrap();
        let l = brains();
        assert!(l.contains("#2 openrouter m key sk-o…bbbb") && l.contains("failed 11 times in a row") && l.contains("HTTP 401 key revoked"), "{l}");
        assert!(!l.contains("aaaaaaaa"), "keys stay hidden: {l}");
        assert!(brain_delete(&[3]).is_err() && brain_delete(&[]).is_err());
        let r = brain_delete(&[2]).unwrap();
        assert!(r.contains("Deleted 1 saved brain") && r.contains("previous") && r.contains("1 saved brains left"), "{r}");
        assert!(!state_file().with_file_name("fmm.prev.json").exists());
        assert!(brains().starts_with("#1 openrouter m key sk-o…aaaa"));

        forget();
        assert!(configure("chatgpt", "", "", None, None).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
