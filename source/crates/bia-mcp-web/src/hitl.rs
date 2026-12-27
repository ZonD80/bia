//! Human-in-the-loop tasks: list/complete files written by system_ask_human.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub fn dir(files: &Path) -> PathBuf {
    files.join("state").join("hitl")
}

fn safe_id(id: &str) -> Option<&str> {
    let id = id.trim();
    if (4..=16).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric()) {
        Some(id)
    } else {
        None
    }
}

/// `POST /v1/hitl/<id>/<action>`: the id and the action.
pub fn api_action(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("/v1/hitl/")?;
    let (id, action) = rest.split_once('/')?;
    Some((safe_id(id)?, action))
}

pub fn list(files: &Path) -> Value {
    let mut tasks = vec![];
    if let Ok(rd) = std::fs::read_dir(dir(files)) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !name.ends_with(".json") {
                continue;
            }
            let id = name.trim_end_matches(".json").to_string();
            if dir(files).join(format!("{id}.result")).exists() {
                continue;
            }
            let Ok(b) = std::fs::read(e.path()) else {
                continue;
            };
            let Ok(mut v) = serde_json::from_slice::<Value>(&b) else {
                continue;
            };
            v["id"] = json!(id);
            tasks.push(v);
        }
    }
    tasks.sort_by(|a, b| {
        let ta = a.get("created").and_then(|x| x.as_u64()).unwrap_or(0);
        let tb = b.get("created").and_then(|x| x.as_u64()).unwrap_or(0);
        ta.cmp(&tb)
    });
    json!({"tasks": tasks})
}

pub fn get(files: &Path, id: &str) -> Option<Value> {
    let id = safe_id(id)?;
    let p = dir(files).join(format!("{id}.json"));
    let b = std::fs::read(p).ok()?;
    let mut v: Value = serde_json::from_slice(&b).ok()?;
    v["id"] = json!(id);
    v["done"] = json!(dir(files).join(format!("{id}.result")).exists());
    Some(v)
}

/// `model`: the choice on a Login with ChatGPT task.
pub fn finish(files: &Path, id: &str, ok: bool, note: &str, model: &str) -> Result<(), String> {
    let id = safe_id(id).ok_or_else(|| "bad id".to_string())?;
    if get(files, id).is_none() {
        return Err("no such task".into());
    }
    let p = dir(files).join(format!("{id}.result"));
    let body = json!({"status": if ok { "done" } else { "failed" }, "note": note, "model": model});
    std::fs::write(
        &p,
        serde_json::to_vec_pretty(&body).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    unsafe { libc::sync() };
    Ok(())
}
