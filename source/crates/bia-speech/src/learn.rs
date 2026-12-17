//! Installing languages, voices and models from the catalog (sha256-verified), shared
//! by the lang MCP (tools) and the speech users (auto-learn when a voice note or call
//! is in a language that is not learned yet).

use crate::catalog::{self, Catalog};
use crate::langs;
use crate::registry::{self, update};
use crate::store::{self, Want};

/// Voice-note model installed with the first non-English language (and the Whisper
/// for languages the transducer below does not know).
pub const UPGRADE_ASR: &str = "whisper-base";
/// Voice-note model installed with the first language it knows: faster and more
/// accurate than Whisper there. Needs about 1 GB of RAM while transcribing.
pub const UPGRADE_TRANSDUCER: &str = "parakeet-v3";
const TRANSDUCER_MIN_RAM: u64 = 3 << 30;

fn ram_bytes() -> u64 {
    std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("MemTotal:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
        })
        .map(|kb| kb * 1024)
        .unwrap_or(0)
}

/// Progress and cancellation for long installs.
pub trait Report: Sync {
    fn progress(&self, _pct: u32, _msg: &str) {}
    fn log(&self, _msg: &str) {}
    fn cancelled(&self) -> bool {
        false
    }
}

/// Background installs: progress goes to the speech log only.
pub struct Quiet;

impl Report for Quiet {
    fn log(&self, msg: &str) {
        crate::diag::log("learn", msg);
    }
}

pub fn parse_lang(input: &str) -> Result<langs::Lang, String> {
    langs::parse(input).ok_or_else(|| {
        format!("unknown language {input:?}; use a code such as en, ru, es, or an English name")
    })
}

pub fn label(code: &str) -> String {
    format!("{code} ({})", langs::name(code))
}

/// Download and register a catalog voice (no-op when installed).
pub fn ensure_voice(
    ctx: &dyn Report,
    cat: &Catalog,
    id: &str,
    pct: (u32, u32),
) -> Result<bool, String> {
    // installed, or in the image (an older image has the entry but not the files: download)
    if registry::current()
        .voices
        .get(id)
        .is_some_and(|v| std::path::Path::new(&v.dir).exists())
    {
        return Ok(false);
    }
    let cv = cat
        .voices
        .get(id)
        .ok_or_else(|| format!("unknown voice {id}; see lang_catalog"))?;
    let models = crate::paths::models();
    let dir = models.join(id);
    if cv.files.is_empty() {
        let archive = models.join(format!(".{id}-{}.tar.bz2", crate::paths::stamp()));
        store::download(
            ctx,
            &Want {
                url: &cv.url,
                size: cv.size,
                sha256: &cv.sha256,
                label: id,
            },
            &archive,
            pct.0,
            pct.1,
        )?;
        let res = store::unpack(&archive, &dir);
        let _ = std::fs::remove_file(&archive);
        res?;
    } else {
        // separate files: all into a temporary folder, which then becomes the voice's
        let tmp = models.join(format!(".{id}-{}", crate::paths::stamp()));
        let total = cv.total_size().max(1);
        let span = pct.1.saturating_sub(pct.0) as u64;
        let mut done = 0u64;
        let res = cv.files.iter().try_for_each(|f| {
            let file = f.url.rsplit('/').next().unwrap_or(id);
            let from = pct.0 + (done * span / total) as u32;
            let to = pct.0 + ((done + f.size) * span / total) as u32;
            done += f.size;
            store::download(
                ctx,
                &Want {
                    url: &f.url,
                    size: f.size,
                    sha256: &f.sha256,
                    label: id,
                },
                &tmp.join(file),
                from,
                to,
            )
        });
        let res = res.and_then(|_| {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::rename(&tmp, &dir).map_err(|e| format!("{}: {e}", dir.display()))
        });
        if res.is_err() {
            let _ = std::fs::remove_dir_all(&tmp);
        }
        res?;
    }
    store::own_like_parent(&dir);
    let mut v = store::resolve_voice(&dir, &cv.kind, &cv.langs, &cv.locale)?;
    v.gender = cv.gender.clone();
    // Load it and let it read a sentence now: a broken voice fails here, not in a call.
    let lang = cv.langs.first().cloned().unwrap_or_default();
    if let Err(e) = self_test(&v, &lang) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("voice {id} is broken: {e}"));
    }
    update(|r| {
        r.voices.insert(id.to_string(), v);
        Ok(())
    })?;
    Ok(true)
}

