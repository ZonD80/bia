//! Asking APIs: which provider takes a key, which API an address speaks, whether a key works.
//! One place for every app that sets a brain (bia-deploy on desktops, phones and the rescue
//! installer; bia's system MCP).
use crate::{api_base, is_deepseek_or_qwen_key, is_lan, preset, provider_for_key, Entry, NEEDS_ADDRESS};
use std::time::Duration;

/// Qwen keys from the mainland China region only work against this address.
pub const QWEN_CN: &str = "https://dashscope.aliyuncs.com/compatible-mode/v1";

fn agent(secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(secs)))
        .http_status_as_error(false)
        .user_agent("bia")
        .build()
        .into()
}

fn short(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect()
}

/// GET the model list of an OpenAI-style (`openai`) or Anthropic (`anthropic`) API at `base`.
/// Ok(status) when it answered at all; Err when it could not be reached.
fn list(api: &str, base: &str, key: &str) -> Result<(u16, String), String> {
    let a = agent(20);
    let req = if api == "anthropic" {
        a.get(&format!("{base}/v1/models"))
            .header("x-api-key", key.trim())
            .header("anthropic-version", "2023-06-01")
    } else {
        let r = a.get(&format!("{base}/models"));
        if key.trim().is_empty() {
            r
        } else {
            r.header("Authorization", &format!("Bearer {}", key.trim()))
        }
    };
    let r = req.call().map_err(|e| e.to_string())?;
    let st = r.status().as_u16();
    let body = r.into_body().read_to_string().unwrap_or_default();
    Ok((st, body))
}

/// DeepSeek, then Qwen international, then Qwen mainland China: which one takes `key`.
/// Returns the provider and the base_url (set only for a China key).
pub fn probe_key(key: &str) -> Result<(&'static str, String), String> {
    for (provider, base) in [("deepseek", ""), ("qwen", ""), ("qwen", QWEN_CN)] {
        let url = if base.is_empty() { preset(provider).map(|p| p.base_url).unwrap_or("") } else { base };
        if matches!(list("openai", url, key), Ok((200..=299, _))) {
            return Ok((provider, base.to_string()));
        }
    }
    Err("neither DeepSeek nor Qwen (DashScope) takes this key".into())
}

/// The API at `base` (a proxy, Strata, vLLM, LiteLLM, a self-hosted server), found by its
/// first answer to a one-token chat request for `model`: OpenAI style (`POST
/// …/chat/completions` with a Bearer key, at `base` or `base/v1`), else Anthropic style
/// (`POST …/v1/messages` with `x-api-key`). Returns the API (`openai` or `anthropic`) and the
/// base_url to use with it. The address may be the endpoint itself. A server on the local
/// network that does not speak HTTPS is asked over plain HTTP.
pub fn detect_api(base: &str, key: &str, model: &str) -> Result<(&'static str, String), String> {
    let mut b = api_base(base);
    if b.is_empty() {
        return Err("no API address (base URL)".into());
    }
    if model.trim().is_empty() {
        return Err("no model ID: the API is tried with the model bia will use".into());
    }
    if !b.starts_with("http://") && !b.starts_with("https://") {
        b = format!("https://{b}");
    }
    match detect_at(&b, key, model) {
        Err((e, true)) => {
            let plain = b.replacen("https://", "http://", 1);
            if is_lan(&b) {
                detect_at(&plain, key, model).map_err(|(e2, _)| e2)
            } else {
                Err(format!("{e}. That server does not speak HTTPS there; if it is yours, give the address as {plain}"))
            }
        }
        r => r.map_err(|(e, _)| e),
    }
}

