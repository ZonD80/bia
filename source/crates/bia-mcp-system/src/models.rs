//! The brains: $BIA_FILES/state/models.json, one ordered list (bia_models). The first entry
//! thinks; the others are the fallbacks. The agent reloads and tests the brain after every
//! model_* call that changes it, and puts the file back when the new one fails.
use anyhow::{bail, Result};
use bia_models::detect::{check_key, resolve, KeyCheck};
use bia_models::{mask, Entry, Models};
use std::path::PathBuf;

pub fn state_file() -> PathBuf {
    let files = std::env::var("BIA_FILES").unwrap_or_else(|_| "/home/bia/files".into());
    PathBuf::from(files).join("state").join(bia_models::FILE)
}

pub(crate) fn load() -> Models {
    Models::load(&state_file()).unwrap_or_default()
}

pub(crate) fn save(m: &Models) -> Result<()> {
    m.save(&state_file())?;
    unsafe { libc::sync() };
    Ok(())
}

/// Model the ChatGPT plan uses when none is named (same default as model_chatgpt).
pub(crate) const CHATGPT_DEFAULT_MODEL: &str = "gpt-6.1-sol";

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

const SWITCH: &str = "You now test it with this conversation and think with it if it answers; the brain before stays first if it does not, and comes back if its first real reply fails.";

/// model_use: make a brain from what root gave and put it first.
pub fn use_model(
    provider: &str,
    api_key: &str,
    model: &str,
    base_url: &str,
    api: &str,
    ctx: Option<u32>,
) -> Result<String> {
    let mut m = load();
    let provider = provider.trim().to_ascii_lowercase();
    let mut e = Entry {
        provider: provider.clone(),
        api: api.trim().to_ascii_lowercase(),
        api_key: api_key.trim().to_string(),
        model: model.trim().to_string(),
        base_url: base_url.trim().to_string(),
        ..Default::default()
    };
    if provider == "chatgpt" || e.api == "chatgpt" {
        if m.chatgpt.is_none() {
            bail!("no ChatGPT sign-in is saved: call model_chatgpt for Login with ChatGPT");
        }
        if e.model.is_empty() {
            e.model = m
                .models
                .iter()
                .find(|x| x.api == "chatgpt")
                .map(|x| x.model.clone())
                .unwrap_or_else(|| CHATGPT_DEFAULT_MODEL.into());
        }
    } else if provider.is_empty() && e.api_key.is_empty() && e.base_url.is_empty() {
        // only a model named: the same API as the brain, another model
        let Some(cur) = m.first().cloned() else {
            bail!("give an api_key, or the base_url of your own server (no brain yet to take another model from)");
        };
        if e.model.is_empty() {
            bail!("give an api_key, a model, or both");
        }
        e = Entry { model: e.model, ctx: 0, gguf: String::new(), ..cur.settings() };
        if !cur.gguf.is_empty() {
            bail!("bia's own local model runs one GGUF; give an api_key and model for another brain");
        }
    }
    let mut e = resolve(e).map_err(anyhow::Error::msg)?;
    // the context of the same brain listed before, else the default
    let listed = m.find(&e).map(|i| m.models[i].ctx).unwrap_or(0);
    e.ctx = ctx.map(|n| n.clamp(512, 2_000_000)).unwrap_or(listed);
    let label = e.label();
    let key = if e.api == "chatgpt" { "the ChatGPT sign-in".to_string() } else { format!("key {}", e.masked_key()) };
    let url = e.url();
    let ctx = e.ctx();
    m.put_first(e);
    save(&m)?;
    Ok(format!(
        "Brain set: {label} at {url}, {key}, context {ctx} tokens. {SWITCH} It is first in models.json, so it thinks again after every boot."
    ))
}

/// model_pick: entry #n (model_list numbers) thinks.
pub fn pick(n: u64) -> Result<String> {
    let mut m = load();
    let i = n as usize;
    if i == 0 || i > m.models.len() {
        bail!("no model #{n}; model_list shows {} model(s)", m.models.len());
    }
    if i == 1 {
        bail!("#1 {} is the brain already", m.models[0].label());
    }
    let label = m.models[i - 1].label();
    m.promote(i - 1);
    save(&m)?;
    Ok(format!("Brain set: #{n} {label} is first now. {SWITCH}"))
}

/// model_back: the brain before the last switch (the second entry) thinks again.
pub fn back() -> Result<String> {
    let mut m = load();
    if !m.back() {
        bail!("models.json lists no other brain to go back to");
    }
    save(&m)?;
    Ok(format!(
        "Brain set: back to {} (it was second); {} is second now, so model_back again swaps them. {SWITCH}",
        m.models[0].label(),
        m.models[1].label()
    ))
}

fn ago(t: u64) -> String {
    let s = now().saturating_sub(t);
    match s {
        0..=119 => "just now".into(),
        120..=7199 => format!("{} min ago", s / 60),
        7200..=172_799 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86_400),
    }
}