/// A short sentence in `code` (previews, the voice self-test).
pub fn sample_text(code: &str) -> String {
    match code {
        "ru" => "Привет! Я учусь говорить по-русски, и мне это очень нравится.",
        "uk" => "Привіт! Я вчуся говорити українською, і мені це дуже подобається.",
        "de" => "Hallo! Ich lerne gerade Deutsch, und es macht mir viel Spaß.",
        "es" => "¡Hola! Estoy aprendiendo español y me gusta mucho.",
        "fr" => "Bonjour ! J'apprends le français et j'aime beaucoup ça.",
        "it" => "Ciao! Sto imparando l'italiano e mi piace molto.",
        "pt" => "Olá! Estou aprendendo português e gosto muito.",
        "cs" => "Ahoj! Učím se česky a moc mě to baví.",
        "pl" => "Cześć! Uczę się polskiego i bardzo mi się to podoba.",
        "nl" => "Hallo! Ik leer Nederlands en ik vind het erg leuk.",
        "tr" => "Merhaba! Türkçe öğreniyorum ve bunu çok seviyorum.",
        "zh" => "你好！我正在学习中文，我很喜欢。",
        _ => "Hello! I am learning to speak, and I like it very much.",
    }
    .to_string()
}

/// Load a voice and let it read the sample sentence. Some converted models load but
/// drop most of every sentence (e.g. a text-trained Piper voice exported as espeak);
/// that shows up as far too little audio for the text.
pub fn self_test(v: &crate::registry::Voice, lang: &str) -> Result<f32, String> {
    let eng = crate::tts::Engine::load(v).map_err(|e| format!("does not load: {e}"))?;
    let text = sample_text(lang);
    let (mut n, rate) = (0usize, eng.sample_rate.max(1));
    eng.generate(&text, &mut |c, _| {
        n += c.len();
        true
    })?;
    let secs = n as f32 / rate as f32;
    let chars = text.chars().filter(|c| c.is_alphanumeric()).count() as f32;
    let per_char = if matches!(lang, "zh" | "ja" | "ko" | "yue") {
        0.12
    } else {
        0.035
    };
    if secs < chars * per_char {
        return Err(format!(
            "it read {chars} letters in {secs:.1}s (it cuts speech short)"
        ));
    }
    Ok(secs)
}

pub fn ensure_asr(ctx: &dyn Report, cat: &Catalog, id: &str) -> Result<bool, String> {
    if registry::current().asr.contains_key(id) {
        return Ok(false);
    }
    let ca = cat.asr.get(id).ok_or_else(|| {
        format!(
            "unknown speech model {id}; known: {}",
            cat.asr.keys().cloned().collect::<Vec<_>>().join(", ")
        )
    })?;
    let models = crate::paths::models();
    let dir = models.join(id);
    if ca.files.is_empty() {
        let archive = models.join(format!(".{id}-{}.tar.bz2", crate::paths::stamp()));
        store::download(
            ctx,
            &Want {
                url: &ca.url,
                size: ca.size,
                sha256: &ca.sha256,
                label: id,
            },
            &archive,
            0,
            90,
        )?;
        let res = store::unpack(&archive, &dir);
        let _ = std::fs::remove_file(&archive);
        res?;
    } else {
        // separate files: all into a temporary folder, which then becomes the model's
        let tmp = models.join(format!(".{id}-{}", crate::paths::stamp()));
        let total = ca.total_size().max(1);
        let mut done = 0u64;
        let res = ca.files.iter().try_for_each(|f| {
            let file = f.url.rsplit('/').next().unwrap_or(id);
            let (from, to) = (
                (done * 90 / total) as u32,
                ((done + f.size) * 90 / total) as u32,
            );
            done += f.size;
            store::download(
                ctx,
                &Want {
                    url: &f.url,
                    size: f.size,
                    sha256: &f.sha256,
                    label: id,
                },
                &tmp.join(file),
                from,
                to,
            )
        });
        let res = res.and_then(|_| {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::rename(&tmp, &dir).map_err(|e| format!("{}: {e}", dir.display()))
        });
        if res.is_err() {
            let _ = std::fs::remove_dir_all(&tmp);
        }
        res?;
    }
    store::own_like_parent(&dir);
    let a = match ca.kind.as_str() {
        "nemo_transducer" => store::resolve_transducer(&dir, &ca.langs)?,
        "moonshine" => store::resolve_moonshine(&dir, &ca.langs)?,
        crate::models::ONLINE => store::resolve_online(&dir, &ca.langs)?,
        "nemo_ctc" => store::resolve_ctc(&dir, &ca.langs)?,
        _ => store::resolve_whisper(&dir)?,
    };
    update(|r| {
        r.asr.insert(id.to_string(), a);
        Ok(())
    })?;
    Ok(true)
}

pub fn ensure_extra(ctx: &dyn Report, cat: &Catalog, id: &str) -> Result<(), String> {
    if registry::current().extra(id).is_some() {
        return Ok(());
    }
    let f = cat
        .extras
        .get(id)
        .ok_or_else(|| format!("unknown model {id}"))?;
    let file = f.url.rsplit('/').next().unwrap_or(id).replace("%2B", "+");
    let dest = crate::paths::models().join(id).join(file);
    store::download(
        ctx,
        &Want {
            url: &f.url,
            size: f.size,
            sha256: &f.sha256,
            label: id,
        },
        &dest,
        0,
        100,
    )?;
    if let Some(d) = dest.parent() {
        store::own_like_parent(d);
    }
    update(|r| {
        r.extras
            .insert(id.to_string(), dest.to_string_lossy().into_owned());
        Ok(())
    })
}

