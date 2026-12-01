"""Spoken language ID on short phone clips: whisper-tiny (sherpa, what bia calls use),
whisper tiny/base (language-token probabilities), SpeechBrain VoxLingua107 ECAPA.
Each scored open-set (argmax over all) and restricted (argmax over candidates)."""
import json, os, sys, time
import numpy as np, soundfile as sf, torch
torch.set_num_threads(2)
data = sys.argv[1]; tiny_dir = sys.argv[2]
clips = json.load(open(os.path.join(data, "clips.json")))
if os.environ.get("LIMIT"): clips = clips[::len(clips)//int(os.environ["LIMIT"])]
LANGS = sorted({c["lang"] for c in clips})
rng = np.random.default_rng(1)

def speech_start(x):
    fr = 320; e = np.array([np.sqrt(np.mean(x[i:i+fr]**2)) for i in range(0, len(x)-fr, fr)])
    thr = max(e.max() * 0.1, 1e-3)
    idx = np.argmax(e > thr); return idx * fr

def phone(x):  # band-limit 300-3400 like narrowband telephony (wideband clips only)
    import scipy.signal as ss
    b, a = ss.butter(4, [300/8000, 3400/8000], "band"); return ss.lfilter(b, a, x).astype(np.float32)

def variants(c):
    x, sr = sf.read(c["wav"], dtype="float32"); assert sr == 16000
    if not c["phone"]: x = phone(x)
    s = speech_start(x); x = x[s:]
    pk = np.abs(x).max() + 1e-9
    out = {"full": x}
    for d in (1.0, 1.5, 3.0):
        if len(x) >= d * 16000: out[f"{d}s"] = x[: int(d * 16000)]
    if "1.5s" in out:
        y = out["1.5s"] / pk * 4.0  # 4x over full scale: hard clipping like peak=32767
        out["1.5s+clip"] = np.clip(y, -1, 1).astype(np.float32)
    return out

# --- sherpa whisper-tiny (production)
import sherpa_onnx
def find(d, pat):
    import glob; return sorted(glob.glob(os.path.join(d, pat)))[0]
slid = sherpa_onnx.SpokenLanguageIdentification(sherpa_onnx.SpokenLanguageIdentificationConfig(
    whisper=sherpa_onnx.SpokenLanguageIdentificationWhisperConfig(encoder=find(tiny_dir, "*encoder*.onnx"), decoder=find(tiny_dir, "*decoder*.onnx")), num_threads=2))
def sherpa_tiny(x):
    s = slid.create_stream(); s.accept_waveform(16000, x); return {slid.compute(s): 1.0}

# --- HF whisper: language-token probabilities
from transformers import WhisperProcessor, WhisperForConditionalGeneration
W = {}
for name in ("tiny", "base"):
    p = WhisperProcessor.from_pretrained(f"openai/whisper-{name}"); m = WhisperForConditionalGeneration.from_pretrained(f"openai/whisper-{name}").eval()
    from transformers.models.whisper.tokenization_whisper import LANGUAGES
    tok = p.tokenizer; lang_ids = {c: tok.convert_tokens_to_ids(f"<|{c}|>") for c in LANGUAGES}
    W[name] = (p, m, lang_ids)
def whisper(name):
    p, m, lang_ids = W[name]
    ids = list(lang_ids.values()); codes = list(lang_ids.keys())
    def f(x):
        feats = p(x, sampling_rate=16000, return_tensors="pt").input_features
        with torch.no_grad():
            enc = m.model.encoder(feats).last_hidden_state
            out = m(encoder_outputs=(enc,), decoder_input_ids=torch.tensor([[m.config.decoder_start_token_id]]))
        lg = out.logits[0, -1, ids]; pr = torch.softmax(lg, -1).numpy()
        return dict(zip(codes, pr))
    return f

# --- SpeechBrain ECAPA VoxLingua107
from speechbrain.inference.classifiers import EncoderClassifier
ec = EncoderClassifier.from_hparams(source="speechbrain/lang-id-voxlingua107-ecapa", savedir=os.path.join(data, "..", "sb-ecapa"), run_opts={"device": "cpu"})
sb_labels = [ec.hparams.label_encoder.decode_ndim(i) for i in range(len(ec.hparams.label_encoder))]
sb_codes = [l.split(":")[0].strip() for l in sb_labels]
def speechbrain(x):
    with torch.no_grad():
        out = ec.classify_batch(torch.from_numpy(x)[None])
    pr = torch.softmax(out[0][0], -1).numpy() if out[0].shape[-1] == len(sb_codes) else out[0][0].exp().numpy()
    return dict(zip(sb_codes, pr))

MODELS = {"sherpa-tiny (now)": sherpa_tiny, "whisper-tiny": whisper("tiny"), "whisper-base": whisper("base"), "speechbrain-ecapa": speechbrain}
OTHER = {"en": "ru"}  # Fred: speaks en+ru; for other langs the pair is {L, en}
res = {}  # (model, variant) -> [open_ok, cand_ok, pair_ok, n, ms]
for i, c in enumerate(clips):
    L = c["lang"]; pair = {L, OTHER.get(L, "en")}
    for v, x in variants(c).items():
        for mname, f in MODELS.items():
            t = time.perf_counter(); pr = f(x); ms = (time.perf_counter() - t) * 1000
            top = max(pr, key=pr.get)
            cand = max(LANGS, key=lambda l: pr.get(l, -1)); pr2 = max(pair, key=lambda l: pr.get(l, -1))
            r = res.setdefault((mname, v), [0, 0, 0, 0, 0.0])
            if mname.startswith("sherpa"):
                r[0] += top == L; r[1] += top == L; r[2] += top == L
            else:
                r[0] += top == L; r[1] += cand == L; r[2] += pr2 == L
            r[3] += 1; r[4] += ms
    if i % 30 == 29: print(f"{i+1}/{len(clips)}", flush=True)
json.dump({f"{k[0]}|{k[1]}": v for k, v in res.items()}, open(os.path.join(data, "results.json"), "w"), indent=1)
print(f"{'model':20} {'clip':10} {'open':>6} {'8 langs':>8} {'pair':>6} {'n':>4} {'ms':>6}")
for (m, v), (a, b, c_, n, ms) in sorted(res.items(), key=lambda kv: (kv[0][1], kv[0][0])):
    print(f"{m:20} {v:10} {a/n:6.0%} {b/n:8.0%} {c_/n:6.0%} {n:4} {ms/n:6.0f}")