/// `detect_api` at one address; the error says whether the server answered HTTPS with
/// something that is no TLS (a plain HTTP server).
fn detect_at(b: &str, key: &str, model: &str) -> Result<(&'static str, String), (String, bool)> {
    let b = b.to_string();
    let root = b.strip_suffix("/v1").unwrap_or(&b).trim_end_matches('/').to_string();
    let a = agent(120);
    let hello = serde_json::json!([{"role": "user", "content": "Say OK."}]);
    let body = serde_json::json!({"model": model.trim(), "messages": hello, "max_tokens": 1}).to_string();
    let mut seen = vec![];
    let mut candidates = vec![b.clone()];
    if !b.ends_with("/v1") {
        candidates.push(format!("{b}/v1"));
    }
    let key = key.trim();
    for o in candidates {
        let url = format!("{o}/chat/completions");
        let mut req = a.post(&url).header("Content-Type", "application/json");
        if !key.is_empty() {
            req = req.header("Authorization", &format!("Bearer {key}"));
        }
        match req.send(body.clone()) {
            Ok(r) if r.status().is_success() => return Ok(("openai", o)),
            Ok(r) => {
                let st = r.status().as_u16();
                let t = r.into_body().read_to_string().unwrap_or_default();
                seen.push(format!("{url}: HTTP {st} {}", short(&t)));
            }
            Err(e) => {
                let e = e.to_string();
                let not_tls = b.starts_with("https://") && e.contains("InvalidContentType");
                seen.push(format!("{url}: {e}"));
                if not_tls {
                    return Err((format!("{} did not answer: {}", model.trim(), seen.join("; ")), true));
                }
            }
        }
    }
    let url = format!("{root}/v1/messages");
    match a
        .post(&url)
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .header("Content-Type", "application/json")
        .send(body)
    {
        Ok(r) if r.status().is_success() => return Ok(("anthropic", root)),
        Ok(r) => {
            let st = r.status().as_u16();
            let t = r.into_body().read_to_string().unwrap_or_default();
            seen.push(format!("{url}: HTTP {st} {}", short(&t)));
        }
        Err(e) => seen.push(format!("{url}: {e}")),
    }
    Err((
        format!("{} did not answer at {b} in OpenAI or Anthropic style ({})", model.trim(), seen.join("; ")),
        false,
    ))
}

/// Make a complete entry from what a person gave: a key, and maybe a provider, an API
/// address, a model ID, a context. The provider comes from the key's format, else DeepSeek
/// or Qwen answer for theirs; a key no provider issues needs its API's address and the model
/// ID, and the API's first answer tells OpenAI style from Anthropic. Errors say what is
/// missing or wrong, in words for people.
pub fn resolve(mut e: Entry) -> Result<Entry, String> {
    e.provider = e.provider.trim().to_ascii_lowercase();
    match e.provider.as_str() {
        "claude" => e.provider = "anthropic".into(),
        "google" => e.provider = "gemini".into(),
        _ => {}
    }
    e.api_key = e.api_key.trim().to_string();
    e.base_url = api_base(&e.base_url);
    e.model = e.model.trim().to_string();
    e.api = e.api.trim().to_ascii_lowercase();
    if e.provider == "chatgpt" || e.api == "chatgpt" {
        e.provider = "chatgpt".into();
        e.api = "chatgpt".into();
        e.api_key.clear();
        e.normalize()?;
        return Ok(e);
    }
    if matches!(e.provider.as_str(), "bllm" | "local") {
        e.normalize()?;
        return Ok(e);
    }
    if !e.provider.is_empty() && preset(&e.provider).is_none() {
        return Err(format!(
            "unknown provider {}; use openrouter, openai, anthropic, gemini, xai, deepseek, qwen, chatgpt or bllm, or leave it out and give the API's address",
            e.provider
        ));
    }
    let detected = provider_for_key(&e.api_key);
    if e.provider.is_empty() && e.base_url.is_empty() {
        if let Some(p) = detected {
            e.provider = p.into();
        } else if is_deepseek_or_qwen_key(&e.api_key) {
            let (p, b) = probe_key(&e.api_key)?;
            e.provider = p.into();
            e.base_url = b;
        } else if e.api_key.is_empty() {
            return Err("api_key is required".into());
        } else {
            return Err(NEEDS_ADDRESS.into());
        }
    }
    if let Some(d) = detected.filter(|d| !e.provider.is_empty() && *d != e.provider && e.base_url.is_empty()) {
        return Err(format!("this is a {d} key, not {}; leave the provider out or set it to {d}", e.provider));
    }
    // another API's address and no wire format named: its first answer tells
    if e.provider.is_empty() && e.api.is_empty() {
        let mut probe = e.clone();
        probe.api = "openai".into();
        let known = probe.normalize().is_ok() && probe.kind() != host_kind(&probe);
        if known {
            // a known provider's address typed out (e.g. OpenRouter's): its preset
            e.provider = probe.kind();
        } else {
            let (api, base) = detect_api(&e.base_url, &e.api_key, &e.model)?;
            e.api = api.into();
            e.base_url = base;
        }
    }
    if e.model.is_empty() && preset(&e.provider).is_some() {
        crate::defaults::refresh();
        e.model = crate::defaults::default_model(&e.provider).unwrap_or_default();
    }
    e.normalize()?;
    Ok(e)
}

/// The host part an entry's kind falls back to (what `kind()` says for an unknown address).
fn host_kind(e: &Entry) -> String {
    let h = crate::host_of(&e.base_url);
    if h.is_empty() {
        "custom".into()
    } else {
        h
    }
}