/// A language learned earlier keeps its voice when lang_install names none, even after a
/// release changed the default: say which voice is the default now and how to switch.
fn default_hint(kept: Option<&str>, used: Option<&str>, default: &str) -> Option<String> {
    let k = kept?;
    (used == Some(k) && !default.is_empty() && default != k)
        .then(|| format!("It kept its voice {k}; the default voice is now {default}: lang_install(lang=…, voice=\"{default}\") switches to it."))
}

/// Learn a language: enable it for hearing and install its voice. With cloud speech it is
/// learned at once (the cloud hears and speaks it); this machine's models for it, the
/// fallback, download in the background.
pub fn install(ctx: &dyn Report, lang: &str, voice: Option<&str>) -> Result<String, String> {
    let Some(cfg) = crate::cloud::config() else {
        return install_local(ctx, lang, voice);
    };
    let l = parse_lang(lang)?;
    let code = l.code.clone();
    update(|r| {
        r.ignored.retain(|x| *x != code);
        if !r.enabled.iter().any(|x| *x == code) {
            r.enabled.push(code.clone());
        }
        Ok(())
    })?;
    let (c, v) = (code.clone(), voice.map(str::to_string));
    std::thread::spawn(move || {
        crate::diag::log("learn", format!("{c}: learned (cloud); this machine's fallback models download now"));
        match install_local(&Quiet, &c, v.as_deref()) {
            Ok(s) => crate::diag::log("learn", s),
            Err(e) => crate::diag::log("learn", format!("{c}: fallback models: {e}")),
        }
    });
    let speaks = crate::cloud::speaks(&cfg, &code);
    Ok(format!(
        "{} learned at once: the cloud hears {}{}. This machine's own models for it (used only when the cloud fails) download in the background.",
        label(&code),
        if speaks { "and speaks it" } else { "it" },
        if speaks {
            String::new()
        } else {
            format!("; the cloud voice {} is not made for {}, so it may sound off — system_model_use(voice_tts=…) picks another voice model", cfg.tts, label(&code))
        }
    ))
}