/// model_list: every brain, numbered, keys hidden.
pub fn list() -> String {
    let m = load();
    if m.models.is_empty() {
        return "models.json lists no brain. model_use sets one from an API key (any provider, or any API's address with a model ID).".into();
    }
    let mut out = vec![];
    for (i, e) in m.models.iter().enumerate() {
        let key = match e.api.as_str() {
            "chatgpt" => "ChatGPT sign-in".to_string(),
            _ if !e.gguf.is_empty() => format!("bia's own GGUF {}", e.gguf),
            _ if e.provider == "bllm" => "root's home computer (web_bllm_status)".to_string(),
            _ => format!("key {}", e.masked_key()),
        };
        let mut line = format!(
            "#{} {}{} — {} API at {}, {key}, context {}",
            i + 1,
            e.label(),
            if i == 0 { " (the brain)" } else { "" },
            e.api,
            e.url(),
            if e.gguf.is_empty() { e.ctx().to_string() } else if e.ctx > 0 { e.ctx.to_string() } else { "as it fits".into() }
        );
        if e.worked_at > 0 {
            line.push_str(&format!(", last answered {}", ago(e.worked_at)));
        }
        if e.fails > 0 {
            line.push_str(&format!(", failed {} times in a row (last {}: {})", e.fails, ago(e.failed_at), e.last_error));
        }
        out.push(line);
    }
    if let Some(a) = &m.chatgpt {
        out.push(format!(
            "ChatGPT sign-in saved{} (model_use provider=chatgpt thinks with it)",
            if a.email.is_empty() { String::new() } else { format!(" for {}", a.email) }
        ));
    }
    out.push("When the brain fails, the others are tried in this order.".into());
    out.push(voice_line(&m));
    out.join("\n")
}

/// model_use's fields that change the brain (the others, voice_*, only how bia hears and speaks).
pub const BRAIN_ARGS: [&str; 6] = ["api_key", "model", "base_url", "provider", "api", "ctx"];

/// model_use's voice_* fields as [`voice`] takes them; None when there are none.
pub fn voice_args(a: &serde_json::Value) -> Option<serde_json::Value> {
    let mut v = serde_json::Map::new();
    for (from, to) in [
        ("voice_cloud", "cloud"),
        ("voice_stt", "stt"),
        ("voice_stt_file", "stt_file"),
        ("voice_tts", "tts"),
        ("voice_name", "voice"),
        ("voice_silence_secs", "silence_secs"),
        ("voice_api_key", "api_key"),
        ("voice_reset", "reset"),
    ] {
        if let Some(x) = a.get(from).filter(|x| !x.is_null()) {
            v.insert(to.into(), x.clone());
        }
    }
    (!v.is_empty()).then_some(serde_json::Value::Object(v))
}

/// The voice part of model_use: how bia hears and speaks (models.json's voice section). Fields left out stay;
/// "" puts a field back to its default.
pub fn voice(a: &serde_json::Value) -> Result<String> {
    let mut m = load();
    let before = m.voice.clone();
    if a["reset"].as_bool() == Some(true) {
        m.voice = bia_models::Voice::default();
    }
    if let Some(c) = a["cloud"].as_bool() {
        m.voice.cloud = c;
    }
    let set = |field: &mut String, k: &str| {
        if let Some(v) = a[k].as_str() {
            *field = v.trim().to_string();
        }
    };
    set(&mut m.voice.stt, "stt");
    set(&mut m.voice.stt_file, "stt_file");
    set(&mut m.voice.tts, "tts");
    set(&mut m.voice.voice, "voice");
    set(&mut m.voice.api_key, "api_key");
    if let Some(x) = a["silence_secs"].as_f64() {
        if x != 0.0 && !(0.3..=3.0).contains(&x) {
            bail!("silence_secs is 0.3 to 3 (0 = the default {})", bia_models::Voice::SILENCE_SECS);
        }
        m.voice.silence_secs = x;
    }
    if m.voice != before {
        save(&m)?;
    }
    Ok(voice_line(&m))
}

/// The voice settings in words.
pub fn voice_line(m: &Models) -> String {
    let v = &m.voice;
    let or = |x: &str, d: &str| if x.is_empty() { format!("{d} (default)") } else { x.to_string() };
    if !v.cloud {
        return "Voice: this machine's speech models (cloud speech is off; model_use(voice_cloud=true) turns it on).".into();
    }
    let Some(key) = m.openrouter_key() else {
        return "Voice: this machine's speech models — there is no OpenRouter key (a brain at openrouter.ai, or model_use(voice_api_key=…) for speech only); with one, calls and voice notes go through the cloud.".into();
    };
    let whose = if v.api_key.is_empty() { "the brain list's OpenRouter key" } else { "its own key" };
    format!(
        "Voice: cloud through OpenRouter ({whose} {}): calls hear with {}, voice notes with {}, bia speaks with {} voice {}; a phrase ends after {} s of quiet. This machine's models are the fallback.",
        mask(&key),
        or(&v.stt, bia_models::Voice::STT),
        or(&v.stt_file, bia_models::Voice::STT_FILE),
        or(&v.tts, bia_models::Voice::TTS),
        if v.voice.is_empty() { "of bia's gender (sarah, george; river while it has none)".to_string() } else { v.voice.clone() },
        if v.silence_secs > 0.0 { v.silence_secs } else { bia_models::Voice::SILENCE_SECS },
    )
}

