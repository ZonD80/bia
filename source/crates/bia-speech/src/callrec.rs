//! The last calls, kept for debugging: `files/speech/calls/<UTC start>/` with
//! - `peer.wav` (`peer-2.wav`, …): the other side as it came in (rate and level untouched,
//!   so clipping shows), one per call `Listener`;
//! - `bia.wav`: what bia sent into the call, frame by frame from the pacer (silence too),
//!   so cut-off phrases are heard as they were;
//! - `events.jsonl`: each utterance (when, language identification, routes, text,
//!   dropped) and each phrase bia was told to say, `t` = seconds since the call started;
//! - `speech.log`: the speech diagnostics written during the call;
//! - `meta.json`: the call (chat key) and when each track started (`start` in seconds),
//!   to line the tracks up.
//!
//! A call is the time from the first track opening to the last one closing. Only the
//! newest `KEEP` calls stay. Audio stops being written after `MAX_SECS` per track.
//! `BIA_CALLREC=0` turns recording off.

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

pub const KEEP: usize = 3;
const MAX_SECS: u64 = 30 * 60;

struct Session {
    dir: PathBuf,
    started: Instant,
    open: usize,
    names: Vec<String>,
    meta: serde_json::Map<String, serde_json::Value>,
}

fn session() -> &'static Mutex<Option<Session>> {
    static S: OnceLock<Mutex<Option<Session>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(None))
}

pub fn dir() -> PathBuf {
    #[cfg(test)]
    if let Some(r) = TEST_ROOT.lock().unwrap().clone() {
        return r;
    }
    crate::paths::store().join("calls")
}

#[cfg(test)]
static TEST_ROOT: Mutex<Option<PathBuf>> = Mutex::new(None);

fn enabled() -> bool {
    std::env::var("BIA_CALLREC").map_or(true, |v| v != "0")
}

/// `2026-11-30T221428Z` for the epoch second `s`.
fn utc_name(s: u64) -> String {
    let days = (s / 86_400) as i64;
    let rem = s % 86_400;
    // civil from days (H. Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}{:02}{:02}Z",
        rem / 3600,
        rem / 60 % 60,
        rem % 60
    )
}

/// Keep the newest `keep - 1` call folders (a new one is about to be made).
fn prune(root: &std::path::Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    v.sort();
    let n = v.len().saturating_sub(keep.saturating_sub(1));
    for p in v.into_iter().take(n) {
        let _ = std::fs::remove_dir_all(p);
    }
}

fn write_meta(s: &Session) {
    if let Ok(t) = serde_json::to_string_pretty(&serde_json::Value::Object(s.meta.clone())) {
        let _ = std::fs::write(s.dir.join("meta.json"), t);
    }
}

/// One audio track of the current call (a new call starts if none is up).
pub struct Track {
    file: Option<File>,
    rate: u32,
    samples: u64,
    unsynced: u64,
    /// Seconds after the call started that this track's first sample was recorded.
    pub start: f32,
    pub name: String,
}

impl Track {
    /// `base`: "peer" or "bia"; a second track of the same kind is `peer-2`, …
    pub fn open(base: &str, rate: u32) -> Self {
        let mut t = Track {
            file: None,
            rate,
            samples: 0,
            unsynced: 0,
            start: 0.0,
            name: String::new(),
        };
        if !enabled() {
            return t;
        }
        let mut g = session().lock().unwrap_or_else(|e| e.into_inner());
        if g.is_none() {
            let root = dir();
            prune(&root, KEEP);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            let mut name = utc_name(now.as_secs());
            if root.join(&name).exists() {
                name = format!("{name}-{}", std::process::id());
            }
            let dir = root.join(name);
            if std::fs::create_dir_all(&dir).is_err() {
                return t;
            }
            // the MCPs run as root; bia reads, backs up and removes these too
            crate::store::own_like_parent(&root);
            let mut meta = serde_json::Map::new();
            meta.insert("started".into(), now.as_secs().into());
            meta.insert(
                "process".into(),
                std::env::args().next().unwrap_or_default().into(),
            );
            *g = Some(Session {
                dir,
                started: Instant::now(),
                open: 0,
                names: Vec::new(),
                meta,
            });
        }
        let s = g.as_mut().unwrap();
        let n = s
            .names
            .iter()
            .filter(|x| x.split('-').next() == Some(base))
            .count();
        t.name = if n == 0 {
            base.to_string()
        } else {
            format!("{base}-{}", n + 1)
        };
        t.start = (s.started.elapsed().as_secs_f32() * 1000.0).round() / 1000.0;
        if let Ok(mut f) = File::create(s.dir.join(format!("{}.wav", t.name))) {
            if f.write_all(&wav_header(rate, 0)).is_ok() {
                t.file = Some(f);
            }
        }
        s.names.push(t.name.clone());
        s.open += 1;
        let tracks = s
            .meta
            .entry("tracks")
            .or_insert_with(|| serde_json::json!({}));
        tracks[&t.name] = serde_json::json!({"start": t.start, "rate": rate});
        write_meta(s);
        t
    }

    pub fn write(&mut self, pcm: &[i16]) {
        let Some(f) = self.file.as_mut() else { return };
        if self.samples >= MAX_SECS * self.rate as u64 {
            return;
        }
        let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        if f.write_all(&bytes).is_err() {
            self.file = None;
            return;
        }
        self.samples += pcm.len() as u64;
        self.unsynced += pcm.len() as u64;
        // keep the header right about every 5 s, so a killed process leaves a playable file
        if self.unsynced >= 5 * self.rate as u64 {
            self.unsynced = 0;
            self.fix_header();
        }
    }

