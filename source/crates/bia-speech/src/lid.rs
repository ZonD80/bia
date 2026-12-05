//! Spoken language identification for calls: SpeechBrain's VoxLingua107 ECAPA-TDNN
//! (Apache-2.0), exported to ONNX with its filterbank front end (waveform in, log
//! probabilities of 107 languages out) and quantized to int8 (22 MB), run on the image's
//! onnxruntime (the one sherpa-onnx ships) through `ort`, in the process's one environment
//! (`bia_ort`).
//!
//! It is used for what it is good at: choosing among the few languages a call can be in
//! (the ones bia learned and the current one). On 8 kHz phone calls it picked the right one
//! of two 90% of the time on 1 s phrases, 94% on 1.5 s (92% clipped), 98% on 3 s, where
//! whisper-tiny's single best guess out of ~99 languages was right 50/61/49/77%.
//! Asked to name the language among all 107 it is poor on phone audio (Russian came out
//! Belarusian 29 times of 30), so a language bia does not know is never taken from it
//! alone: Whisper names it, this model only confirms it beats the known ones.
//!
//! Model: `$BIA_LID_MODEL`, else the image's `speech/lid/<FILE>`, else
//! `files/speech/models/lid/<FILE>`. Without it calls fall back to whisper-tiny.

use ort::session::Session;
use ort::value::Tensor;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

pub const FILE: &str = "voxlingua107-ecapa.int8.onnx";

/// The model's classes, in output order, as bia names languages (the model says `iw`
/// for Hebrew: `he` here;
/// `jw` = Javanese as in Whisper).
pub const LABELS: [&str; 107] = [
    "ab", "af", "am", "ar", "as", "az", "ba", "be", "bg", "bn", "bo", "br", "bs", "ca", "ceb",
    "cs", "cy", "da", "de", "el", "en", "eo", "es", "et", "eu", "fa", "fi", "fo", "fr", "gl", "gn",
    "gu", "gv", "ha", "haw", "hi", "hr", "ht", "hu", "hy", "ia", "id", "is", "it", "he", "ja",
    "jw", "ka", "kk", "km", "kn", "ko", "la", "lb", "ln", "lo", "lt", "lv", "mg", "mi", "mk", "ml",
    "mn", "mr", "ms", "mt", "my", "ne", "nl", "nn", "no", "oc", "pa", "pl", "ps", "pt", "ro", "ru",
    "sa", "sco", "sd", "si", "sk", "sl", "sn", "so", "sq", "sr", "su", "sv", "sw", "ta", "te",
    "tg", "th", "tk", "tl", "tr", "tt", "uk", "ur", "uz", "vi", "war", "yi", "yo", "zh",
];

pub fn model_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("BIA_LID_MODEL") {
        return Some(PathBuf::from(p)).filter(|p| p.is_file());
    }
    [
        crate::paths::bundled().join("lid").join(FILE),
        crate::paths::models().join("lid").join(FILE),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

fn session() -> Result<&'static Mutex<Session>, String> {
    static S: OnceLock<Result<Mutex<Session>, String>> = OnceLock::new();
    S.get_or_init(|| {
        let path = model_path().ok_or("no language identification model")?;
        let s = Session::builder(bia_ort::env()?)
            .map_err(|e| e.to_string())?
            // the CPU, as it was measured (ort's default may pick a reduced-precision device)
            .with_auto_device(ort::session::builder::AutoDevicePolicy::PreferCPU)
            .map_err(|e| e.to_string())?
            .with_intra_threads(2)
            .map_err(|e| e.to_string())?
            .commit_from_file(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(Mutex::new(s))
    })
    .as_ref()
    .map_err(Clone::clone)
}

/// Whether the model is there (calls use it, else whisper-tiny).
pub fn available() -> bool {
    model_path().is_some()
}

/// Probability of each language in [`LABELS`] for 16 kHz mono speech.
#[derive(Clone, Debug)]
pub struct Scores(pub Vec<f32>);

impl Scores {
    pub fn of(&self, lang: &str) -> f32 {
        LABELS
            .iter()
            .position(|l| *l == lang)
            .map_or(0.0, |i| self.0[i])
    }

    /// The likeliest of `cands` (codes the model does not know are skipped) and its share
    /// of their probability.
    pub fn best_of<'a>(&self, cands: impl IntoIterator<Item = &'a str>) -> Option<(String, f32)> {
        let mut v: Vec<(&str, f32)> = cands
            .into_iter()
            .filter(|c| LABELS.contains(c))
            .map(|c| (c, self.of(c)))
            .collect();
        v.sort_by(|a, b| a.0.cmp(b.0));
        v.dedup_by(|a, b| a.0 == b.0);
        let total: f32 = v.iter().map(|x| x.1).sum();
        let (l, p) = v.into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
        Some((l.to_string(), if total > 0.0 { p / total } else { 0.0 }))
    }

    /// The top `n` languages, for logs.
    pub fn top(&self, n: usize) -> Vec<(String, f32)> {
        let mut v: Vec<(String, f32)> = LABELS
            .iter()
            .map(|l| l.to_string())
            .zip(self.0.iter().copied())
            .collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v.truncate(n);
        v.into_iter()
            .map(|(l, p)| (l, (p * 100.0).round() / 100.0))
            .collect()
    }
}

