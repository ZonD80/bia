//! "system" MCP: the brains in models.json (with Login with ChatGPT), HITL tasks, file links and phone app links. Disks, network, curl and ss are Debian via bash.
//! The web server, its certificates and chats are the web MCP.
mod chatgpt;
mod models;
mod hitl;
#[path = "../../listen.rs"]
mod listen;

use bia_mcp::{arg_str_opt, arg_u32_opt, Server};
use serde_json::json;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // the land ISO's new-bia install (--configure-fmm: its name before 2.9.0)
    if matches!(args.first().map(String::as_str), Some("--configure-model" | "--configure-fmm")) {
        std::process::exit(models::cli(args.iter().any(|a| a == "--check")));
    }
    Server::new("system", env!("CARGO_PKG_VERSION"))
        .tool("model_use", "Set the brain bia thinks with and put it first in models.json: an API key of any provider, or any API's address with its model ID. Leave out what root did not give: the provider comes from the key (OpenRouter, OpenAI, Anthropic, Gemini, xAI, DeepSeek, Qwen); a key no provider issues needs base_url (e.g. https://llm.example.com/v1) and model, and the API's first answer tells OpenAI style from Anthropic. Only model: the same API and key as the brain, another model. provider=chatgpt (no key) thinks with the ChatGPT sign-in kept from model_chatgpt; provider=bllm (no key) with root's home computer paired with web_bllm_pair (model: one of its models, default its first). The new brain is tested with this conversation before it thinks; if that fails, or its first real reply fails, the brain before comes back. models.json keeps every brain: the others are the fallbacks, tried in order.",
            json!({"type": "object", "properties": {
                "api_key": {"type": "string", "description": "the API's secret key (none for provider=chatgpt or bllm, or a local server without one)"},
                "model": {"type": "string", "description": "the model ID at that API, e.g. deepseek/deepseek-v4.1-flash-1017, gpt-5, claude-opus-4-6, gemini-4-argon, grok-4.6, deepseek-chat, qwen-max; optional for a known provider (its default)"},
                "base_url": {"type": "string", "description": "the API's address, e.g. https://llm.example.com/v1 or http://127.0.0.1:8080/v1; needed for a key no known provider issues"},
                "provider": {"type": "string", "description": "optional: openrouter, openai, anthropic, gemini, xai, deepseek, qwen, chatgpt (the saved sign-in) or bllm (root's home computer). Detected from the key when left out."},
                "api": {"type": "string", "description": "optional: openai or anthropic, the API's wire format, when known; else found by asking it"},
                "ctx": {"type": "integer", "description": "optional: context budget in tokens. Default 131072, or what this brain had before."}}}),
            |_, a| models::use_model(arg_str_opt(&a, "provider").unwrap_or(""), arg_str_opt(&a, "api_key").unwrap_or(""), arg_str_opt(&a, "model").unwrap_or(""), arg_str_opt(&a, "base_url").unwrap_or(""), arg_str_opt(&a, "api").unwrap_or(""), arg_u32_opt(&a, "ctx")).map_err(|e| format!("{e:#}")))
        .tool("model_chatgpt", "Let root make their ChatGPT plan (Plus, Pro, Business) bia's brain with a Login with ChatGPT button: no API key. Serves a page with the button on bia (127.0.0.1) and a web console task page that shows bia's screen. You get a job id now and, right after, a system|model message: then open that page in Chrome with chrome_new_page (mcp/chrome) and tell the person with say to switch to Chrome and press Login with ChatGPT. After the sign-in the page lists the account's models and they press Continue; the result arrives as system|job:<id>. Never press the button or sign in yourself. Needs Chrome on bia: if it is missing the call fails: enable mcp/chrome, run chrome_install and follow it, then call again. Only when root asks.",
            json!({"type": "object", "properties": {
                "model": {"type": "string", "description": "optional: model to preselect, only if the user named one. Default: the gpt-6.1-sol model. The person can still pick another."},
                "email": {"type": "string", "description": "optional: the ChatGPT account's email, if the user said it"},
                "timeout_secs": {"type": "integer", "description": "optional: give up after this many seconds. Default 1800, 0 waits forever."}}}),
            chatgpt::login)
        .tool("model_list", "List every brain in models.json, numbered: the first thinks, the others are the fallbacks in the order they are tried. Keys hidden; failures in a row and when each last answered.", json!({"type": "object", "properties": {}}),
            |_, _| Ok(models::list()))
        .tool("model_pick", "Think with brain #number from model_list (it moves to the top). Tested like model_use: the brain before comes back if it fails.",
            json!({"type": "object", "required": ["number"], "properties": {
                "number": {"type": "integer", "description": "the #number from model_list"}}}),
            |_, a| models::pick(a["number"].as_u64().unwrap_or(0)).map_err(|e| format!("{e:#}")))
        .tool("model_back", "Think again with the brain from before the last switch (the second in models.json). Calling it again swaps back.", json!({"type": "object", "properties": {}}),
            |_, _| models::back().map_err(|e| format!("{e:#}")))
        .tool("model_delete", "Delete brains by their model_list numbers, so the fallback stops trying them. Ask root first, unless its error shows it can never work again (a revoked or deleted key, a model that no longer exists).",
            json!({"type": "object", "required": ["numbers"], "properties": {
                "numbers": {"type": "array", "items": {"type": "integer"}, "description": "the #numbers from model_list, e.g. [3, 5]"}}}),
            |_, a| {
                let n: Vec<u64> = a["numbers"].as_array().map(|v| v.iter().filter_map(serde_json::Value::as_u64).collect()).unwrap_or_default();
                models::delete(&n).map_err(|e| format!("{e:#}"))
            })
        .tool(
            "share_file",
            "Make a download link for a file under /home/bia/files. path example: out/report.pdf. Send the returned link with say. Do not change the link.",
            json!({"type": "object", "required": ["path"], "properties": {
                "path": {"type": "string", "description": "file under /home/bia/files, for example out/report.pdf"},
                "identity": {"type": "string", "description": "optional: who you send it to, root (default) or an addressbook contact id. The phone link carries a one-time key for them."}
            }}),
            hitl::share,
        )
        .tool(
            "app_link",
            "Make a link that opens bia's web app in the bia deploy phone app: the chat, or another page path, for root or a contact (identity). It carries a one-time key for them. Send it with say in their own chat; the reply names the app's store links.",
            json!({"type": "object", "properties": {
                "path": {"type": "string", "description": "optional: page of bia's web app, for example /#task/<id> (a human task). Default / (the chat)."},
                "identity": {"type": "string", "description": "optional: who you send it to, root (default) or an addressbook contact id. The link carries a one-time key for them."}
            }}),
            hitl::app_link_tool,
        )
        .tool(
            "ask_human",
            "Ask the person to finish a step you cannot do, such as a captcha. You get a job id now. The result arrives later as system|job:<id>. Send the links from the log with say: the web console link for a computer and the phone link, which opens the task in the bia deploy app.",
            json!({"type": "object", "required": ["title"], "properties": {
                "title": {"type": "string", "description": "short name the person will see"},
                "message": {"type": "string", "description": "what the person should do"},
                "timeout_secs": {"type": "integer", "description": "give up after this many seconds. 0 waits until they press Done."}
            }}),
            hitl::ask,
        )
        .run();
}
