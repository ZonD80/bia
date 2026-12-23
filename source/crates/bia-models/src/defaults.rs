//! The model to start with when a key comes without one. The site's default-models.json
//! names it, so it changes without a release; the built-in one ([`crate::PRESETS`]) counts
//! until that file is read, and whenever it can't be. Only model IDs come from there: an API's
//! address never does.
use crate::{preset, PRESETS};
use std::collections::BTreeMap;
use std::sync::RwLock;

#[cfg(feature = "detect")]
pub const URL: &str = "https://ownbia.com/default-models.json";

static CURRENT: RwLock<BTreeMap<String, String>> = RwLock::new(BTreeMap::new());

/// The default for `provider` as known now; never waits for the network (see [`refresh`]).
pub fn default_model(provider: &str) -> Option<String> {
    let p = preset(provider)?;
    let cur = CURRENT.read().unwrap_or_else(|e| e.into_inner());
    Some(cur.get(p.provider).cloned().unwrap_or_else(|| p.default_model.to_string()))
}

/// Whether `model` is a default of `provider` (built in, or the site's), not someone's choice.
pub fn is_default(provider: &str, model: &str) -> bool {
    preset(provider).is_some_and(|p| p.default_model == model) || default_model(provider).as_deref() == Some(model)
}

/// The file's usable entries: known providers with something that looks like a model ID.
/// None: not such a file.
pub fn parse(json: &str) -> Option<BTreeMap<String, String>> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let ok = |id: &str| {
        !id.is_empty() && id.len() <= 200 && id.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:@~".contains(c))
    };
    Some(
        v.get("models")?
            .as_object()?
            .iter()
            .filter_map(|(p, id)| Some((p, id.as_str()?.trim())))
            // chatgpt: the account's own list decides
            .filter(|(p, id)| *p != "chatgpt" && PRESETS.iter().any(|x| x.provider == p.as_str()) && ok(id))
            .map(|(p, id)| (p.clone(), id.to_string()))
            .collect(),
    )
}

/// Read the site's file unless that was done lately. Waits at most a few seconds, so not for a
/// window's thread; on any failure the defaults stay as they are. $BIA_DEFAULT_MODELS_URL:
/// another address (tests), or `off`.
#[cfg(feature = "detect")]
pub fn refresh() {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
    if next.is_some_and(|t| Instant::now() < t) {
        return;
    }
    let url = std::env::var("BIA_DEFAULT_MODELS_URL").unwrap_or_else(|_| URL.into());
    let got = if url == "off" { None } else { fetch(&url) };
    *next = Some(Instant::now() + Duration::from_secs(if got.is_some() { 600 } else { 60 }));
    if let Some(m) = got {
        *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = m;
    }
}

#[cfg(feature = "detect")]
fn fetch(url: &str) -> Option<BTreeMap<String, String>> {
    let a: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(4)))
        .user_agent("bia")
        .build()
        .into();
    let mut r = a.get(url).call().ok()?;
    parse(&r.body_mut().with_config().limit(64 * 1024).read_to_string().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sites_file_names_every_provider() {
        let m = parse(include_str!("../../../../website/public/default-models.json")).expect("valid file");
        for p in PRESETS.iter().filter(|p| p.provider != "chatgpt") {
            assert!(m.contains_key(p.provider), "{} is missing or not a model ID", p.provider);
        }
    }

    #[test]
    fn only_known_providers_and_plain_ids_count() {
        let m = parse(r#"{"models":{"openrouter":" a/b-1:free ","evil":"x","xai":"two words","openai":5,"qwen":"","chatgpt":"x"}}"#).unwrap();
        assert_eq!(m.into_iter().collect::<Vec<_>>(), [("openrouter".to_string(), "a/b-1:free".to_string())]);
        assert!(parse("<!doctype html>").is_none());
        assert!(parse(r#"{"models":[]}"#).is_none());
    }

    #[cfg(feature = "detect")]
    #[test]
    fn the_file_wins_and_its_absence_changes_nothing() {
        use std::io::{Read, Write};
        let serve = |status: &'static str, body: &'static str| {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/default-models.json", l.local_addr().unwrap());
            std::thread::spawn(move || {
                let (mut s, _) = l.accept().unwrap();
                let _ = s.read(&mut [0; 2048]);
                let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
            url
        };
        assert!(fetch(&serve("404 Not Found", r#"{"models":{"gemini":"g-9"}}"#)).is_none());
        assert!(fetch("http://127.0.0.1:1/x").is_none());
        let built_in = preset("gemini").unwrap().default_model;
        assert_eq!(default_model("google").unwrap(), built_in);
        // the whole way: the address from the environment, then what an entry without a model gets
        std::env::set_var("BIA_DEFAULT_MODELS_URL", serve("200 OK", r#"{"models":{"gemini":"g-9"}}"#));
        let e = crate::detect::resolve(crate::Entry { provider: "gemini".into(), api_key: "AIzaTest".into(), ..Default::default() }).unwrap();
        assert_eq!(e.model, "g-9");
        assert!(is_default("gemini", "g-9") && is_default("gemini", built_in) && !is_default("gemini", "g-8"));
        assert_eq!(default_model("xai").unwrap(), preset("xai").unwrap().default_model);
    }
}
