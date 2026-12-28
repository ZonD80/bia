//! Live call speech, one `Listener` per remote participant: Silero VAD over the
//! incoming audio (resampled to 16 kHz). Segments end at short pauses; an utterance is
//! complete when the speaker has been quiet for `GAP_SECS` (or after `MAX_SECS`).
//! Transcription runs off the audio thread via `Utterance::transcribe`.

use crate::models::{self, Segment, Vad};
use crate::pipeline::{self, Heard, LangState, Opts};
use crate::registry;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

const GAP_SECS: f32 = 0.7;
const MAX_SECS: f32 = 20.0;
/// VAD segments closer than this are one stretch of speech (words of a sentence, numbers
/// counted out) unless both sides are long enough to stand alone.
const JOIN_GAP_SECS: f32 = 1.0;
/// A segment this long keeps its own language identification (pipeline LID_MIN_SECS is 1 s).
const STANDS_ALONE_SECS: f32 = 1.5;
/// Real audio kept around joined segments: Whisper needs the edges of words.
const PAD_SECS: f32 = 0.15;
/// The VAD keeps speech this short in calls (a 0.2 s "six" on phone audio)...
const MIN_SPEECH_SECS: f32 = 0.1;
/// ...but a blip under this with no speech near it (a click, a breath) is dropped.
const LONE_MIN_SECS: f32 = 0.25;

pub struct Listener {
    /// None while the cloud hears the call (nothing loaded here).
    vad: Option<Vad>,
    /// Cloud speech-to-text for the call; the local models take over if it fails.
    ear: Option<crate::cloud::Ear>,
    min_silence: f32,
    rate: u32,
    /// Leftover input samples when resampling 48 kHz → 16 kHz in groups of three.
    carry: Vec<f32>,
    fed: usize,
    pieces: Vec<Segment>,
    state: Arc<Mutex<LangState>>,
    /// Quiet that ends an utterance (GAP_SECS unless the bus sets its own).
    gap: f32,
    /// The 16 kHz stream since a little before the current utterance (`audio_at` = index
    /// of its first sample in the stream): joined segments are cut from it, pauses and all.
    audio: Vec<f32>,
    audio_at: usize,
    /// Streaming call model (Kroko): decodes on its own thread while the caller speaks.
    live: Option<Live>,
    /// Language of the utterance's first segment, found while waiting for the end.
    pre: Option<mpsc::Receiver<pipeline::Pre>>,
    /// The call's language, fixed by bia: every phrase is decoded in it, no detection.
    forced: Option<String>,
    /// The incoming audio as received, kept with the last calls (`callrec`).
    rec: crate::callrec::Track,
}

pub struct Utterance {
    pieces: Vec<Segment>,
    state: Arc<Mutex<LangState>>,
    /// The streaming model's text of this utterance, ready about when it ended.
    live: Option<mpsc::Receiver<String>>,
    /// Found ahead for an utterance of one segment.
    pre: Option<mpsc::Receiver<pipeline::Pre>>,
    forced: Option<String>,
    /// Recording track and the utterance's start in the call (seconds), for events.jsonl.
    track: String,
    at: f32,
    /// The cloud's phrase: (text, language as it gave it, model).
    cloud: Option<(String, String, String)>,
}

/// Audio before the VAD noticed speech, fed first (Silero reports a start a little late).
const LIVE_PREROLL_SECS: f32 = 0.6;
/// Speech the VAD dropped (a click): stop feeding after this much quiet.
const LIVE_IDLE_SECS: f32 = 2.0;

enum LiveMsg {
    Audio(Vec<f32>),
    Finish(mpsc::Sender<String>),
}

/// A streaming recognizer on its own thread: audio goes in as it arrives, so the words
/// are already decoded when the speaker stops.
struct Live {
    tx: mpsc::Sender<LiveMsg>,
    /// Feeding the current stretch of speech.
    on: bool,
    /// Samples since the VAD last heard speech while `on`.
    idle: usize,
}