fn install_local(ctx: &dyn Report, lang: &str, voice: Option<&str>) -> Result<String, String> {
    let l = parse_lang(lang)?;
    let cat = catalog::load()?;
    let info = cat.languages.get(&l.code).cloned().unwrap_or_default();
    let reg = registry::current();
    // the voice the language already had, when bia named none (it is kept)
    let mut kept: Option<String> = None;
    let voice_id = match voice.filter(|v| !v.is_empty()) {
        Some(v) => {
            let cv = cat.voices.get(v).ok_or_else(|| {
                format!(
                    "unknown voice {v}; lang_catalog(query=\"{}\") lists them",
                    l.code
                )
            })?;
            if !cv.langs.contains(&l.code) {
                return Err(format!("voice {v} does not speak {}", label(&l.code)));
            }
            Some(v.to_string())
        }
        None => {
            let (picked, k) = pick_voice(&cat, &info, &l, &reg);
            kept = k;
            picked
        }
    };
    let can_hear = langs::can_hear(&l.code);
    if !can_hear && voice_id.is_none() {
        return Err(format!(
            "{} is not in the catalog: it can be neither heard nor spoken",
            label(&l.code)
        ));
    }
    let mut downloaded = None;
    let mut skipped: Vec<String> = Vec::new();
    let mut voice_id = voice_id;
    if let Some(first) = voice_id.clone() {
        // bia chose the voice: if it turns out broken, try the language's other voices
        let mut candidates = vec![first.clone()];
        if voice.filter(|v| !v.is_empty()).is_none() {
            candidates.extend(info.voices.iter().filter(|v| **v != first).cloned());
        }
        voice_id = None;
        for v in candidates {
            ctx.progress(0, &format!("learning {}: voice {v}", label(&l.code)));
            match ensure_voice(ctx, &cat, &v, (0, 95)) {
                Ok(fresh) => {
                    if fresh {
                        downloaded = cat.voices.get(&v).map(|cv| catalog::mb(cv.total_size()));
                    }
                    voice_id = Some(v);
                    break;
                }
                Err(e) if e.contains("is broken") => {
                    ctx.log(&e);
                    skipped.push(e);
                }
                Err(e) => return Err(e),
            }
        }
        if voice_id.is_none() && !skipped.is_empty() && !can_hear {
            return Err(skipped.join("; "));
        }
    }
    let code = l.code.clone();
    let vid = voice_id.clone();
    update(move |r| {
        if !r.enabled.contains(&code) && can_hear {
            r.enabled.push(code.clone());
        }
        r.ignored.retain(|x| *x != code);
        if let Some(v) = vid {
            r.voice.insert(code.clone(), v);
        }
        Ok(())
    })?;
    // a Phonon voice speaks in a speaker of bia's gender: fetch it (small) with the voice
    if voice_id.as_ref().and_then(|v| cat.voices.get(v)).is_some_and(|v| v.kind == "phonon") {
        let loc = l.locale().or_else(|| {
            let r = registry::current();
            (l.code == r.default_lang).then(|| r.home().locale()).flatten()
        });
        if let Err(e) = ensure_speakers(ctx, &cat, &l.code, loc.as_deref()) {
            ctx.log(&format!("speaker of bia's gender for {}: {e}", l.code));
        }
    }
    ctx.progress(100, &format!("{} ready", label(&l.code)));
    let hear = if can_hear {
        "hear: yes (Whisper)"
    } else {
        "hear: no (Whisper does not know it)"
    };
    let speak = match (&voice_id, downloaded) {
        (Some(v), Some(size)) => format!("speak: yes, voice {v} (downloaded {size})"),
        (Some(v), None) => format!("speak: yes, voice {v}"),
        (None, _) => "speak: no voice exists for this language; you can understand it but must answer in another language".into(),
    };
    let mut out = format!("learned {}: {hear}; {speak}.", label(&l.code));
    if voice_id.is_some() {
        if let Some(h) = crate::acks::missing_hint(&l.code) {
            out.push(' ');
            out.push_str(&h);
        }
    }
    if let Some(h) = default_hint(kept.as_deref(), voice_id.as_deref(), &info.default_voice) {
        out.push(' ');
        out.push_str(&h);
    }
    if !skipped.is_empty() {
        out.push_str(&format!(" Skipped: {}.", skipped.join("; ")));
    }
    // a model made for this one language (Persian: shenava-fa) takes its voice-note parts
    let own = cat.asr.iter().find(|(id, a)| {
        a.kind == "nemo_ctc"
            && a.langs.contains(&l.code)
            && !registry::current().asr.contains_key(*id)
    });
    if let (true, Some((id, _))) = (can_hear, own) {
        ctx.progress(0, &format!("voice notes in {}: {id}", label(&l.code)));
        match ensure_asr(ctx, &cat, id) {
            Ok(_) => out.push_str(&format!(" Voice notes in {} now use {id}, made for it (far more accurate and faster than Whisper).", label(&l.code))),
            Err(e) => out.push_str(&format!(" (Could not install {id} for voice notes in {}: {e}; Whisper transcribes them.)", label(&l.code))),
        }
    }
    // More than one language: voice notes get Parakeet for the languages it knows (the
    // first time; a model chosen later is kept), whisper-base for the others (tiny
    // misses words outside English); calls stay on the fast bundled tiny.
    if can_hear && l.code != "en" {
        let reg = registry::current();
        let transducer = cat.asr.get(UPGRADE_TRANSDUCER).filter(|a| {
            a.langs.contains(&l.code)
                && !reg.asr.contains_key(UPGRADE_TRANSDUCER)
                && ram_bytes() >= TRANSDUCER_MIN_RAM
        });
        let (model, why) = if transducer.is_some() {
            (
                UPGRADE_TRANSDUCER,
                format!(
                    "faster and more accurate for {}; other languages use Whisper",
                    label(&l.code)
                ),
            )
        } else if crate::models::best_whisper(&reg) == registry::BUNDLED_ASR {
            (UPGRADE_ASR, "more accurate outside English".to_string())
        } else {
            return Ok(out);
        };
        // a transducer becomes the voice-note model; a Whisper only replaces tiny
        let switch = model == UPGRADE_TRANSDUCER || reg.asr_file == registry::BUNDLED_ASR;
        ctx.progress(
            0,
            &format!("voice notes: {model} for better multilingual transcripts"),
        );
        match ensure_asr(ctx, &cat, model).and_then(|_| {
            update(|r| {
                if switch {
                    r.asr_file = model.to_string();
                }
                Ok(())
            })
        }) {
            Ok(()) if switch => out.push_str(&format!(
                " Voice notes now use {model} ({why}; calls keep whisper-tiny)."
            )),
            Ok(()) => out.push_str(&format!(
                " Installed {model} for voice notes in languages {} does not know.",
                reg.asr_file
            )),
            Err(e) => out.push_str(&format!(
                " (Could not install {model} for voice notes: {e}; voice notes keep {}.)",
                reg.asr_file
            )),
        }
    }
    Ok(out)
}

