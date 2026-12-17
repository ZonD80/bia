//! Cloud speech through OpenRouter, for every bus: calls stream the caller's audio to a
//! realtime speech-to-text model (ElevenLabs Scribe) and bia's words to a streaming voice
//! (ElevenLabs); voice notes go to Scribe whole. Nothing is loaded on this machine, so a
//! slow computer answers at once. This machine's models stay the fallback when the cloud
//! fails.
//!
//! On by itself when models.json has an OpenRouter key; its `voice` section (bia_models::Voice,
//! set with system_model_use voice_*) picks the models or turns the cloud off.

use base64::Engine;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const HOST: &str = "openrouter.ai";
pub const TTS_RATE: u32 = 24_000;

#[derive(Clone, Debug)]
pub struct Cfg {
    pub key: String,
    /// Realtime speech-to-text for calls.
    pub stt: String,
    /// Speech-to-text for whole recordings (voice notes).
    pub stt_file: String,
    pub tts: String,
    pub voice: String,
    /// Quiet after speech that ends a phrase (Scribe's VAD commit).
    pub silence: f64,
}

/// The cloud speech settings: None when it is off or there is no OpenRouter key.
/// Read at most every 5 s (calls ask for every phrase).
pub fn config() -> Option<Cfg> {
    static C: Mutex<Option<(Instant, Option<Cfg>)>> = Mutex::new(None);
    let mut c = C.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, cfg)) = c.as_ref() {
        if at.elapsed() < Duration::from_secs(5) {
            return cfg.clone();
        }
    }
    let cfg = read_config();
    *c = Some((Instant::now(), cfg.clone()));
    cfg
}

/// Cloud speech is in use.
pub fn on() -> bool {
    config().is_some()
}

fn read_config() -> Option<Cfg> {
    let m = bia_models::Models::load(&crate::paths::files().join("state").join(bia_models::FILE))?;
    let v = &m.voice;
    if !v.cloud {
        return None;
    }
    let key = m.openrouter_key()?;
    let or = |x: &str, d: &str| if x.trim().is_empty() { d.to_string() } else { x.trim().to_string() };
    let gender_voice = match crate::registry::current().gender.as_str() {
        "male" => "george",
        "female" => "sarah",
        _ => "river",
    };
    Some(Cfg {
        key,
        stt: or(&v.stt, bia_models::Voice::STT),
        stt_file: or(&v.stt_file, bia_models::Voice::STT_FILE),
        tts: or(&v.tts, bia_models::Voice::TTS),
        voice: or(&v.voice, gender_voice),
        silence: if v.silence_secs > 0.0 {
            v.silence_secs.clamp(0.3, 3.0)
        } else {
            bia_models::Voice::SILENCE_SECS
        },
    })
}

/// One line for status tools.
pub fn status() -> String {
    match config() {
        Some(c) => format!(
            "cloud speech: on (OpenRouter: calls hear with {}, voice notes with {}, voice {} {}; this machine's models are the fallback)",
            c.stt, c.stt_file, c.tts, c.voice
        ),
        None => "cloud speech: off (no OpenRouter key in models.json, or its voice section says cloud: false); this machine's speech models hear and speak".into(),
    }
}

/// Languages ElevenLabs' Flash and Turbo v2.5 voices speak.
const V25_LANGS: &[&str] = &[
    "en", "ja", "zh", "de", "hi", "fr", "ko", "pt", "it", "es", "id", "nl", "tr", "tl", "pl", "sv",
    "bg", "ro", "ar", "cs", "el", "fi", "hr", "ms", "sk", "da", "ta", "uk", "ru", "hu", "no", "vi",
];

/// Whether the cloud voice speaks `code` (true when the model's languages are not known here).
pub fn speaks(cfg: &Cfg, code: &str) -> bool {
    if cfg.tts.contains("flash-v2.5") || cfg.tts.contains("turbo-v2.5") {
        return V25_LANGS.contains(&code);
    }
    true
}