impl Live {
    fn start(id: String) -> Option<Self> {
        let (tx, rx) = mpsc::channel::<LiveMsg>();
        std::thread::Builder::new()
            .name("bia-live-asr".into())
            .spawn(move || {
                models::nice_thread();
                let reg = registry::current();
                let rec = match models::recognizer(&reg, &id) {
                    Ok(r) => r,
                    Err(e) => {
                        crate::diag::log("speech", format!("live {id}: {e}"));
                        return; // senders see a closed channel: the pipeline decodes instead
                    }
                };
                let mut stream: Option<models::OnlineStream> = None;
                while let Ok(m) = rx.recv() {
                    let Ok(r) = rec.lock() else { return };
                    match m {
                        LiveMsg::Audio(x) => {
                            if stream.is_none() {
                                stream = r.stream();
                            }
                            if let Some(s) = &stream {
                                s.accept(&x);
                                r.advance(s);
                            }
                        }
                        LiveMsg::Finish(back) => {
                            let text = stream.take().map(|s| r.finish(&s)).unwrap_or_default();
                            let _ = back.send(text);
                        }
                    }
                }
            })
            .ok()?;
        Some(Self {
            tx,
            on: false,
            idle: 0,
        })
    }

    /// The text so far, for an utterance that just ended (starts a new stretch).
    fn finish(&mut self) -> Option<mpsc::Receiver<String>> {
        let was = std::mem::replace(&mut self.on, false);
        let (back, rx) = mpsc::channel();
        self.tx.send(LiveMsg::Finish(back)).ok()?;
        was.then_some(rx)
    }
}

impl Listener {
    /// `rate`: sample rate of the mono i16 audio passed to `push`.
    pub fn new(rate: u32) -> Result<Self, String> {
        Self::with_lang(rate, None)
    }

    /// Start in `lang` (the caller's preferred language, from the addressbook) instead
    /// of the default; it is enabled for hearing if it was not.
    pub fn with_lang(rate: u32, lang: Option<String>) -> Result<Self, String> {
        let start = lang.filter(|l| crate::langs::can_hear(l));
        if let Some(l) = &start {
            let _ = crate::learn::enable_hearing(l);
        }
        let reg = registry::current();
        let min_silence = if reg.settings.split_pauses { 0.25 } else { 0.5 };
        let ear = crate::cloud::config().map(|c| crate::cloud::Ear::open(&c));
        let vad = match ear {
            Some(_) => None,
            None => Some(Vad::new(&reg, min_silence, MAX_SECS, MIN_SPEECH_SECS)?),
        };
        Ok(Self {
            vad,
            min_silence,
            rate,
            carry: Vec::new(),
            fed: 0,
            pieces: Vec::new(),
            state: Arc::new(Mutex::new(LangState::new(
                start.as_deref().unwrap_or(&reg.default_lang),
            ))),
            gap: GAP_SECS,
            audio: Vec::new(),
            audio_at: 0,
            live: ear
                .is_none()
                .then(|| {
                    reg.asr
                        .get(&reg.asr_call)
                        .filter(|a| a.kind == models::ONLINE)
                        .and_then(|_| Live::start(reg.asr_call.clone()))
                })
                .flatten(),
            ear,
            pre: None,
            forced: None,
            rec: crate::callrec::Track::open("peer", rate),
        })
    }

    /// Hear the whole call in `lang` (bia was told the call's language): no language
    /// detection, which also keeps a short "Hello" from being taken for another language.
    /// The streaming call model is dropped when it does not know `lang` (Whisper takes it).
    pub fn force_lang(&mut self, lang: &str) -> Result<(), String> {
        let code = crate::langs::parse(lang)
            .map(|l| l.code)
            .ok_or_else(|| format!("unknown language {lang}"))?;
        // the cloud hears more languages than this machine's models
        if self.ear.is_none() && !crate::langs::can_hear(&code) {
            return Err(format!(
                "{code} can not be heard (no speech model knows it)"
            ));
        }
        let _ = crate::learn::enable_hearing(&code);
        let reg = registry::current();
        if crate::pipeline::call_model_for(&reg, &reg.asr_call, &code) != reg.asr_call {
            self.live = None;
        }
        self.state.lock().unwrap_or_else(|e| e.into_inner()).current = code.clone();
        self.forced = Some(code);
        Ok(())
    }

