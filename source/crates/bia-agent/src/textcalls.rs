//! Tool calls a brain wrote as text. Open models served by llama.cpp, LM Studio, vLLM or
//! Ollama write their calls in their own markup, and the server turns it into structured
//! `tool_calls` only when it recognises it, often only for functions declared in the request.
//! bia declares `discover` alone (the rest are called by name after discover lists them), so a
//! Qwen model's `<function=bash>` can come back as plain text. Nothing would run, the model
//! would be told and write the same text again until the turn stopped. These calls are read
//! here and run as if the server had parsed them:
//!   Qwen3 / Qwen-Coder XML   <tool_call><function=NAME><parameter=KEY>VALUE</parameter></function></tool_call>
//!   Hermes / Qwen2.5 JSON    <tool_call>{"name": NAME, "arguments": {…}}</tool_call>
//!   invoke markup            <invoke name="NAME"><parameter name="KEY">VALUE</parameter></invoke>
//!   DeepSeek DSML            <｜DSML｜ calls><｜DSML｜ invoke name="NAME"><｜DSML｜ parameter name="KEY" string="true|false">VALUE</｜DSML｜ parameter></｜DSML｜ invoke></｜DSML｜ calls>
//!                            (V4.1; V4 and V3.2 have no space after the token; see `dsml`)
//! A name must be a known function; `d discover` (a stray token before it) is read as
//! `discover`. Values are typed by the function's schema: XML values are strings.
use crate::tools::{ToolCall, ToolSpec};
use regex::Regex;
use serde_json::{Map, Value};
use std::sync::OnceLock;

/// The calls in `text` and the text before the first one; None when there is no markup
/// or a call in it cannot be read (unknown function, broken JSON): then the model is told.
pub fn parse(text: &str, specs: &[ToolSpec]) -> Option<(String, Vec<ToolCall>)> {
    // markup inside a DSML value (a script about tool calls) is that value, not a call
    if let Some(first) = dsml_start(text) {
        let calls = dsml(&text[first..])?
            .into_iter()
            .enumerate()
            .map(|(i, (name, args))| {
                let name = known_name(&name, specs)?;
                let args = typed(&name, args, specs);
                Some(ToolCall {
                    id: format!("text{}", i + 1),
                    name,
                    args,
                    sig: String::new(),
                })
            })
            .collect::<Option<Vec<_>>>()?;
        return Some((text[..first].trim_end().to_string(), calls));
    }
    let starts = [
        "<tool_call",
        "<function=",
        "<function_call",
        "<invoke",
    ];
    let first = starts.iter().filter_map(|t| text.find(t)).min()?;
    let mut calls = vec![];
    let mut any = false;
    for (name, args) in qwen_xml(text)
        .into_iter()
        .chain(invoke_xml(text))
        .chain(hermes_json(text))
    {
        any = true;
        let name = known_name(&name, specs)?;
        let args = typed(&name, args, specs);
        calls.push(ToolCall {
            id: format!("text{}", calls.len() + 1),
            name,
            args,
            sig: String::new(),
        });
    }
    if !any {
        return None;
    }
    Some((text[..first].trim_end().to_string(), calls))
}

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pat).unwrap())
}

/// The DSML token as models write it: ｜DSML｜, also with plain or missing bars.
const DSML: &str = r"[｜|]?[ ]?DSML[ ]?[｜|]?\s*";

/// Where DSML calls begin: an opening tag at the start of a line. Markup quoted inside a
/// sentence is not a call.
pub fn dsml_start(text: &str) -> Option<usize> {
    static S: OnceLock<Regex> = OnceLock::new();
    let s = re_with(&S, || {
        format!(r"(?m)^[ \t]*(<{DSML}(?:(?:tool_|function_)?calls\s*>|invoke\s+name=))")
    });
    s.captures(text).map(|c| c.get(1).unwrap().start())
}