/// A language code as bia writes it (es), from Scribe's (es, spa) or a name.
pub fn lang_code(l: &str) -> String {
    const ISO3: &[(&str, &str)] = &[
        ("eng", "en"), ("spa", "es"), ("cat", "ca"), ("fra", "fr"), ("deu", "de"), ("ita", "it"),
        ("por", "pt"), ("rus", "ru"), ("ukr", "uk"), ("bel", "be"), ("pol", "pl"), ("ces", "cs"),
        ("slk", "sk"), ("nld", "nl"), ("swe", "sv"), ("nor", "no"), ("nob", "no"), ("dan", "da"),
        ("fin", "fi"), ("est", "et"), ("lav", "lv"), ("lit", "lt"), ("hun", "hu"), ("ron", "ro"),
        ("bul", "bg"), ("srp", "sr"), ("hrv", "hr"), ("slv", "sl"), ("ell", "el"), ("tur", "tr"),
        ("ara", "ar"), ("heb", "he"), ("fas", "fa"), ("pes", "fa"), ("hin", "hi"), ("urd", "ur"),
        ("ben", "bn"), ("tam", "ta"), ("tel", "te"), ("zho", "zh"), ("cmn", "zh"), ("yue", "yue"),
        ("jpn", "ja"), ("kor", "ko"), ("vie", "vi"), ("tha", "th"), ("ind", "id"), ("msa", "ms"),
        ("zsm", "ms"), ("fil", "tl"), ("tgl", "tl"), ("swa", "sw"), ("kat", "ka"), ("hye", "hy"),
        ("aze", "az"), ("kaz", "kk"), ("uzb", "uz"), ("glg", "gl"), ("eus", "eu"), ("isl", "is"),
        ("gle", "ga"), ("cym", "cy"), ("afr", "af"), ("mlt", "mt"), ("mkd", "mk"), ("bos", "bs"),
        ("sqi", "sq"), ("mon", "mn"), ("nep", "ne"), ("mar", "mr"), ("guj", "gu"), ("pan", "pa"),
        ("kan", "kn"), ("mal", "ml"), ("sin", "si"), ("khm", "km"), ("lao", "lo"), ("mya", "my"),
        ("amh", "am"), ("hau", "ha"), ("yor", "yo"), ("ibo", "ig"), ("zul", "zu"), ("som", "so"),
    ];
    let low = l.trim().to_ascii_lowercase();
    if let Some((_, c)) = ISO3.iter().find(|(k, _)| *k == low) {
        return c.to_string();
    }
    crate::langs::parse(&low).map(|x| x.code).unwrap_or(low)
}

type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

fn tls_connect() -> Result<Tls, String> {
    let roots = rustls::RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|e| e.to_string())?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let addr = (HOST, 443)
        .to_socket_addrs()
        .map_err(|e| format!("resolve {HOST}: {e}"))?
        .next()
        .ok_or("no address for openrouter.ai")?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(10))
        .map_err(|e| format!("connect {HOST}: {e}"))?;
    tcp.set_nodelay(true).ok();
    tcp.set_read_timeout(Some(Duration::from_secs(15))).ok();
    let name = rustls::pki_types::ServerName::try_from(HOST).map_err(|e| e.to_string())?;
    let conn = rustls::ClientConnection::new(Arc::new(cfg), name).map_err(|e| e.to_string())?;
    Ok(rustls::StreamOwned::new(conn, tcp))
}

/// A client frame (masked, as RFC 6455 requires).
fn frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(payload.len() + 14);
    f.push(0x80 | opcode);
    let n = payload.len();
    if n < 126 {
        f.push(0x80 | n as u8);
    } else if n < 65536 {
        f.push(0x80 | 126);
        f.extend_from_slice(&(n as u16).to_be_bytes());
    } else {
        f.push(0x80 | 127);
        f.extend_from_slice(&(n as u64).to_be_bytes());
    }
    let mask: [u8; 4] = rand_bytes();
    f.extend_from_slice(&mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    f
}