/// Whether an entry's key works: its model list (OpenRouter: the key's page), no tokens spent.
pub enum KeyCheck {
    Accepted,
    Refused(String),
    Unreachable(String),
}

pub fn check_key(e: &Entry) -> KeyCheck {
    let base = e.url();
    let label = e.label();
    let res = if e.kind() == "openrouter" {
        let a = agent(20);
        a.get(&format!("{base}/key"))
            .header("Authorization", &format!("Bearer {}", e.api_key))
            .call()
            .map_err(|err| err.to_string())
            .map(|r| (r.status().as_u16(), String::new()))
    } else {
        list(&e.api, &base, &e.api_key)
    };
    match res {
        Ok((200..=299, _)) => KeyCheck::Accepted,
        Ok((c @ (400 | 401 | 403), _)) => KeyCheck::Refused(format!("{label} refused this key (HTTP {c})")),
        Ok((c, _)) => KeyCheck::Unreachable(format!("{label} answered HTTP {c}")),
        Err(err) => KeyCheck::Unreachable(format!("{label} did not answer: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};

    /// A server that answers `ok_path` with 200 when the key is right (or no header is named), 401 when not, else 404.
    fn fake_api(ok_path: &'static str, key_header: &'static str) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for c in l.incoming().flatten() {
                let mut r = BufReader::new(c.try_clone().unwrap());
                let mut line = String::new();
                let mut raw = vec![];
                let _ = r.read_until(b'\n', &mut raw);
                line.push_str(&String::from_utf8_lossy(&raw));
                if !line.starts_with("POST ") && !line.starts_with("GET ") {
                    let _ = (&c).write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
                    continue; // a TLS hello
                }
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
    fn own_server_without_a_key() {
        let api = fake_api("/v1/chat/completions", "");
        let i = |base: String| Entry { model: "q".into(), base_url: base, ..Default::default() };
        let host = api.strip_prefix("http://").unwrap().to_string();
        for base in [
            format!("{api}/v1"),
            format!("{api}/v1/chat/completions"),
            format!("https://{host}/v1/chat/completions"), // it speaks plain HTTP
            host.clone(),
        ] {
            let r = resolve(i(base.clone())).unwrap_or_else(|e| panic!("{base}: {e}"));
            assert_eq!((r.base_url, r.api.as_str()), (format!("{api}/v1"), "openai"), "{base}");
        }
    }

    #[test]
    fn unknown_keys_find_their_api() {
        let oa = fake_api("/v1/chat/completions", "authorization:");
        assert_eq!(detect_api(&oa, "test", "m").unwrap(), ("openai", format!("{oa}/v1")));
        assert_eq!(detect_api(&format!("{oa}/v1/"), "test", "m").unwrap(), ("openai", format!("{oa}/v1")));
        let an = fake_api("/v1/messages", "x-api-key:");
        assert_eq!(detect_api(&format!("{an}/v1"), "test", "m").unwrap(), ("anthropic", an.clone()));
        let e = detect_api(&oa, "wrong", "m").unwrap_err();
        assert!(e.contains("HTTP 401"), "{e}");
        assert!(detect_api(&oa, "test", "").is_err());
        let i = |base: &str| Entry { api_key: "test".into(), model: "m".into(), base_url: base.into(), ..Default::default() };
        assert_eq!(resolve(i("")).unwrap_err(), NEEDS_ADDRESS);
        let r = resolve(i(&oa)).unwrap();
        assert_eq!((r.api.as_str(), r.base_url.clone(), r.model.as_str()), ("openai", format!("{oa}/v1"), "m"));
        assert_eq!(resolve(i(&an)).unwrap().api, "anthropic");
        // a known provider's key or address needs no request
        let k = resolve(Entry { api_key: "sk-ant-api03-x".into(), ..Default::default() }).unwrap();
        assert_eq!((k.provider.as_str(), k.model.as_str()), ("anthropic", "claude-opus-4-6"));
        let o = resolve(Entry { api_key: "test".into(), model: "x".into(), base_url: "https://openrouter.ai/api/v1".into(), ..Default::default() }).unwrap();
        assert_eq!((o.provider.as_str(), o.api.as_str()), ("openrouter", "openai"));
        assert!(resolve(Entry { provider: "openrouter".into(), api_key: "sk-ant-x".into(), ..Default::default() }).unwrap_err().contains("anthropic key"));
        assert!(resolve(Entry { provider: "nope".into(), api_key: "k".into(), ..Default::default() }).is_err());
    }
}