    /// A longer pause before an utterance counts as finished: phone calls (narrowband,
    /// network dropouts) split sentences at 0.7 s.
    pub fn set_gap(&mut self, secs: f32) {
        self.gap = secs.clamp(0.3, 5.0);
    }

    fn to_16k(&mut self, pcm: &[i16]) -> Vec<f32> {
        let mut x = std::mem::take(&mut self.carry);
        x.extend(crate::audio::i16_to_f32(pcm));
        if self.rate == 48_000 {
            let keep = x.len() % 3;
            self.carry = x.split_off(x.len() - keep);
        }
        crate::audio::resample(&x, self.rate, 16_000)
    }

    /// Feed call audio; returns an utterance once the speaker paused.
    pub fn push(&mut self, pcm: &[i16]) -> Option<Utterance> {
        // a live call keeps its models loaded through long silences
        crate::idle::touch();
        self.rec.write(pcm);
        let x = self.to_16k(pcm);
        if let Some(ear) = &self.ear {
            if let Some(why) = ear.failed() {
                crate::diag::log("speech", format!("cloud hearing stopped ({why}); this machine's models hear the call"));
                self.ear = None;
                let reg = registry::current();
                match Vad::new(&reg, self.min_silence, MAX_SECS, MIN_SPEECH_SECS) {
                    Ok(v) => self.vad = Some(v),
                    Err(e) => crate::diag::log("speech", format!("no local VAD either: {e}")),
                }
            } else {
                ear.push(&x);
                self.fed += x.len();
                let (text, lang) = ear.phrase()?;
                return Some(Utterance {
                    pieces: Vec::new(),
                    state: self.state.clone(),
                    live: None,
                    pre: None,
                    forced: self.forced.clone(),
                    track: self.rec.name.clone(),
                    at: self.rec.start + self.fed as f32 / 16_000.0,
                    cloud: Some((text, lang, ear.model.clone())),
                });
            }
        }
        let Some(vad) = self.vad.as_mut() else {
            return None;
        };
        let accepted = vad.accept(&x);
        let vad_speaking = vad.speaking();
        self.fed += x.len();
        self.audio.extend_from_slice(&x);
        let had = self.pieces.len();
        self.pieces.extend(accepted);
        // the first segment of an utterance: find its language while waiting for the end
        if had == 0 && self.pieces.len() == 1 && self.forced.is_none() {
            let (tx, rx) = mpsc::channel();
            let samples = self.pieces[0].samples.clone();
            let ok = std::thread::Builder::new()
                .name("bia-speech-pre".into())
                .spawn(move || {
                    let _ = tx.send(pipeline::prepare(&registry::current(), &samples));
                })
                .is_ok();
            self.pre = ok.then_some(rx);
        } else if self.pieces.len() > 1 {
            self.pre = None;
        }
        let speaking = vad_speaking || !self.pieces.is_empty();
        if let Some(live) = &mut self.live {
            if live.on {
                let _ = live.tx.send(LiveMsg::Audio(x.clone()));
                live.idle = if vad_speaking {
                    0
                } else {
                    live.idle + x.len()
                };
                if self.pieces.is_empty() && live.idle as f32 >= LIVE_IDLE_SECS * 16_000.0 {
                    let _ = live.finish(); // a false start: drop what it heard
                }
            } else if speaking {
                let n = ((LIVE_PREROLL_SECS * 16_000.0) as usize).min(self.audio.len());
                let _ = live
                    .tx
                    .send(LiveMsg::Audio(self.audio[self.audio.len() - n..].to_vec()));
                live.on = true;
                live.idle = 0;
            }
        }
        // nothing pending: keep only the last moments (the VAD reports a segment a little
        // after it began, and the padding reaches back)
        let keep = if self.pieces.is_empty() {
            2.0
        } else {
            MAX_SECS + 5.0
        };
        let keep = (keep * 16_000.0) as usize;
        if self.audio.len() > keep {
            let cut = self.audio.len() - keep;
            self.audio.drain(..cut);
            self.audio_at += cut;
        }
        let last = self.pieces.last()?;
        let end = last.start + last.samples.len();
        let total: usize = self.pieces.iter().map(|p| p.samples.len()).sum();
        let quiet =
            !vad_speaking && self.fed.saturating_sub(end) as f32 >= self.gap * 16_000.0;
        if quiet || total as f32 >= MAX_SECS * 16_000.0 {
            let pieces = join_close(std::mem::take(&mut self.pieces), &self.audio, self.audio_at);
            let live = self.live.as_mut().and_then(Live::finish);
            let pre = self.pre.take().filter(|_| pieces.len() == 1);
            let at = self.rec.start + pieces.first().map_or(0.0, |p| p.start as f32 / 16_000.0);
            let track = self.rec.name.clone();
            return Some(Utterance {
                pieces,
                state: self.state.clone(),
                live,
                pre,
                forced: self.forced.clone(),
                track,
                at,
                cloud: None,
            });
        }
        None
    }
}