/// The voice to learn `l` with when none is named: bia's own gender first (a female bia never
/// answers in a man's voice), then the wanted country, then quality. A Phonon voice speaks in
/// a speaker of bia's gender (its catalog speakers), so it wins where it has the country.
/// Also returns the voice the language had, when that is the one kept.
fn pick_voice(
    cat: &Catalog,
    info: &catalog::LangInfo,
    l: &langs::Lang,
    reg: &registry::Registry,
) -> (Option<String>, Option<String>) {
    let g = reg.gender.as_str();
    let want_g = g == "male" || g == "female";
    let loc = l.locale().or_else(|| {
        (l.code == reg.default_lang).then(|| reg.home().locale()).flatten()
    });
    let phonon = cat
        .voices
        .get(&info.default_voice)
        .filter(|v| v.kind == "phonon")
        .map(|_| info.default_voice.clone());
    let speaker_for = |loc: &str| {
        cat.extras
            .keys()
            .any(|k| k.starts_with(&format!("phonon-speaker-{loc}-")))
    };
    if let Some(p) = &phonon {
        if loc.as_deref().is_none_or(speaker_for) {
            return (Some(p.clone()), None);
        }
    }
    // how well a voice fits: (wrong gender, wrong country, quality), lower is better
    let fit = |id: &str| -> Option<(u8, u8, u8)> {
        let v = cat.voices.get(id)?;
        if v.kind != "vits" || v.speaker.contains("glados") {
            return None;
        }
        let gender = match (want_g, v.gender.as_str()) {
            (false, _) => 0,
            (true, x) if x == g => 0,
            (true, "") => 1,
            _ => 2,
        };
        let country = match &loc {
            Some(want) if v.locale != *want => 1,
            _ => 0,
        };
        Some((gender, country, quality_rank(&v.quality)))
    };
    let had = reg.voice.get(&l.code).cloned();
    let best = info
        .voices
        .iter()
        .filter_map(|id| fit(id).map(|f| (f, id.clone())))
        .min();
    // the voice it had stays when nothing fits better (no download for nothing)
    if let Some(h) = &had {
        let h_fit = fit(h).or_else(|| {
            cat.voices
                .get(h)
                .filter(|v| v.kind == "phonon")
                .map(|_| (0, 0, 0))
        });
        if h_fit.is_some_and(|hf| best.as_ref().is_none_or(|(bf, _)| hf.0 <= bf.0 && hf.1 <= bf.1)) {
            return (Some(h.clone()), had.clone());
        }
    }
    match best {
        Some((_, id)) => (Some(id), None),
        None => (
            had.clone()
                .or(phonon)
                .or_else(|| Some(info.default_voice.clone()).filter(|v| !v.is_empty())),
            had,
        ),
    }
}

/// Download the Phonon speakers of bia's gender for `code` (its country `loc` first): a
/// Phonon voice then speaks in them. No gender, or nothing in the catalog: nothing to do.
pub fn ensure_speakers(ctx: &dyn Report, cat: &Catalog, code: &str, loc: Option<&str>) -> Result<(), String> {
    let g = registry::current().gender.clone();
    if g != "male" && g != "female" {
        return Ok(());
    }
    let mut ids: Vec<&String> = cat
        .extras
        .keys()
        .filter(|k| k.starts_with(&format!("phonon-speaker-{code}_")) && k.ends_with(&format!("-{g}")))
        .collect();
    // the wanted country, else the language's first: one is enough to speak right
    ids.sort_by_key(|k| loc.is_none_or(|l| !k.contains(&format!("-{l}-"))));
    match ids.first() {
        Some(id) => ensure_extra(ctx, cat, id),
        None => Ok(()),
    }
}

/// bia's gender changed (or bia started): its voices follow it in every language it speaks.
/// Records the gender, then in the background downloads the Phonon speakers of that gender
/// and, for a language whose voice is of the other gender, learns a voice of bia's own.
pub fn set_gender(gender: &str) -> Result<String, String> {
    let g = gender.trim().to_lowercase();
    let changed = update(|r| {
        let c = r.gender != g;
        r.gender = g.clone();
        Ok(c)
    })?;
    refresh_voices_in_background();
    Ok(if changed {
        format!("voices: speaking as {g} from now on; voices of that gender download in the background")
    } else {
        format!("voices: {g}")
    })
}