pub fn scores(samples: &[f32]) -> Result<Scores, String> {
    if samples.len() < 1600 {
        return Err("too short".into());
    }
    let s = session()?;
    let mut s = s.lock().map_err(|_| "lid lock")?;
    let input = Tensor::from_array(([1usize, samples.len()], samples.to_vec()))
        .map_err(|e| e.to_string())?;
    let out = s.run(ort::inputs![input]).map_err(|e| e.to_string())?;
    let (_, logp) = out[0]
        .try_extract_tensor::<f32>()
        .map_err(|e| e.to_string())?;
    if logp.len() != LABELS.len() {
        return Err(format!("language model gave {} classes", logp.len()));
    }
    Ok(Scores(logp.iter().map(|x| x.exp()).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn best_of_candidates() {
        let mut p = vec![0.0; LABELS.len()];
        let at = |l: &str| LABELS.iter().position(|x| *x == l).unwrap();
        p[at("be")] = 0.6;
        p[at("ru")] = 0.3;
        p[at("en")] = 0.1;
        let s = Scores(p);
        let (l, share) = s.best_of(["en", "ru", "ru", "xx"]).unwrap();
        assert_eq!(l, "ru");
        assert!((share - 0.75).abs() < 1e-6);
        assert_eq!(s.top(1)[0].0, "be");
        assert!(s.best_of(["xx"]).is_none());
    }

    /// Needs onnxruntime and the model: BIA_ONNXRUNTIME=<libonnxruntime> BIA_LID_MODEL=<onnx>
    /// BIA_LID_WAV=<recording> BIA_LID_EXPECT=<lang>.
    #[test]
    fn identifies_a_recording() {
        let (Ok(wav), Ok(expect)) = (
            std::env::var("BIA_LID_WAV"),
            std::env::var("BIA_LID_EXPECT"),
        ) else {
            eprintln!("skipped: set BIA_ONNXRUNTIME, BIA_LID_MODEL, BIA_LID_WAV, BIA_LID_EXPECT");
            return;
        };
        let pcm = crate::audio::decode_file(std::path::Path::new(&wav)).unwrap();
        // as in the chrome MCP: the process's one environment is already up (OCR made it)
        bia_ort::env().unwrap();
        // and sherpa (whisper-tiny, which loads the same library) in the process too
        if std::env::var("BIA_SPEECH_DIR").is_ok() {
            let reg = crate::registry::current();
            let w = crate::models::slid(&reg)
                .unwrap()
                .lock()
                .unwrap()
                .detect(&pcm)
                .unwrap();
            eprintln!("whisper-tiny: {w}");
        }
        let s = scores(&pcm).unwrap();
        eprintln!("top {:?}", s.top(5));
        // as in a call: the language spoken against the other one bia knows
        let other = if expect == "en" { "ru" } else { "en" };
        assert_eq!(s.best_of([expect.as_str(), other]).unwrap().0, expect);
    }
}