/// model_delete: remove brains by their model_list numbers.
pub fn delete(numbers: &[u64]) -> Result<String> {
    if numbers.is_empty() {
        bail!("numbers is required: the #numbers from model_list");
    }
    let mut m = load();
    let n = m.models.len() as u64;
    if let Some(bad) = numbers.iter().find(|x| **x == 0 || **x > n) {
        bail!("no model #{bad}; model_list shows {n}");
    }
    let mut idx: Vec<usize> = numbers.iter().map(|x| *x as usize - 1).collect();
    idx.sort_unstable();
    idx.dedup();
    if idx.len() as u64 == n {
        bail!("that would leave bia without a brain; model_use another one first");
    }
    let mut gone = vec![];
    for i in idx.into_iter().rev() {
        gone.push(m.models.remove(i).label());
    }
    save(&m)?;
    gone.reverse();
    Ok(format!(
        "Deleted {}: {}. {} left; the brain is {}.",
        gone.len(),
        gone.join(", "),
        m.models.len(),
        m.models[0].label()
    ))
}

/// `bia-mcp-system --configure-model [--check]`: the land ISO's new-bia install writes the
/// brain into the new disk ($BIA_FILES/state/models.json). Key, provider, model and address
/// come in BIA_MODEL_KEY, BIA_MODEL_PROVIDER, BIA_MODEL_MODEL and BIA_MODEL_BASE_URL (the
/// older BIA_FMM_* names too; not the command line, which ps shows). Exit 0 written, 1 wrong
/// input or refused key (nothing written), 3 written but the provider could not be asked.
pub fn cli(check: bool) -> i32 {
    let env = |k: &str| {
        std::env::var(format!("BIA_MODEL_{k}"))
            .or_else(|_| std::env::var(format!("BIA_FMM_{k}")))
            .unwrap_or_default()
    };
    let backup = std::fs::read(state_file()).ok();
    if let Err(e) = use_model(&env("PROVIDER"), &env("KEY"), &env("MODEL"), &env("BASE_URL"), "", None) {
        println!("{e:#}");
        return 1;
    }
    let m = load();
    let Some(e) = m.first().cloned() else {
        println!("nothing written");
        return 1;
    };
    if check && e.api != "chatgpt" {
        match check_key(&e) {
            KeyCheck::Accepted => {}
            KeyCheck::Refused(err) => {
                let f = state_file();
                match backup {
                    Some(b) => {
                        let _ = std::fs::write(&f, b);
                    }
                    None => {
                        let _ = std::fs::remove_file(&f);
                    }
                }
                println!("{err}");
                return 1;
            }
            KeyCheck::Unreachable(err) => {
                println!("{} (not checked: {err})", e.label());
                return 3;
            }
        }
    }
    if e.api_key.is_empty() {
        println!("{} (no key)", e.label());
    } else {
        println!("{} key {}", e.label(), mask(&e.api_key));
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_pick_back_list_delete() {
        let dir = std::env::temp_dir().join(format!("bia-models-mcp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("BIA_FILES", &dir);
        assert!(list().contains("lists no brain"));
        use_model("", "sk-or-v1-aaaaaaaa", "deepseek/deepseek-chat", "", "", None).unwrap();
        use_model("", "sk-ant-api03-bbbbbbbb", "", "", "", Some(65536)).unwrap();
        let m = load();
        assert_eq!(m.models.len(), 2);
        assert_eq!((m.models[0].label().as_str(), m.models[0].ctx), ("anthropic/claude-opus-4-6", 65536));
        // only a model: the same API as the brain
        use_model("", "", "claude-sonnet-5", "", "", None).unwrap();
        assert_eq!(load().models[0].label(), "anthropic/claude-sonnet-5");
        assert_eq!(load().models[0].api_key, "sk-ant-api03-bbbbbbbb");
        back().unwrap();
        assert_eq!(load().models[0].label(), "anthropic/claude-opus-4-6");
        pick(3).unwrap();
        assert_eq!(load().models[0].kind(), "openrouter");
        let l = list();
        assert!(l.starts_with("#1 openrouter/deepseek/deepseek-chat (the brain)") && l.contains("key sk-o…aaaa"), "{l}");
        assert!(!l.contains("bbbbbbbb-") && !l.contains("sk-ant-api03-bbbbbbbb"), "keys stay hidden: {l}");
        // a key no provider issues needs its address
        assert!(use_model("", "test", "m", "", "", None).unwrap_err().to_string().contains("base URL"));
        // ChatGPT needs a saved sign-in
        assert!(use_model("chatgpt", "", "", "", "", None).is_err());
        assert!(delete(&[1, 2, 3]).is_err() && delete(&[9]).is_err() && delete(&[]).is_err());
        let r = delete(&[1]).unwrap();
        assert!(r.contains("Deleted 1") && r.contains("2 left"), "{r}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