/// Join neighbouring VAD segments into one stretch of the real audio (with the pauses
/// between them and a little around) when they are close and at least one is short.
/// Decoded one by one, half-second words ("three", "four") come out as noise: the VAD
/// cuts a counted-out number or a slow sentence word by word on phone audio. Long
/// segments stay apart, so a switch of language between sentences is still seen.
/// `audio` is the stream from sample `at`; a piece outside it is kept as it is.
fn join_close(pieces: Vec<Segment>, audio: &[f32], at: usize) -> Vec<Segment> {
    let rate = 16_000.0;
    let long = |n: usize| n as f32 / rate >= STANDS_ALONE_SECS;
    let mut groups: Vec<(usize, usize, Vec<Segment>)> = Vec::new(); // (start, end, parts)
    for p in pieces {
        let (s, e) = (p.start, p.start + p.samples.len());
        if let Some((gs, ge, parts)) = groups.last_mut() {
            let close = s.saturating_sub(*ge) as f32 / rate <= JOIN_GAP_SECS;
            let both_long = long(*ge - *gs) && long(e - s);
            if close && !both_long {
                *ge = e.max(*ge);
                parts.push(p);
                continue;
            }
        }
        groups.push((s, e, vec![p]));
    }
    let pad = (PAD_SECS * rate) as usize;
    groups.retain(|(_, _, parts)| {
        parts.len() > 1 || parts[0].samples.len() as f32 / rate >= LONE_MIN_SECS
    });
    groups
        .into_iter()
        .map(|(s, e, mut parts)| {
            let from = s.saturating_sub(pad).max(at);
            let to = (e + pad).min(at + audio.len());
            if parts.len() == 1 && from >= s && to <= e {
                return parts.pop().unwrap();
            }
            if s < at || e > at + audio.len() {
                // not in the kept audio (cannot happen within MAX_SECS): the VAD's own pieces
                let mut samples = Vec::new();
                for p in parts {
                    samples.extend(p.samples);
                }
                return Segment { start: s, samples };
            }
            Segment {
                start: from,
                samples: audio[from - at..to - at].to_vec(),
            }
        })
        .collect()
}

impl Listener {
    /// The speaker is talking right now (VAD inside a segment).
    pub fn in_speech(&self) -> bool {
        if let Some(ear) = &self.ear {
            return ear.speaking();
        }
        self.vad.as_ref().is_some_and(|v| v.speaking())
    }