/// In the background (retried while offline): give each learned language a voice that fits
/// bia's gender and the owner's country.
pub fn refresh_voices_in_background() {
    std::thread::spawn(|| {
        for _ in 0..24 * 60 {
            match refresh_voices(&Quiet) {
                Ok(()) => return,
                Err(e) => crate::diag::log("learn", format!("voices for gender: {e}; retrying in 1 min")),
            }
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    });
}

fn refresh_voices(ctx: &dyn Report) -> Result<(), String> {
    let cat = catalog::load()?;
    // voices installed before genders were in the catalog learn theirs
    let known: Vec<(String, String)> = registry::current()
        .voices
        .iter()
        .filter(|(_, v)| v.gender.is_empty())
        .filter_map(|(id, _)| {
            cat.voices
                .get(id)
                .filter(|cv| !cv.gender.is_empty())
                .map(|cv| (id.clone(), cv.gender.clone()))
        })
        .collect();
    if !known.is_empty() {
        update(|r| {
            for (id, g) in &known {
                if let Some(v) = r.voices.get_mut(id) {
                    v.gender = g.clone();
                }
            }
            Ok(())
        })?;
    }
    let reg = registry::current();
    let langs: Vec<String> = reg.voice.keys().cloned().collect();
    let mut errors = vec![];
    for code in langs {
        let reg = registry::current();
        let l = if code == reg.default_lang {
            reg.home()
        } else {
            langs::Lang { code: code.clone(), region: None }
        };
        let info = cat.languages.get(&code).cloned().unwrap_or_default();
        let (want, _) = pick_voice(&cat, &info, &l, &reg);
        let have = reg.voice.get(&code).cloned();
        let r = if want.is_some() && want != have {
            install(ctx, &l.tag(), want.as_deref()).map(|_| ())
        } else {
            Ok(())
        };
        let phonon = registry::current()
            .voice
            .get(&code)
            .and_then(|id| cat.voices.get(id))
            .is_some_and(|v| v.kind == "phonon");
        let r = r.and_then(|_| {
            if phonon {
                ensure_speakers(ctx, &cat, &code, l.locale().as_deref())
            } else {
                Ok(())
            }
        });
        if let Err(e) = r {
            errors.push(format!("{code}: {e}"));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}

pub fn quality_rank(q: &str) -> u8 {
    match q {
        "medium" => 0,
        "low" => 1,
        "high" => 2,
        _ => 3,
    }
}

/// Enable a language for hearing right away (no download: Whisper knows it).
/// Returns true when it was not enabled before.
pub fn enable_hearing(code: &str) -> Result<bool, String> {
    if !langs::can_hear(code) {
        return Ok(false);
    }
    update(|r| {
        r.ignored.retain(|x| x != code);
        if r.enabled.iter().any(|x| x == code) {
            return Ok(false);
        }
        r.enabled.push(code.to_string());
        Ok(true)
    })
}

/// A new language was heard (voice note or call): enable hearing now and install its
/// voice (and the better voice-note model) in the background. The returned notice
/// tells the model what happened.
pub fn auto_learn(code: &str) -> Option<String> {
    let reg = registry::current();
    if reg.ignored.iter().any(|x| x == code) || !reg.settings.discovery {
        return None;
    }
    let newly = enable_hearing(code).ok()?;
    let name = langs::name(code);
    let has_voice = reg.voice.contains_key(code);
    if !has_voice {
        let c = code.to_string();
        std::thread::spawn(move || {
            crate::diag::log("learn", format!("installing {c} in the background"));
            match install(&Quiet, &c, None) {
                Ok(s) => crate::diag::log("learn", s),
                Err(e) => crate::diag::log("learn", format!("{c}: {e}")),
            }
        });
    }
    if !newly && has_voice {
        return None;
    }
    Some(format!(
        "[new language: {code} ({name}) — learned it automatically: speech in {name} is now transcribed{}. Tell the user (in their language) that you have learned {name}. If they do not want it, lang_disable(lang=\"{code}\").{}]",
        if has_voice || crate::cloud::on() { "" } else { "; its voice (to speak it) is downloading now, a few seconds to a minute" },
        crate::acks::missing_hint(code).map(|h| format!(" {h}")).unwrap_or_default()
    ))
}

/// A language bia has not learned was heard on a call: the model asks the caller whether to
/// switch, and learns it only when they say yes (a wrong guess costs one question, not a
/// download and a call in the wrong language). None when the language is ignored or
/// discovery is off. Asked at most once per call (the call's language state).
pub fn ask_notice(code: &str) -> Option<String> {
    let reg = registry::current();
    if reg.ignored.iter().any(|x| x == code) || !reg.settings.discovery {
        return None;
    }
    let name = langs::name(code);
    Some(format!(
        "[language heard: {code} ({name}) — the caller seems to be speaking {name}, which you have not learned yet. Ask them, in the language you are speaking with them now, e.g. \"I think you're speaking {name}, should I switch?\" If yes: lang_install(lang=\"{code}\") (lang MCP), then answer in {name} (call_say with lang=\"{code}\"); what they say is transcribed in {name} from then on. If no: carry on as you were; this is not asked again in this call.]"
    ))
}

/// The owner's language (chosen when the stick was flashed): the default for speech,
/// learned for hearing at once, and its voice installed in the background, retried
/// every minute for a day while there is no network yet.
pub fn adopt_home(lang: &str) -> Result<String, String> {
    let l = parse_lang(lang)?;
    let code = l.code.clone();
    let hear = langs::can_hear(&code);
    let region = l.region.clone().unwrap_or_default();
    update(|r| {
        r.default_lang = code.clone();
        r.region = region.clone();
        if hear && !r.enabled.contains(&code) {
            r.enabled.push(code.clone());
        }
        r.ignored.retain(|x| *x != code);
        Ok(())
    })?;
    let name = l.display();
    // a voice it has already is enough, unless the region asks for another locale's voice
    // (install picks that locale's voice when the catalog has one, else keeps this one)
    let reg = registry::current();
    let same_locale = l.locale().is_none_or(|loc| {
        reg.voice_for(&l).is_some_and(|(_, v)| v.locale == loc)
    });
    if (reg.voice.contains_key(&code) && same_locale) || (code == "en" && l.region.is_none()) {
        // the home country's speaker of bia's gender (a voice it has may be another's)
        refresh_voices_in_background();
        return Ok(format!("home language {name}"));
    }
    install_in_background(vec![lang.trim().to_string()]);
    Ok(format!(
        "home language {name}; its voice is downloading in the background"
    ))
}

/// Install languages one after another in a background thread, retrying each every minute
/// for a day (the network may not be up yet). Progress goes to the speech log.
fn install_in_background(langs: Vec<String>) {
    if langs.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for want in langs {
            for _ in 0..24 * 60 {
                match install(&Quiet, &want, None) {
                    Ok(s) => {
                        crate::diag::log("learn", s);
                        break;
                    }
                    Err(e) => crate::diag::log("learn", format!("{want}: {e}; retrying in 1 min")),
                }
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        }
    });
}

/// Languages whose voice should be on disk but is not: the home language's voice when an
/// interrupted download (power cut, fold, flight) never registered it, and registered voices
/// whose files are gone.
pub fn unfinished(r: &registry::Registry, has_voice: impl Fn(&str) -> bool) -> Vec<String> {
    let mut todo: Vec<String> = r
        .voice
        .iter()
        .filter(|(_, id)| {
            r.voices
                .get(*id)
                .is_none_or(|v| !v.bundled && !std::path::Path::new(&v.dir).is_dir())
        })
        .map(|(l, _)| l.clone())
        .collect();
    let home = &r.default_lang;
    if !home.is_empty()
        && home != "en"
        && !r.voice.contains_key(home)
        && has_voice(home)
        && !todo.contains(home)
    {
        todo.insert(0, home.clone());
    }
    todo
}

/// At boot (also the first after an unfold or a landing): finish downloads that were cut
/// off, so learned languages speak again without being learned anew.
pub fn resume() -> Option<String> {
    let cat = catalog::load().ok();
    let todo = unfinished(&registry::current(), |l| {
        cat.as_ref()
            .and_then(|c| c.languages.get(l))
            .is_some_and(|i| !i.voices.is_empty() || !i.default_voice.is_empty())
    });
    if todo.is_empty() {
        return None;
    }
    let msg = format!(
        "speech: finishing voices in the background: {}",
        todo.iter().map(|l| label(l)).collect::<Vec<_>>().join(", ")
    );
    install_in_background(todo);
    Some(msg)
}

#[cfg(test)]
mod resume_tests {
    use super::*;
    use crate::registry::{Registry, Voice};

    #[test]
    fn finds_cut_off_voices() {
        let d = std::env::temp_dir().join(format!("bia-resume-{}", std::process::id()));
        std::fs::create_dir_all(d.join("de")).unwrap();
        let mut r = Registry::default();
        let voice = |dir: &std::path::Path, bundled| Voice {
            dir: dir.display().to_string(),
            bundled,
            ..Default::default()
        };
        r.voices.insert("v-de".into(), voice(&d.join("de"), false));
        r.voices
            .insert("v-fr".into(), voice(&d.join("fr-gone"), false));
        r.voices.insert(
            "v-en".into(),
            voice(std::path::Path::new("/nonexistent"), true),
        );
        for (l, v) in [
            ("de", "v-de"),
            ("fr", "v-fr"),
            ("en", "v-en"),
            ("es", "v-unknown"),
        ] {
            r.voice.insert(l.into(), v.into());
        }
        r.default_lang = "ru".into();
        // ru first (the home language, never registered), then the registered ones whose files are gone
        assert_eq!(unfinished(&r, |_| true), ["ru", "es", "fr"]);
        // a text-only home language has nothing to download
        assert_eq!(unfinished(&r, |_| false), ["es", "fr"]);
        r.default_lang = "en".into();
        assert_eq!(unfinished(&r, |_| true), ["es", "fr"]);
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn kept_voice_names_the_new_default() {
        let h = super::default_hint(
            Some("piper-es_ES-davefx-medium"),
            Some("piper-es_ES-davefx-medium"),
            "phonon-40m-es",
        )
        .unwrap();
        assert!(h.contains("phonon-40m-es") && h.contains("davefx"));
        assert!(super::default_hint(
            Some("phonon-40m-es"),
            Some("phonon-40m-es"),
            "phonon-40m-es"
        )
        .is_none());
        assert!(super::default_hint(None, Some("phonon-40m-es"), "phonon-40m-es").is_none());
    }
}

#[cfg(test)]
mod gender_tests {
    use super::*;

    fn cat() -> Catalog {
        serde_json::from_value(serde_json::json!({
            "languages": {
                "es": {"name": "Spanish", "default_voice": "phonon-40m-es",
                       "voices": ["phonon-40m-es", "piper-es_ES-davefx-medium", "piper-es_AR-daniela-high"]},
                "ru": {"name": "Russian", "default_voice": "piper-ru_RU-denis-medium",
                       "voices": ["piper-ru_RU-denis-medium", "piper-ru_RU-irina-medium", "piper-ru_RU-dmitri-medium"]},
                "pt": {"name": "Portuguese", "default_voice": "phonon-40m-pt",
                       "voices": ["phonon-40m-pt", "piper-pt_PT-tugao-medium"]}
            },
            "voices": {
                "phonon-40m-es": {"kind": "phonon", "langs": ["es"], "locale": "es_ES"},
                "phonon-40m-pt": {"kind": "phonon", "langs": ["pt"], "locale": "pt_BR"},
                "piper-es_ES-davefx-medium": {"kind": "vits", "langs": ["es"], "locale": "es_ES", "gender": "male", "quality": "medium"},
                "piper-es_AR-daniela-high": {"kind": "vits", "langs": ["es"], "locale": "es_AR", "gender": "female", "quality": "high"},
                "piper-ru_RU-denis-medium": {"kind": "vits", "langs": ["ru"], "locale": "ru_RU", "gender": "male", "quality": "medium"},
                "piper-ru_RU-irina-medium": {"kind": "vits", "langs": ["ru"], "locale": "ru_RU", "gender": "female", "quality": "medium"},
                "piper-ru_RU-dmitri-medium": {"kind": "vits", "langs": ["ru"], "locale": "ru_RU", "quality": "medium"},
                "piper-pt_PT-tugao-medium": {"kind": "vits", "langs": ["pt"], "locale": "pt_PT", "quality": "medium"}
            },
            "extras": {
                "phonon-speaker-es_ES-female": {"kind": "phonon-speaker"},
                "phonon-speaker-es_ES-male": {"kind": "phonon-speaker"},
                "phonon-speaker-es_MX-female": {"kind": "phonon-speaker"},
                "phonon-speaker-pt_BR-female": {"kind": "phonon-speaker"}
            }
        }))
        .unwrap()
    }

    fn pick(lang: &str, gender: &str, had: Option<&str>) -> Option<String> {
        let c = cat();
        let l = langs::parse(lang).unwrap();
        let mut r = registry::Registry { gender: gender.into(), ..Default::default() };
        r.voice.clear();
        if let Some(h) = had {
            r.voice.insert(l.code.clone(), h.into());
        }
        pick_voice(&c, &c.languages[&l.code], &l, &r).0
    }

    #[test]
    fn voices_follow_bias_gender() {
        // Phonon speaks Spanish of Spain and Mexico in either gender: its speakers do it
        assert_eq!(pick("es-ES", "female", None).as_deref(), Some("phonon-40m-es"));
        assert_eq!(pick("es-MX", "female", None).as_deref(), Some("phonon-40m-es"));
        // Russian has no Phonon: a female bia gets Irina, a male one Denis, even when it had the other
        assert_eq!(pick("ru", "female", None).as_deref(), Some("piper-ru_RU-irina-medium"));
        assert_eq!(pick("ru", "female", Some("piper-ru_RU-denis-medium")).as_deref(), Some("piper-ru_RU-irina-medium"));
        assert_eq!(pick("ru", "male", Some("piper-ru_RU-denis-medium")).as_deref(), Some("piper-ru_RU-denis-medium"));
        // no gender: the voice it had stays
        assert_eq!(pick("ru", "", Some("piper-ru_RU-dmitri-medium")).as_deref(), Some("piper-ru_RU-dmitri-medium"));
        // Spain's Portuguese has no Phonon speaker: the country's Piper voice
        assert_eq!(pick("pt-PT", "female", None).as_deref(), Some("piper-pt_PT-tugao-medium"));
    }

    #[test]
    fn phonon_speaker_by_gender_and_country() {
        let mut r = registry::Registry { gender: "female".into(), ..Default::default() };
        let d = std::env::temp_dir().join(format!("bia-spk-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for k in ["phonon-speaker-es_ES-female", "phonon-speaker-es_MX-female", "phonon-speaker-es_ES-male"] {
            let f = d.join(k);
            std::fs::write(&f, b"x").unwrap();
            r.extras.insert(k.into(), f.display().to_string());
        }
        let got = |r: &registry::Registry, loc| r.phonon_speaker("es", loc).map(|p| p.rsplit('/').next().unwrap().to_string());
        assert_eq!(got(&r, Some("es_MX")).as_deref(), Some("phonon-speaker-es_MX-female"));
        assert_eq!(got(&r, Some("es_ES")).as_deref(), Some("phonon-speaker-es_ES-female"));
        // a country with no speaker: the same gender from another country, never the other gender
        assert!(got(&r, Some("es_AR")).unwrap().ends_with("-female"));
        r.gender = "male".into();
        assert_eq!(got(&r, Some("es_MX")).as_deref(), Some("phonon-speaker-es_ES-male"));
        r.gender = "neutral".into();
        assert_eq!(got(&r, Some("es_ES")), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}

