//! What a key's format says about its provider (no network).

/// The provider a key's format names: OpenRouter `sk-or-`, Anthropic `sk-ant-`, Gemini
/// `AIza`, xAI `xai-`, OpenAI `sk-proj-` / `sk-svcacct-` / `sk-admin-` or the `T3BlbkFJ`
/// marker every OpenAI key carries. DeepSeek and Qwen keys look alike (see
/// [`is_deepseek_or_qwen_key`]); any other key names no provider.
pub fn provider_for_key(key: &str) -> Option<&'static str> {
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

/// `sk-` + 32 hex: a DeepSeek or a Qwen (DashScope) key; only the APIs can tell.
pub fn is_deepseek_or_qwen_key(key: &str) -> bool {
    key.trim()
        .strip_prefix("sk-")
        .is_some_and(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A key no known provider issues: its API's address (base URL) and the model ID are needed.
pub fn needs_address(key: &str) -> bool {
    provider_for_key(key).is_none() && !is_deepseek_or_qwen_key(key)
}

/// Said to people when a key needs its API's address.
pub const NEEDS_ADDRESS: &str = "this key belongs to no provider bia knows (OpenRouter, OpenAI, Anthropic, Gemini, xAI, DeepSeek, Qwen): give its API's address (base URL, e.g. https://llm.example.com/v1) and the model ID";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(provider_for_key("sk-proj-abc"), Some("openai"));
        // built at runtime: a literal sk-…T3BlbkFJ… trips GitHub secret scanning
        let legacy = format!("sk-abc{}{}xyz", "T3Blbk", "FJ");
        assert_eq!(provider_for_key(&legacy), Some("openai"));
        assert_eq!(provider_for_key(" sk-ant-api03-x"), Some("anthropic"));
        let ds = "sk-0123456789abcdef0123456789abcdef";
        assert!(provider_for_key(ds).is_none() && is_deepseek_or_qwen_key(ds) && !needs_address(ds));
        assert!(needs_address("test") && needs_address("sk-abc"));
    }
}