    /// Someone is talking over bia (`said`: what bia is saying, if known) and means it: on
    /// cloud speech, a partial transcript of at least BARGE_WORDS words that are not bia's
    /// own voice coming back; a cough, "mm-hm" or "okay" does not stop bia. On this
    /// machine's models, any speech (the caller counts how long it lasts).
    pub fn barge_in(&self, said: Option<&str>) -> bool {
        let Some(ear) = &self.ear else {
            return self.in_speech();
        };
        let Some(p) = ear.partial() else {
            return false;
        };
        let words = p.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
        words >= BARGE_WORDS && !said.is_some_and(|s| is_echo(&p, s))
    }
}

impl Utterance {
    pub fn secs(&self) -> f32 {
        self.pieces.iter().map(|p| p.samples.len()).sum::<usize>() as f32 / 16_000.0
    }

    /// Transcribe with the call model. Utterances of one participant are serialised
    /// on their language state, so they come out in order.
    pub fn transcribe(
        self,
        echo: Option<&str>,
        speaker_key: Option<&str>,
    ) -> Result<Heard, String> {
        self.transcribe_call(echo, speaker_key, false)
    }

    /// `echo_always`: drop speech that repeats `echo` even when the echo filter setting
    /// is off (web calls, where the browser's echo cancellation may let bia through).
    pub fn transcribe_call(
        self,
        echo: Option<&str>,
        speaker_key: Option<&str>,
        echo_always: bool,
    ) -> Result<Heard, String> {
        if let Some((text, lang, model)) = self.cloud {
            return Ok(cloud_heard(
                text, &lang, model, &self.state, self.forced.as_deref(), echo, &self.track, self.at,
            ));
        }
        models::nice_thread();
        let secs = self.secs();
        let reg = registry::current();
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let asr = reg.asr_call.clone();
        let pre = self
            .pre
            .and_then(|r| r.recv_timeout(std::time::Duration::from_secs(10)).ok());
        let opts = Opts {
            asr: &asr,
            forced: self.forced.as_deref(),
            echo,
            speaker_key,
            echo_always,
            live: self.live.as_ref(),
            pre: pre.as_ref(),
        };
        let mut heard = match pipeline::transcribe(&reg, self.pieces, &mut st, &opts) {
            Ok(h) => h,
            Err(e) => {
                crate::callrec::event(
                    serde_json::json!({"track": self.track, "at": self.at, "secs": secs, "error": e}),
                );
                return Err(e);
            }
        };
        crate::callrec::event(serde_json::json!({
            "track": self.track,
            "at": (self.at * 100.0).round() / 100.0,
            "secs": (secs * 100.0).round() / 100.0,
            "lid": heard.lid,
            "sb": heard.sb,
            "routes": heard.routes,
            "new_lang": heard.new_lang,
            "current": st.current,
            "text": heard.text(),
            "dropped": heard.dropped,
        }));
        // A new language on a call: the model asks the caller whether to switch (and
        // learns it on a yes); until then the phrases stay in the call's language.
        if let Some(l) = &heard.new_lang {
            heard.notice = crate::learn::ask_notice(l);
        }
        Ok(heard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(start_s: f32, secs: f32, audio: &[f32]) -> Segment {
        let s = (start_s * 16_000.0) as usize;
        let n = (secs * 16_000.0) as usize;
        Segment {
            start: s,
            samples: audio[s..s + n].to_vec(),
        }
    }

    #[test]
    fn counted_words_become_one_stretch_with_their_pauses() {
        let audio: Vec<f32> = (0..16_000 * 10).map(|i| i as f32).collect();
        // one, two, three, four: 0.4 s words 0.5 s apart
        let pieces = vec![
            seg(1.0, 0.4, &audio),
            seg(1.9, 0.4, &audio),
            seg(2.8, 0.4, &audio),
            seg(3.7, 0.4, &audio),
        ];
        let out = join_close(pieces, &audio, 0);
        assert_eq!(out.len(), 1);
        // from 0.15 s before the first word to 0.15 s after the last, the real samples
        assert_eq!(out[0].start, (0.85 * 16_000.0) as usize);
        assert_eq!(
            out[0].samples.len(),
            ((4.1 + 0.15 - 0.85) * 16_000.0) as usize
        );
        assert_eq!(out[0].samples[0], out[0].start as f32);
    }

    #[test]
    fn long_sentences_keep_their_own_language() {
        let audio = vec![0.0f32; 16_000 * 10];
        let pieces = vec![seg(0.5, 2.0, &audio), seg(3.0, 2.5, &audio)];
        assert_eq!(join_close(pieces, &audio, 0).len(), 2);
    }

    #[test]
    fn a_short_word_joins_the_long_sentence_next_to_it() {
        let audio = vec![0.0f32; 16_000 * 10];
        let pieces = vec![seg(0.5, 0.5, &audio), seg(1.5, 2.5, &audio)];
        let out = join_close(pieces, &audio, 0);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn far_apart_stays_apart_and_lone_segments_are_untouched() {
        let audio = vec![0.0f32; 16_000 * 10];
        let pieces = vec![seg(0.5, 0.4, &audio), seg(3.0, 0.4, &audio)];
        let out = join_close(pieces, &audio, 0);
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0].start,
            (0.5 * 16_000.0) as usize - (0.15 * 16_000.0) as usize
        );
    }

    #[test]
    fn a_lone_blip_is_dropped_but_a_short_word_near_others_is_kept() {
        let audio = vec![0.0f32; 16_000 * 10];
        // a 0.15 s click far from anything, then "five" (0.4 s) and "six" (0.2 s)
        let pieces = vec![
            seg(0.5, 0.15, &audio),
            seg(4.0, 0.4, &audio),
            seg(4.8, 0.2, &audio),
        ];
        let out = join_close(pieces, &audio, 0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].start, (3.85 * 16_000.0) as usize);
    }