    fn fix_header(&mut self) {
        let Some(f) = self.file.as_mut() else { return };
        let data = (self.samples * 2).min(u32::MAX as u64 - 36) as u32;
        let _ = f
            .seek(SeekFrom::Start(4))
            .and_then(|_| f.write_all(&(36 + data).to_le_bytes()));
        let _ = f
            .seek(SeekFrom::Start(40))
            .and_then(|_| f.write_all(&data.to_le_bytes()));
        let _ = f.seek(SeekFrom::End(0));
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        if self.file.is_none() && self.name.is_empty() {
            return;
        }
        self.fix_header();
        self.file = None;
        let mut g = session().lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = g.as_mut() {
            if let Some(tr) = s.meta.get_mut("tracks").and_then(|t| t.get_mut(&self.name)) {
                tr["secs"] = serde_json::json!(
                    (self.samples as f64 / self.rate.max(1) as f64 * 100.0).round() / 100.0
                );
            }
            write_meta(s);
            s.open = s.open.saturating_sub(1);
            if s.open == 0 {
                crate::store::own_like_parent(&s.dir);
                *g = None;
            }
        }
    }
}

fn wav_header(rate: u32, data: u32) -> Vec<u8> {
    let mut h = Vec::with_capacity(44);
    h.extend_from_slice(b"RIFF");
    h.extend_from_slice(&(36 + data).to_le_bytes());
    h.extend_from_slice(b"WAVEfmt ");
    h.extend_from_slice(&16u32.to_le_bytes());
    h.extend_from_slice(&1u16.to_le_bytes()); // PCM
    h.extend_from_slice(&1u16.to_le_bytes()); // mono
    h.extend_from_slice(&rate.to_le_bytes());
    h.extend_from_slice(&(rate * 2).to_le_bytes());
    h.extend_from_slice(&2u16.to_le_bytes());
    h.extend_from_slice(&16u16.to_le_bytes());
    h.extend_from_slice(b"data");
    h.extend_from_slice(&data.to_le_bytes());
    h
}

/// The call's chat (`whatsapp:123`), written to meta.json. Ignored when no call is recorded.
pub fn name(key: &str) {
    let mut g = session().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = g.as_mut() {
        s.meta.insert("chat".into(), key.into());
        write_meta(s);
    }
}

/// Seconds since the current call started (None: no call is recorded).
pub fn now() -> Option<f32> {
    let g = session().lock().ok()?;
    g.as_ref().map(|s| s.started.elapsed().as_secs_f32())
}

/// Append one event to events.jsonl; `t` (seconds since the call started) is added when
/// the event has none.
pub fn event(mut ev: serde_json::Value) {
    let g = session().lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = g.as_ref() else { return };
    if ev.get("t").is_none() {
        ev["t"] = serde_json::json!((s.started.elapsed().as_secs_f32() * 100.0).round() / 100.0);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(s.dir.join("events.jsonl"))
    {
        let _ = writeln!(f, "{ev}");
    }
}

/// A short note on the call's timeline (`voice cancelled`).
pub fn note(what: &str) {
    event(serde_json::json!({"note": what}));
}

/// A diagnostics line (already stamped), copied into the call's speech.log.
pub(crate) fn diag(line: &str) {
    let Ok(g) = session().try_lock() else { return };
    let Some(s) = g.as_ref() else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(s.dir.join("speech.log"))
    {
        let _ = writeln!(f, "{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_names() {
        assert_eq!(utc_name(0), "1970-01-01T000000Z");
        assert_eq!(utc_name(1_796_076_868), "2026-11-30T221428Z");
        assert_eq!(utc_name(951_782_400), "2000-02-29T000000Z");
    }

    #[test]
    fn records_a_call_and_keeps_the_newest() {
        let root = std::env::temp_dir().join(format!("callrec-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        *TEST_ROOT.lock().unwrap() = Some(root.join("calls"));
        for old in [
            "2026-01-01T000000Z",
            "2026-01-02T000000Z",
            "2026-01-03T000000Z",
        ] {
            std::fs::create_dir_all(root.join("calls").join(old)).unwrap();
        }
        {
            let mut peer = Track::open("peer", 16_000);
            let mut bia = Track::open("bia", 16_000);
            let mut peer2 = Track::open("peer", 48_000);
            assert_eq!(
                (peer.name.as_str(), bia.name.as_str(), peer2.name.as_str()),
                ("peer", "bia", "peer-2")
            );
            name("whatsapp:1");
            peer.write(&[32767i16; 1600]);
            bia.write(&[0i16; 800]);
            peer2.write(&[1i16; 10]);
            event(serde_json::json!({"who": "peer", "text": "hello"}));
            diag("12:00:00.000Z test: a line");
        }
        assert!(now().is_none(), "the call ended with its last track");
        let mut dirs: Vec<_> = std::fs::read_dir(root.join("calls"))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .collect();
        dirs.sort();
        assert_eq!(dirs.len(), KEEP);
        assert!(dirs[0].ends_with("2026-01-02T000000Z"), "{dirs:?}");
        let call = dirs.last().unwrap();
        let wav = std::fs::read(call.join("peer.wav")).unwrap();
        assert_eq!(wav.len(), 44 + 3200);
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 3200);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 16_000);
        let meta: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(call.join("meta.json")).unwrap())
                .unwrap();
        // (the calllog tests may name the call too while this one is up)
        assert!(meta["chat"].is_string());
        assert_eq!(meta["tracks"]["peer"]["secs"], 0.1);
        assert_eq!(meta["tracks"]["peer-2"]["rate"], 48_000);
        let ev = std::fs::read_to_string(call.join("events.jsonl")).unwrap();
        assert!(ev.contains("\"text\":\"hello\"") && ev.contains("\"t\":"));
        assert!(std::fs::read_to_string(call.join("speech.log"))
            .unwrap()
            .contains("test: a line"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