fn rand_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut b);
    b
}

/// One whole server frame from the front of `buf` (unmasked): (opcode, payload, length used).
fn parse(buf: &[u8]) -> Option<(u8, Vec<u8>, usize)> {
    if buf.len() < 2 {
        return None;
    }
    let op = buf[0] & 0x0f;
    let mut len = (buf[1] & 0x7f) as usize;
    let mut i = 2;
    if len == 126 {
        if buf.len() < 4 {
            return None;
        }
        len = u16::from_be_bytes([buf[2], buf[3]]) as usize;
        i = 4;
    } else if len == 127 {
        if buf.len() < 10 {
            return None;
        }
        len = u64::from_be_bytes(buf[2..10].try_into().ok()?) as usize;
        i = 10;
    }
    if buf[1] & 0x80 != 0 {
        i += 4; // servers do not mask; skip a mask if one came
    }
    if buf.len() < i + len {
        return None;
    }
    Some((op, buf[i..i + len].to_vec(), i + len))
}

/// What the speech-to-text session reports.
pub enum Heard {
    /// Words so far of the phrase being spoken.
    Partial(String),
    /// A finished phrase and its language ("" unknown).
    Phrase(String, String),
    Error(String),
}

/// A live speech-to-text session: `push` the caller's 16 kHz s16le audio; `on` gets what
/// was heard. It ends when the returned sender is dropped.
pub fn listen(cfg: &Cfg, on: Box<dyn FnMut(Heard) + Send>) -> Sender<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let cfg = cfg.clone();
    std::thread::spawn(move || {
        let mut on = on;
        if let Err(e) = run_stt(&cfg, rx, &mut on) {
            crate::diag::log("cloud", format!("speech-to-text ended: {e}"));
            on(Heard::Error(e));
        }
    });
    tx
}