    #[test]
    fn audio_already_dropped_falls_back_to_the_vad_pieces() {
        let audio = vec![0.0f32; 16_000 * 10];
        let pieces = vec![seg(1.0, 0.4, &audio), seg(1.9, 0.4, &audio)];
        // the kept audio starts after the first piece began
        let out = join_close(pieces, &audio[16_000 * 2..], 16_000 * 2);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].samples.len(), (0.8 * 16_000.0) as usize);
    }
}

/// A phrase the cloud heard, as the local pipeline would give it.
#[allow(clippy::too_many_arguments)]
fn cloud_heard(
    text: String,
    lang: &str,
    model: String,
    state: &Mutex<LangState>,
    forced: Option<&str>,
    echo: Option<&str>,
    track: &str,
    at: f32,
) -> Heard {
    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
    let lang = match forced {
        Some(f) => f.to_string(),
        None if !lang.is_empty() => {
            let said = crate::cloud::lang_code(lang);
            if st.current.is_empty() || keeps_lang(&text, &said, &st.current) {
                said
            } else {
                st.current.clone()
            }
        }
        None => st.current.clone(),
    };
    let mut heard = Heard {
        model,
        ..Default::default()
    };
    if echo.is_some_and(|e| is_echo(&text, e)) {
        heard.dropped.push(format!("echo: {text}"));
    } else {
        st.current = lang.clone();
        heard.runs.push(pipeline::Run {
            lang,
            installed: true,
            text,
        });
    }
    crate::callrec::event(serde_json::json!({
        "track": track,
        "at": (at * 100.0).round() / 100.0,
        "routes": ["cloud"],
        "current": st.current,
        "text": heard.text(),
        "dropped": heard.dropped,
    }));
    heard
}

/// Talking over bia long enough to stop it: what web, Chrome, Telegram and WhatsApp calls
/// share. Feed it every piece of the caller's audio after Listener::push.
#[derive(Default)]
pub struct BargeIn {
    secs: f32,
}

