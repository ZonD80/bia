//! Who is who: names of people and groups, and what the model may call them.

use super::hub::{enc, Hub};
use super::{items, s};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

fn names() -> &'static Mutex<HashMap<String, String>> {
    static N: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    N.get_or_init(Default::default)
}

pub fn is_group(id: &str) -> bool {
    id.ends_with("@chatroom")
}

/// The name of a contact or group, "" when WeChat has none here.
pub fn name_of(hub: &Hub, id: &str) -> String {
    if id.is_empty() {
        return String::new();
    }
    if let Some(n) = names().lock().unwrap().get(id) {
        return n.clone();
    }
    let kind = if is_group(id) { "groups" } else { "contacts" };
    let name = hub
        .get(&format!("~/{kind}/{}", enc(id)))
        .map(|v| s(&v, "displayName").to_string())
        .unwrap_or_default();
    let name = if name == id { String::new() } else { name };
    if !name.is_empty() {
        names().lock().unwrap().insert(id.into(), name.clone());
    }
    name
}

/// The name of a group member: many are not contacts.
pub fn member_name(hub: &Hub, room: &str, id: &str) -> String {
    let name = name_of(hub, id);
    if !name.is_empty() || !is_group(room) {
        return name;
    }
    let name = hub
        .get(&format!("~/groups/{}/members/{}", enc(room), enc(id)))
        .map(|v| s(&v, "displayName").to_string())
        .unwrap_or_default();
    if !name.is_empty() {
        names().lock().unwrap().insert(id.into(), name.clone());
    }
    name
}

pub fn forget(id: &str) {
    names().lock().unwrap().remove(id);
}

pub fn members(hub: &Hub, room: &str) -> Result<Vec<Value>, String> {
    let mut out = Vec::new();
    let mut cursor = String::new();
    loop {
        let mut p = format!("~/groups/{}/members?limit=200", enc(room));
        if !cursor.is_empty() {
            p.push_str(&format!("&cursor={}", enc(&cursor)));
        }
        let page = hub.get(&p)?;
        out.extend(items(&page));
        cursor = s(&page, "nextCursor").to_string();
        if cursor.is_empty() || out.len() >= 2000 {
            return Ok(out);
        }
    }
}

fn person(c: &Value) -> Value {
    let id = s(c, "id");
    let relation = s(c, "relation");
    let mut about = Vec::new();
    let nick = s(c, "nickname");
    if !nick.is_empty() && nick != s(c, "displayName") {
        about.push(format!("nickname {nick}"));
    }
    if !s(c, "signature").is_empty() {
        about.push(s(c, "signature").to_string());
    }
    json!({"chat": id, "title": s(c, "displayName"), "username": s(c, "alias"), "group": is_group(id),
        "cannot_message": relation == "non_contact", "about": about.join(" — ")})
}

/// People and groups whose name, remark or WeChat ID matches; a person who is no contact yet is
/// looked up by their exact WeChat ID.
pub fn search(hub: &Hub, q: &str, limit: usize) -> Result<Vec<Value>, String> {
    let q = q.trim();
    let mut rows: Vec<Value> = Vec::new();
    for kind in ["contacts", "groups"] {
        let page = hub.get(&format!("~/{kind}?limit={limit}&search={}", enc(q)))?;
        rows.extend(items(&page).iter().map(person));
    }
    if rows.is_empty() && wechat_id(q) {
        if let Ok(f) = lookup(hub, q) {
            let known = s(&f, "contactId");
            rows.push(json!({"chat": if known.is_empty() { q } else { known }, "title": s(&f, "displayName"),
                "username": q, "group": false, "cannot_message": known.is_empty(),
                "about": if known.is_empty() { "not a contact yet: wechat_add_friend sends a friend request" } else { "" }}));
        }
    }
    rows.truncate(limit);
    Ok(rows)
}

fn wechat_id(q: &str) -> bool {
    q.len() >= 5
        && q.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'@' | b'.'))
}

pub fn lookup(hub: &Hub, q: &str) -> Result<Value, String> {
    hub.send("POST", "~/search/contacts", json!({"query": q}))
}

/// One person or group from what the model wrote: an id, a WeChat ID, @name or a name.
pub fn resolve(hub: &Hub, q: &str) -> Result<Value, String> {
    let q = q.trim();
    let q = q.strip_prefix("wechat:").unwrap_or(q);
    let kind = if is_group(q) { "groups" } else { "contacts" };
    if !q.contains(' ') {
        if let Ok(c) = hub.get(&format!("~/{kind}/{}", enc(q))) {
            if s(&c, "id") == q {
                return Ok(person(&c));
            }
        }
    }
    let q = q.trim_start_matches('@');
    let rows = search(hub, q, 20)?;
    let exact: Vec<&Value> = rows
        .iter()
        .filter(|r| {
            [s(r, "title"), s(r, "username"), s(r, "chat")]
                .iter()
                .any(|n| n.eq_ignore_ascii_case(q) || n.to_lowercase() == q.to_lowercase())
        })
        .collect();
    match (exact.as_slice(), rows.as_slice()) {
        ([one], _) => Ok((*one).clone()),
        ([], [one]) => Ok(one.clone()),
        ([], []) => Err(format!("nobody on WeChat here matches {q}")),
        _ => Err(format!(
            "{q} matches several: {}; pass the id",
            rows.iter()
                .take(8)
                .map(|r| format!("{} ({})", s(r, "title"), s(r, "chat")))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

pub fn resolve_id(hub: &Hub, q: &str) -> Result<String, String> {
    resolve(hub, q).map(|r| s(&r, "chat").to_string())
}

/// A member of `room` by id, WeChat ID or name.
pub fn resolve_member(hub: &Hub, room: &str, q: &str) -> Result<String, String> {
    let q = q
        .trim()
        .trim_start_matches("wechat:")
        .trim_start_matches('@');
    let all = members(hub, room)?;
    let hits: Vec<&Value> = all
        .iter()
        .filter(|m| {
            ["id", "alias", "displayName", "nickname", "roomDisplayName"]
                .iter()
                .any(|k| !s(m, k).is_empty() && s(m, k).to_lowercase() == q.to_lowercase())
        })
        .collect();
    match hits.as_slice() {
        [m] => Ok(s(m, "id").into()),
        [] => Err(format!("{q} is not a member of this group")),
        _ => Err(format!(
            "{q} matches several members; pass the id from wechat_group_info"
        )),
    }
}