fn run_stt(
    cfg: &Cfg,
    rx: Receiver<Vec<u8>>,
    on: &mut Box<dyn FnMut(Heard) + Send>,
) -> Result<(), String> {
    let t0 = Instant::now();
    let mut s = tls_connect()?;
    let key = base64::engine::general_purpose::STANDARD.encode(rand_bytes::<16>());
    let path = format!(
        "/api/alpha/realtime?model={}&audio_format=pcm_16000&commit_strategy=vad&vad_silence_threshold_secs={}&include_language_detection=true",
        cfg.stt, cfg.silence
    );
    let req = format!(
        "GET {path} HTTP/1.1\r\nHost: {HOST}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nAuthorization: Bearer {}\r\nUser-Agent: bia\r\n\r\n",
        cfg.key
    );
    s.write_all(req.as_bytes())
        .map_err(|e| format!("send: {e}"))?;
    s.flush().ok();
    // the HTTP answer, then frames (some may already be in the buffer)
    let mut buf = Vec::new();
    let mut chunk = [0u8; 16384];
    let head_end = loop {
        let n = s.read(&mut chunk).map_err(|e| format!("upgrade: {e}"))?;
        if n == 0 {
            return Err("closed during upgrade".into());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p + 4;
        }
        if buf.len() > 65536 {
            return Err("no HTTP answer".into());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    if !head.starts_with("HTTP/1.1 101") {
        let body = String::from_utf8_lossy(&buf[head_end..]).to_string();
        return Err(format!(
            "{} {}",
            head.lines().next().unwrap_or(""),
            body.chars().take(200).collect::<String>()
        ));
    }
    buf.drain(..head_end);
    crate::diag::log(
        "cloud",
        format!(
            "speech-to-text {} up in {:.1} s",
            cfg.stt,
            t0.elapsed().as_secs_f64()
        ),
    );
    s.sock
        .set_read_timeout(Some(Duration::from_millis(20)))
        .ok();
    // audio goes out in 100 ms pieces
    let mut pending: Vec<u8> = Vec::new();
    let mut last_ts = String::new();
    loop {
        loop {
            match rx.try_recv() {
                Ok(a) => pending.extend_from_slice(&a),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _ = s.write_all(&frame(8, &[]));
                    return Ok(());
                }
            }
        }
        if pending.len() >= 3200 {
            let msg = json!({
                "message_type": "input_audio_chunk",
                "audio_base_64": base64::engine::general_purpose::STANDARD.encode(&pending),
                "commit": false,
                "sample_rate": 16000,
            });
            pending.clear();
            s.write_all(&frame(1, msg.to_string().as_bytes()))
                .map_err(|e| format!("send audio: {e}"))?;
            s.flush().ok();
        }
        match s.read(&mut chunk) {
            Ok(0) => return Err("the speech-to-text service closed the session".into()),
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(e) => return Err(format!("read: {e}")),
        }
        while let Some((op, payload, used)) = parse(&buf) {
            buf.drain(..used);
            match op {
                1 => {
                    let v: Value = serde_json::from_slice(&payload).unwrap_or_default();
                    let text = v["text"].as_str().unwrap_or("").trim().to_string();
                    match v["message_type"].as_str().unwrap_or("") {
                        "partial_transcript" if !text.is_empty() => on(Heard::Partial(text)),
                        "committed_transcript_with_timestamps" if !text.is_empty() => {
                            last_ts = text.clone();
                            let lang = v["language_code"].as_str().unwrap_or("").to_string();
                            on(Heard::Phrase(text, lang));
                        }
                        "committed_transcript" if !text.is_empty() && text != last_ts => {
                            on(Heard::Phrase(text, String::new()))
                        }
                        "session_started"
                        | "partial_transcript"
                        | "committed_transcript"
                        | "committed_transcript_with_timestamps" => {}
                        t if t.contains("error")
                            || t.contains("exceeded")
                            || v["error"].is_string() =>
                        {
                            let e = format!("{t}: {}", v["error"].as_str().unwrap_or(""));
                            crate::diag::log("cloud", format!("speech-to-text: {e}"));
                            on(Heard::Error(e));
                        }
                        _ => {}
                    }
                }
                8 => return Err("the speech-to-text service ended the session".into()),
                9 => {
                    let _ = s.write_all(&frame(10, &payload));
                }
                _ => {}
            }
        }
    }
}

/// Speak `text`: 24 kHz s16le pieces go to `out` as they arrive (it returns false to stop).
/// Returns the seconds until the first audio.
pub fn speak(cfg: &Cfg, text: &str, out: &mut dyn FnMut(&[i16]) -> bool) -> Result<f64, String> {
    let t0 = Instant::now();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_body(Some(Duration::from_secs(60)))
        .http_status_as_error(false)
        .build()
        .into();
    let resp = agent
        .post(&format!("https://{HOST}/api/v1/audio/speech"))
        .header("Authorization", &format!("Bearer {}", cfg.key))
        .header("Content-Type", "application/json")
        .send(
            json!({
                "model": cfg.tts,
                "input": text,
                "voice": cfg.voice,
                "response_format": "pcm",
            })
            .to_string(),
        )
        .map_err(|e| format!("text-to-speech: {e}"))?;
    let status = resp.status().as_u16();
    let mut body = resp.into_body();
    if status != 200 {
        let msg = body.read_to_string().unwrap_or_default();
        return Err(format!(
            "text-to-speech {status}: {}",
            msg.chars().take(200).collect::<String>()
        ));
    }
    let mut r = body.as_reader();
    let mut first = None;
    let mut buf = vec![0u8; 4800]; // 100 ms
    let mut carry: Option<u8> = None;
    loop {
        let n = r
            .read(&mut buf)
            .map_err(|e| format!("text-to-speech: {e}"))?;
        if n == 0 {
            break;
        }
        first.get_or_insert_with(|| t0.elapsed().as_secs_f64());
        let mut bytes = Vec::with_capacity(n + 1);
        if let Some(c) = carry.take() {
            bytes.push(c);
        }
        bytes.extend_from_slice(&buf[..n]);
        if bytes.len() % 2 == 1 {
            carry = bytes.pop();
        }
        let pcm: Vec<i16> = bytes
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        if !out(&pcm) {
            break;
        }
    }
    Ok(first.unwrap_or(0.0))
}

/// A call's cloud ear, for `Listener`: audio in, finished phrases out.
pub struct Ear {
    tx: Sender<Vec<u8>>,
    phrases: Receiver<(String, String)>,
    partial_at: Arc<Mutex<Option<(Instant, String)>>>,
    failed: Arc<Mutex<Option<String>>>,
    pub model: String,
}

impl Ear {
    pub fn open(cfg: &Cfg) -> Self {
        let (ptx, phrases) = std::sync::mpsc::channel();
        let partial_at = Arc::new(Mutex::new(None));
        let failed = Arc::new(Mutex::new(None));
        let (pa, fl) = (partial_at.clone(), failed.clone());
        let tx = listen(
            cfg,
            Box::new(move |h| match h {
                Heard::Partial(t) => *pa.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), t)),
                Heard::Phrase(t, l) => {
                    // the phrase is done: its partial no longer counts as talking now
                    *pa.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    let _ = ptx.send((t, l));
                }
                Heard::Error(e) => *fl.lock().unwrap_or_else(|e| e.into_inner()) = Some(e),
            }),
        );
        Self {
            tx,
            phrases,
            partial_at,
            failed,
            model: cfg.stt.clone(),
        }
    }

    /// 16 kHz mono audio.
    pub fn push(&self, x: &[f32]) {
        let b: Vec<u8> = x
            .iter()
            .flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
            .collect();
        let _ = self.tx.send(b);
    }

    /// A phrase that was finished: (text, language as Scribe gave it).
    pub fn phrase(&self) -> Option<(String, String)> {
        self.phrases.try_recv().ok()
    }

    /// Words are coming in right now (a partial transcript in the last 0.7 s).
    pub fn speaking(&self) -> bool {
        self.partial().is_some()
    }

    /// The words coming in right now (a partial transcript of the last 0.7 s).
    pub fn partial(&self) -> Option<String> {
        self.partial_at
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .filter(|(t, _)| t.elapsed() < Duration::from_millis(700))
            .map(|(_, s)| s)
    }

    /// Why the session ended, once it did.
    pub fn failed(&self) -> Option<String> {
        self.failed.lock().ok().and_then(|g| g.clone())
    }
}