impl BargeIn {
    /// Continuous speech over bia that interrupts it.
    pub const SECS: f32 = 0.3;

    /// `samples` at `rate` were just pushed; `speaking`: bia is talking into the call now;
    /// `said`: what it is saying. True once: bia should stop now.
    pub fn feed(&mut self, l: &Listener, samples: usize, rate: u32, speaking: bool, said: Option<&str>) -> bool {
        if !speaking || !l.barge_in(said) {
            self.secs = 0.0;
            return false;
        }
        self.secs += samples as f32 / rate.max(1) as f32;
        if self.secs >= Self::SECS {
            self.secs = 0.0;
            return true;
        }
        false
    }
}

/// The notice a call gives the model when bia was talked over.
pub const INTERRUPTED: &str = "[interrupted: they started talking while you were speaking]";

/// Words heard over bia that stop it (cloud speech).
pub const BARGE_WORDS: usize = 3;

/// Whether the cloud's language for `text` (`said`) is believed over the call's language
/// (`current`): a short phrase ("Hello?", "Hmm.") is often tagged wrong, and a phrase
/// written in Latin letters is not Chinese, Japanese or Korean. Only a phrase of several
/// words in a script that fits switches the call's language.
fn keeps_lang(text: &str, said: &str, current: &str) -> bool {
    let base = |l: &str| l.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    let (said_b, cur_b) = (base(said), base(current));
    if said_b == cur_b {
        return true;
    }
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return false;
    }
    let latin = letters.iter().filter(|c| c.is_ascii_alphabetic() || ('\u{00C0}'..='\u{024F}').contains(*c)).count();
    let cjk_lang = matches!(said_b.as_str(), "zh" | "ja" | "ko" | "yue");
    if cjk_lang && latin * 2 > letters.len() {
        return false;
    }
    // several words (or, in a script without spaces, several characters)
    let words = text.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).count();
    words >= 4 || (latin * 2 <= letters.len() && letters.len() >= 6)
}

/// `text` is bia's own words coming back (most of its words are in what bia was saying).
fn is_echo(text: &str, said: &str) -> bool {
    let words = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(|w| w.to_lowercase())
            .collect()
    };
    let (t, e) = (words(text), words(said));
    if t.len() < 2 {
        return false;
    }
    let hit = t.iter().filter(|w| e.contains(w)).count();
    hit * 10 >= t.len() * 8
}

#[cfg(test)]
mod cloud_tests {
    #[test]
    fn barge_in_needs_words_that_are_not_bias_own() {
        let n = |p: &str| p.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count();
        assert!(n("mm-hm") < super::BARGE_WORDS && n("okay okay") < super::BARGE_WORDS);
        assert!(n("wait, stop please") >= super::BARGE_WORDS);
        assert!(super::is_echo("I can do almost everything", "Hello, I can do almost everything on this computer."));
    }

    #[test]
    fn short_or_wrong_script_phrases_keep_the_call_language() {
        assert!(!super::keeps_lang("Hello？", "zh", "en"));
        assert!(!super::keeps_lang("What this phrase did I say you couple of seconds ago？", "zh", "en"));
        assert!(!super::keeps_lang("Hmm.", "de", "en"));
        assert!(super::keeps_lang("Hola, ¿qué tal? Mañana vamos a Valencia.", "es", "en"));
        assert!(super::keeps_lang("你能不能不说话，等一下。", "zh", "en"));
        assert!(super::keeps_lang("Did you get it?", "en", "en"));
        assert!(super::keeps_lang("Okay.", "en-US", "en"));
    }

    #[test]
    fn echo_is_most_words_of_what_bia_said() {
        assert!(super::is_echo("hola soy bia", "Hola, soy bia. ¿En qué te ayudo?"));
        assert!(!super::is_echo("quiero un vuelo a Valencia", "Hola, soy bia."));
        assert!(!super::is_echo("hola", "hola"));
    }
}