/// DeepSeek's own markup, from its opening tag to the end of the reply. Seen from
/// deepseek-v4.1-flash through OpenRouter (2026-10 to 2026-12): whole `calls` blocks, bare
/// `invoke`s without the block, tags closed as `</｜DSML｜>` or `</DSML｜>`, and the same
/// parameter written twice. The closing tags may be sloppy, the rest may not: a value or a
/// call without an end (a reply cut off), broken JSON, or text after the calls (an example in
/// an explanation) gives None, because half a shell command must not run.
fn dsml(text: &str) -> Option<Vec<(String, Map<String, Value>)>> {
    static T: OnceLock<[Regex; 4]> = OnceLock::new();
    let [block, invoke, param, close] = T.get_or_init(|| {
        [
            format!(r"^<{DSML}(?:tool_|function_)?calls\s*>"),
            format!(r#"^<{DSML}invoke\s+name="([^"<>]+)"\s*>"#),
            format!(r#"^<{DSML}parameter\s+name="([^"<>]+)"(?:\s+string="(true|false)")?\s*>"#),
            format!(r"</{DSML}(\w*)\s*>"),
        ]
        .map(|p| Regex::new(&p).unwrap())
    });
    let mut out: Vec<(String, Map<String, Value>)> = vec![];
    // the call being read has not ended yet
    let mut open = false;
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        if let Some(m) = block.find(rest) {
            if open {
                return None;
            }
            rest = &rest[m.end()..];
        } else if let Some(c) = invoke.captures(rest) {
            if open {
                return None;
            }
            out.push((c[1].trim().to_string(), Map::new()));
            open = true;
            rest = &rest[c[0].len()..];
        } else if let Some(c) = param.captures(rest) {
            if !open {
                return None;
            }
            let body = &rest[c[0].len()..];
            let end = close.captures(body)?;
            if !matches!(&end[1], "" | "parameter") {
                return None;
            }
            let at = end.get(0).unwrap();
            let raw = &body[..at.start()];
            let value = if c.get(2).is_some_and(|s| s.as_str() == "false") {
                dsml_json(raw)?
            } else {
                Value::String(raw.to_string())
            };
            let args = &mut out.last_mut()?.1;
            match (args.get_mut(&c[1]), value) {
                // `arguments` given in two parts (or twice the same)
                (Some(Value::Object(old)), Value::Object(new)) => old.extend(new),
                (_, value) => {
                    args.insert(c[1].to_string(), value);
                }
            }
            rest = &body[at.end()..];
        } else if let Some(m) = close.find(rest).filter(|m| m.start() == 0) {
            open = false;
            rest = &rest[m.end()..];
        } else {
            return None;
        }
        rest = rest.trim_start();
    }
    (!open && !out.is_empty()).then_some(out)
}

/// A `string="false"` value: JSON. A bare word (`bash`) is a string the model marked wrong;
/// an object or a list that does not parse cannot be trusted.
fn dsml_json(raw: &str) -> Option<Value> {
    let t = raw.trim();
    match serde_json::from_str::<Value>(t) {
        Ok(v) => Some(v),
        Err(_) if t.starts_with(['{', '[', '"']) => None,
        Err(_) => Some(Value::String(t.to_string())),
    }
}

fn re_with(cell: &'static OnceLock<Regex>, pat: impl Fn() -> String) -> &'static Regex {
    cell.get_or_init(|| Regex::new(&pat()).unwrap())
}

/// `<function=NAME> <parameter=KEY>VALUE</parameter> … </function>`
fn qwen_xml(text: &str) -> Vec<(String, Map<String, Value>)> {
    static F: OnceLock<Regex> = OnceLock::new();
    let f = re(&F, r"(?s)<function=([^>\n]+)>(.*?)(?:</function>|</tool_call>|\z)");
    f.captures_iter(text)
        .map(|c| {
            let mut args = Map::new();
            // a parameter ends at </parameter>, or unclosed at the next one or the call's end
            for part in c[2].split("<parameter=").skip(1) {
                let Some((key, rest)) = part.split_once('>') else {
                    continue;
                };
                let value = rest.split("</parameter>").next().unwrap_or(rest);
                args.insert(key.trim().to_string(), Value::String(xml_value(value)));
            }
            (c[1].trim().to_string(), args)
        })
        .collect()
}

/// `<invoke name="NAME"> <parameter name="KEY">VALUE</parameter> … </invoke>`
fn invoke_xml(text: &str) -> Vec<(String, Map<String, Value>)> {
    static F: OnceLock<Regex> = OnceLock::new();
    static P: OnceLock<Regex> = OnceLock::new();
    let f = re(&F, r#"(?s)<invoke\s+name="([^"]+)"\s*>(.*?)(?:</invoke>|\z)"#);
    let p = re(&P, r#"(?s)<parameter\s+name="([^"]+)"\s*>(.*?)</parameter>"#);
    f.captures_iter(text)
        .map(|c| {
            let mut args = Map::new();
            for pc in p.captures_iter(&c[2]) {
                args.insert(pc[1].trim().to_string(), Value::String(xml_value(&pc[2])));
            }
            (c[1].trim().to_string(), args)
        })
        .collect()
}

/// `<tool_call>{"name": …, "arguments": …}</tool_call>` (also `<function_call>`); the
/// arguments may come as an object or as a JSON string.
fn hermes_json(text: &str) -> Vec<(String, Map<String, Value>)> {
    static J: OnceLock<Regex> = OnceLock::new();
    let j = re(
        &J,
        r"(?s)<(tool_call|function_call)>\s*(\{.*?\})\s*</(?:tool_call|function_call)>",
    );
    let mut out = vec![];
    for c in j.captures_iter(text) {
        let Ok(v) = serde_json::from_str::<Value>(&c[2]) else {
            // a JSON body that does not parse: a name that cannot be known makes parse() fail
            out.push((String::new(), Map::new()));
            continue;
        };
        let name = v["name"].as_str().unwrap_or("").to_string();
        let args = match v.get("arguments").or_else(|| v.get("parameters")) {
            Some(Value::Object(m)) => m.clone(),
            Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
                Ok(Value::Object(m)) => m,
                _ => Map::new(),
            },
            _ => Map::new(),
        };
        out.push((name, args));
    }
    out
}

/// A markup value: the template puts it on lines of its own, so one newline each side goes.
fn xml_value(v: &str) -> String {
    let v = v.strip_prefix("\r\n").or_else(|| v.strip_prefix('\n')).unwrap_or(v);
    let v = v.strip_suffix("\r\n").or_else(|| v.strip_suffix('\n')).unwrap_or(v);
    v.to_string()
}

fn known_name(name: &str, specs: &[ToolSpec]) -> Option<String> {
    let name = name.trim().trim_matches(['"', '\'', '`']);
    let known = |n: &str| specs.iter().any(|s| s.name == n);
    if known(name) {
        return Some(name.to_string());
    }
    // "d discover", "functions.bash", "tools/say"
    let last = name.rsplit([' ', '.', '/', ':']).next().unwrap_or("");
    known(last).then(|| last.to_string())
}

fn schema<'a>(name: &str, specs: &'a [ToolSpec]) -> Option<&'a Value> {
    specs
        .iter()
        .find(|s| s.name == name)
        .map(|s| &s.parameters["properties"])
}

/// String values made the type the schema asks for; discover(call=X, arguments=…) types
/// the inner arguments by X's schema.
fn typed(name: &str, args: Map<String, Value>, specs: &[ToolSpec]) -> Value {
    let props = schema(name, specs);
    let mut out = Map::new();
    for (k, v) in args {
        let ty = props.and_then(|p| p[&k]["type"].as_str());
        let v = match (&v, ty) {
            // a message id written as a JSON number
            (Value::Number(_) | Value::Bool(_), Some("string")) => Value::String(v.to_string()),
            _ => as_type(v, ty.unwrap_or("string")),
        };
        out.insert(k, v);
    }
    if name == "discover" {
        let inner = out.get("call").and_then(|c| c.as_str()).map(str::to_string);
        if let (Some(call), Some(Value::Object(a))) = (inner, out.get("arguments").cloned()) {
            if let Value::Object(t) = typed(&call, a, specs) {
                out.insert("arguments".into(), Value::Object(t));
            }
        }
    }
    Value::Object(out)
}

fn as_type(v: Value, ty: &str) -> Value {
    let Value::String(s) = &v else {
        return v;
    };
    let t = s.trim();
    match ty {
        "boolean" => match t.to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" => Value::Bool(true),
            "false" | "no" | "0" => Value::Bool(false),
            _ => v,
        },
        "integer" => t.parse::<i64>().map(Value::from).unwrap_or(v),
        "number" => t
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .unwrap_or(v),
        "array" | "object" => match serde_json::from_str::<Value>(t) {
            Ok(j) if j.is_array() == (ty == "array") && (j.is_array() || j.is_object()) => j,
            // a single item for a list: ["…"]
            _ if ty == "array" && !t.is_empty() => Value::Array(vec![Value::String(t.into())]),
            _ => v,
        },
        _ => v,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn specs() -> Vec<ToolSpec> {
        let spec = |name: &str, props: Value| ToolSpec {
            name: name.into(),
            description: String::new(),
            parameters: json!({"type": "object", "properties": props}),
        };
        vec![
            spec(
                "discover",
                json!({"path": {"type": "string"}, "enable": {"type": "boolean"},
                       "call": {"type": "string"}, "arguments": {"type": "object"}}),
            ),
            spec(
                "bash",
                json!({"command": {"type": "string"}, "timeout_secs": {"type": "integer"},
                       "for_ids": {"type": "array"}}),
            ),
            spec(
                "say",
                json!({"message": {"type": "string"}, "answered": {"type": "array"}}),
            ),
        ]
    }

    #[test]
    fn qwen_xml_as_dima_wrote_it() {
        // 2026-12-17, Qwen4-35B-A3B on a home server: twice the same, then the turn stopped
        let t = "<tool_call>\n<function=bash>\n<parameter=command>\ndocker ps --format '{{.Names}}'; echo \"a<b\"\n</parameter>\n<parameter=timeout_secs>\n60\n</parameter>\n</function>\n</tool_call>";
        let (before, calls) = parse(t, &specs()).unwrap();
        assert_eq!(before, "");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "bash");
        assert_eq!(
            calls[0].args,
            json!({"command": "docker ps --format '{{.Names}}'; echo \"a<b\"", "timeout_secs": 60})
        );
    }

    #[test]
    fn a_stray_token_before_the_name_and_python_booleans() {
        let t = "<tool_call>\n<function=d discover>\n<parameter=path>\nshell\n</parameter>\n<parameter=enable>\nTrue\n</parameter>\n</function>\n</tool_call>";
        let (_, calls) = parse(t, &specs()).unwrap();
        assert_eq!(calls[0].name, "discover");
        assert_eq!(calls[0].args, json!({"path": "shell", "enable": true}));
    }

    #[test]
    fn text_before_and_two_calls() {
        let t = "Checking.\n<tool_call>\n<function=bash>\n<parameter=command>\nls\n</parameter>\n</function>\n</tool_call>\n<tool_call>\n<function=say>\n<parameter=message>\nline 1\nline 2\n</parameter>\n<parameter=answered>\n[\"w1\"]\n</parameter>\n</function>\n</tool_call>";
        let (before, calls) = parse(t, &specs()).unwrap();
        assert_eq!(before, "Checking.");
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].args, json!({"message": "line 1\nline 2", "answered": ["w1"]}));
        assert_ne!(calls[0].id, calls[1].id);
    }

    #[test]
    fn hermes_json_with_string_arguments_and_discover_inner_types() {
        let t = r#"<tool_call>
{"name": "discover", "arguments": "{\"call\": \"bash\", \"arguments\": {\"command\": \"uptime\", \"timeout_secs\": \"30\"}}"}
</tool_call>"#;
        let (_, calls) = parse(t, &specs()).unwrap();
        assert_eq!(calls[0].name, "discover");
        assert_eq!(
            calls[0].args,
            json!({"call": "bash", "arguments": {"command": "uptime", "timeout_secs": 30}})
        );
    }

    #[test]
    fn invoke_markup() {
        let t = "<invoke name=\"say\">\n<parameter name=\"message\">hi</parameter>\n<parameter name=\"answered\">w7</parameter>\n</invoke>";
        let (_, calls) = parse(t, &specs()).unwrap();
        assert_eq!(calls[0].args, json!({"message": "hi", "answered": ["w7"]}));
    }

    #[test]
    fn an_unclosed_call_at_the_end_of_the_reply() {
        let t = "<tool_call>\n<function=bash>\n<parameter=command>\nuname -a\n";
        let (_, calls) = parse(t, &specs()).unwrap();
        assert_eq!(calls[0].args, json!({"command": "uname -a"}));
    }

    #[test]
    fn unknown_functions_broken_json_and_plain_text_are_not_run() {
        let s = specs();
        assert!(parse("<tool_call>\n<function=rm_everything>\n</function>", &s).is_none());
        assert!(parse("<tool_call>{\"name\": \"bash\", </tool_call>", &s).is_none());
        assert!(parse("I will run bash(command=ls) next.", &s).is_none());
        assert!(parse("", &s).is_none());
    }

    #[test]
    fn dsml_block_with_discover_as_deepseek_wrote_it() {
        let t = "Let me patch it.\n\n<｜DSML｜ calls>\n<｜DSML｜ invoke name=\"discover\">\n<｜DSML｜ parameter name=\"arguments\" string=\"false\">{\"command\": \"grep -c '<tool_call>' a | tail -1\", \"timeout_secs\": 30}</｜DSML｜ parameter>\n<｜DSML｜ parameter name=\"call\" string=\"false\">bash</｜DSML｜ parameter>\n</｜DSML｜ invoke>\n</｜DSML｜ calls>";
        let (before, calls) = parse(t, &specs()).unwrap();
        assert_eq!(before, "Let me patch it.");
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].name, "discover");
        assert_eq!(
            calls[0].args,
            json!({"call": "bash", "arguments": {"command": "grep -c '<tool_call>' a | tail -1", "timeout_secs": 30}})
        );
        // V4 and V3.2: no space after the token
        for (block, v) in [("tool_calls", "V4"), ("function_calls", "V3.2")] {
            let t = t.replace("｜ calls", &format!("｜{block}")).replace("｜DSML｜ ", "｜DSML｜");
            assert_eq!(parse(&t, &specs()).unwrap().1[0].args, calls[0].args, "{v}");
        }
    }

    #[test]
    fn dsml_bare_invokes_and_sloppy_closing_tags() {
        // no block around them, two calls back to back
        let t = "<｜DSML｜ invoke name=\"say\">\n<｜DSML｜ parameter name=\"message\" string=\"true\">a <b> & c\nd</｜DSML｜ parameter>\n</｜DSML｜ invoke><｜DSML｜ invoke name=\"bash\">\n<｜DSML｜ parameter name=\"command\" string=\"true\">date -u</｜DSML｜ parameter>\n<｜DSML｜ parameter name=\"for_ids\" string=\"false\">[\"8118\"]</｜DSML｜ parameter>\n</｜DSML｜ invoke>";
        let (_, calls) = parse(t, &specs()).unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].args, json!({"message": "a <b> & c\nd"}));
        assert_eq!(calls[1].args, json!({"command": "date -u", "for_ids": ["8118"]}));
        // a call without parameters closed by nameless tags, then a block that never closes
        let t = "<｜DSML｜ invoke name=\"discover\">\n\n</|DSML｜>\n</DSML｜>\n\n<｜DSML｜ calls>\n<｜DSML｜ invoke name=\"bash\">\n<｜DSML｜ parameter name=\"command\" string=\"true\">uptime</｜DSML｜>\n<｜DSML｜ parameter name=\"timeout_secs\" string=\"false\">20</｜DSML｜>\n</｜DSML｜ invoke>";
        let (_, calls) = parse(t, &specs()).unwrap();
        assert_eq!(calls[0].args, json!({}));
        assert_eq!(calls[1].args, json!({"command": "uptime", "timeout_secs": 20}));
    }

    #[test]
    fn dsml_arguments_in_two_parts_are_joined() {
        let t = "<｜DSML｜ invoke name=\"discover\">\n<｜DSML｜ parameter name=\"arguments\" string=\"false\">{\"answered\": [\"w1\"]}</｜DSML｜ parameter>\n<｜DSML｜ parameter name=\"call\" string=\"true\">say</｜DSML｜ parameter>\n<｜DSML｜ parameter name=\"arguments\" string=\"false\">{\"message\": \"hi\"}</｜DSML｜ parameter>\n</｜DSML｜ invoke>";
        assert_eq!(
            parse(t, &specs()).unwrap().1[0].args,
            json!({"call": "say", "arguments": {"answered": ["w1"], "message": "hi"}})
        );
    }

    #[test]
    fn dsml_cut_broken_or_quoted_is_not_run() {
        let s = specs();
        let p = "<｜DSML｜ invoke name=\"bash\">\n<｜DSML｜ parameter name=\"command\" string=\"true\">rm -rf /tmp/a";
        let whole = format!("{p}</｜DSML｜ parameter>\n</｜DSML｜ invoke>");
        assert!(parse(&whole, &s).is_some());
        // cut off in the value, after it, or in a closing tag
        assert!(parse(p, &s).is_none());
        assert!(parse(&format!("{p}</｜DSML｜ parameter>\n"), &s).is_none());
        assert!(parse(&format!("{p}</｜DSML｜ param"), &s).is_none());
        // the value ran into the end of the call
        assert!(parse(&format!("{p}</｜DSML｜ invoke>"), &s).is_none());
        // an example in an explanation
        assert!(parse(&format!("It writes {whole}"), &s).is_none());
        assert!(parse(&format!("```\n{whole}\n```\nThat is the format."), &s).is_none());
        // unknown function, broken arguments
        assert!(parse(&whole.replace("\"bash\"", "\"nope\""), &s).is_none());
        let broken = "<｜DSML｜ invoke name=\"discover\">\n<｜DSML｜ parameter name=\"arguments\" string=\"false\">{\"command\": \"ls</｜DSML｜ parameter>\\u0000call>bash</｜DSML｜ parameter>\n</｜DSML｜ invoke>";
        assert!(parse(broken, &s).is_none());
    }
}