/// A whole recording (16 kHz mono) to text: (text, language code as bia writes it).
/// `lang` tells the model the language instead of detecting it.
pub fn transcribe(cfg: &Cfg, samples: &[f32], lang: Option<&str>) -> Result<(String, String), String> {
    // Opus is small: a long note stays far under the upload limit
    let tmp = std::env::temp_dir().join(format!(
        "bia-cloud-{}-{}.ogg",
        std::process::id(),
        u64::from_le_bytes(rand_bytes())
    ));
    crate::audio::encode_voice_note(samples, 16_000, &tmp)?;
    let bytes = std::fs::read(&tmp).map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&tmp);
    let bytes = bytes?;
    let mut body = json!({
        "model": cfg.stt_file,
        "input_audio": {
            "data": base64::engine::general_purpose::STANDARD.encode(&bytes),
            "format": "ogg",
        },
        "response_format": "verbose_json",
    });
    if let Some(l) = lang.filter(|l| !l.is_empty()) {
        body["language"] = json!(l);
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(Duration::from_secs(180)))
        .http_status_as_error(false)
        .build()
        .into();
    let resp = agent
        .post(&format!("https://{HOST}/api/v1/audio/transcriptions"))
        .header("Authorization", &format!("Bearer {}", cfg.key))
        .header("Content-Type", "application/json")
        .send(body.to_string())
        .map_err(|e| format!("speech-to-text: {e}"))?;
    let status = resp.status().as_u16();
    let text = resp
        .into_body()
        .read_to_string()
        .map_err(|e| format!("speech-to-text: {e}"))?;
    if status != 200 {
        return Err(format!(
            "speech-to-text {status}: {}",
            text.chars().take(200).collect::<String>()
        ));
    }
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("speech-to-text: {e}"))?;
    let words = v["text"].as_str().unwrap_or("").trim().to_string();
    let lang = lang_code(v["language"].as_str().unwrap_or(lang.unwrap_or("")));
    Ok((words, lang))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        // a server frame of each length class parses back
        for n in [5usize, 300, 70_000] {
            let p = vec![7u8; n];
            let mut f = vec![0x81];
            if n < 126 {
                f.push(n as u8);
            } else if n < 65536 {
                f.push(126);
                f.extend_from_slice(&(n as u16).to_be_bytes());
            } else {
                f.push(127);
                f.extend_from_slice(&(n as u64).to_be_bytes());
            }
            f.extend_from_slice(&p);
            let (op, got, used) = parse(&f).unwrap();
            assert_eq!((op, got.len(), used), (1, n, f.len()));
            assert!(parse(&f[..f.len() - 1]).is_none(), "incomplete frame waits");
        }
        // our client frames are masked and unmask to the payload
        let f = frame(1, b"hello");
        assert_eq!(f[1] & 0x80, 0x80);
        let mask = &f[2..6];
        let un: Vec<u8> = f[6..]
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ mask[i % 4])
            .collect();
        assert_eq!(un, b"hello");
    }

    /// Live: BIA_CLOUD_KEY=<openrouter key> cargo test -p bia-speech -- --ignored cloud_live
    #[test]
    #[ignore = "needs an OpenRouter key (BIA_CLOUD_KEY) and the network"]
    fn cloud_live() {
        let cfg = Cfg {
            key: std::env::var("BIA_CLOUD_KEY").unwrap(),
            stt: "elevenlabs/scribe-v2-realtime".into(),
            stt_file: "elevenlabs/scribe-v2".into(),
            tts: "elevenlabs/eleven-flash-v2.5".into(),
            voice: "sarah".into(),
            silence: 0.8,
        };
        let mut pcm = Vec::new();
        let first = speak(
            &cfg,
            "Hola, ¿qué tal? Mañana vamos a Valencia.",
            &mut |p| {
                pcm.extend_from_slice(p);
                true
            },
        )
        .unwrap();
        eprintln!("tts: {} samples, first audio after {first:.2} s", pcm.len());
        assert!(pcm.len() > TTS_RATE as usize);
        // back through speech-to-text, at 16 kHz
        let f: Vec<f32> = pcm.iter().map(|s| *s as f32 / 32768.0).collect();
        let x = crate::audio::resample(&f, TTS_RATE, 16_000);
        let (htx, hrx) = std::sync::mpsc::channel();
        let tx = listen(
            &cfg,
            Box::new(move |h| {
                if let Heard::Phrase(t, l) = h {
                    let _ = htx.send((t, l));
                }
            }),
        );
        for c in x
            .chunks(320)
            .chain(std::iter::repeat_n(&[0f32; 320][..], 150))
        {
            let b: Vec<u8> = c
                .iter()
                .flat_map(|s| ((s * 32767.0) as i16).to_le_bytes())
                .collect();
            tx.send(b).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        }
        let (text, lang) = hrx.recv_timeout(Duration::from_secs(20)).unwrap();
        eprintln!("stt: [{lang}] {text}");
        assert_eq!(lang, "es");
        assert!(text.to_lowercase().contains("valencia"));
        let (text, lang) = transcribe(&cfg, &x, None).unwrap();
        eprintln!("file: [{lang}] {text}");
        assert_eq!(lang, "es");
        assert!(text.to_lowercase().contains("valencia"));
    }

    #[test]
    fn lang_codes() {
        assert_eq!(lang_code("spa"), "es");
        assert_eq!(lang_code("es"), "es");
        assert_eq!(lang_code("ENG"), "en");
        assert_eq!(lang_code("Spanish"), "es");
    }
}
