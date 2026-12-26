//! Human-in-the-loop tasks: list/complete files written by system_ask_human.
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};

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

pub fn dl_parts(path: &str) -> Option<(String, bool)> {
    let rest = path.strip_prefix("/dl/")?;
    let (id, extra) = rest.split_once('/').unwrap_or((rest, ""));
    let id = safe_id(id)?;
    if extra.is_empty() {
        return Some((id.to_string(), false));
    }
    if extra == "file" {
        return Some((id.to_string(), true));
    }
    None
}

fn under_files(files: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.starts_with('/') {
        return None;
    }
    let mut p = files.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(s) => p.push(s),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(p)
}

fn html_escape(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '&' => "&amp;".to_string(),
            '<' => "&lt;".to_string(),
            '>' => "&gt;".to_string(),
            '"' => "&quot;".to_string(),
            _ => c.to_string(),
        })
        .collect()
}

/// Relative path stored by system_share_file, if the record and the file still exist.
pub fn dl_open(files: &Path, id: &str) -> Option<(String, String, u64)> {
    let id = safe_id(id)?;
    let p = files.join("state").join("dl").join(format!("{id}.json"));
    let b = std::fs::read(p).ok()?;
    let v: Value = serde_json::from_slice(&b).ok()?;
    let rel = v.get("path").and_then(|x| x.as_str()).unwrap_or("").trim();
    let file = under_files(files, rel)?;
    let meta = std::fs::metadata(&file).ok()?;
    if !meta.is_file() {
        return None;
    }
    let name = v
        .get("name")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| file.file_name().and_then(|s| s.to_str()).unwrap_or("file"))
        .to_string();
    Some((rel.to_string(), name, meta.len()))
}

pub fn dl_page(id: &str, name: &str, rel: &str, size: u64) -> String {
    let name = html_escape(name);
    let rel = html_escape(rel);
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>bia · {name}</title>
<style>
body {{ margin:0; background:#0c0e12; color:#e8edf5; font:15px/1.4 ui-sans-serif, system-ui, sans-serif; }}
main {{ max-width:36rem; margin:10vh auto; padding:24px; }}
a {{ display:inline-block; margin-top:16px; background:#1558b0; color:#fff; text-decoration:none; padding:10px 16px; border-radius:8px; }}
p {{ color:#8b95a7; }}
</style></head>
<body><main>
<h1>{name}</h1>
<p>{rel} · {size} bytes</p>
<a href="/dl/{id}/file" download="{name}">Download</a>
</main></body></html>
"#
    )
}
