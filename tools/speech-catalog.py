#!/usr/bin/env python3
"""Build the speech catalog for bia-mcp-lang from the sherpa-onnx GitHub releases.

    tools/speech-catalog.py [--out source/flash/MCPs/lang/catalog.json] [--cache DIR]

Every entry pins a URL, size and sha256. GitHub publishes digests for most assets;
the rest (Whisper multilingual, GTCRN, the speaker model) are downloaded once into
--cache and hashed. Re-runs reuse cached hashes (DIR/hashes.json).
"""
import argparse, hashlib, json, os, re, sys, urllib.request

REPO = "k2-fsa/sherpa-onnx"
API = f"https://api.github.com/repos/{REPO}/releases/tags/"

# Whisper's language table (tokenizer.py), code -> English name.
WHISPER = {
    "en": "English", "zh": "Chinese", "de": "German", "es": "Spanish", "ru": "Russian",
    "ko": "Korean", "fr": "French", "ja": "Japanese", "pt": "Portuguese", "tr": "Turkish",
    "pl": "Polish", "ca": "Catalan", "nl": "Dutch", "ar": "Arabic", "sv": "Swedish",
    "it": "Italian", "id": "Indonesian", "hi": "Hindi", "fi": "Finnish", "vi": "Vietnamese",
    "he": "Hebrew", "uk": "Ukrainian", "el": "Greek", "ms": "Malay", "cs": "Czech",
    "ro": "Romanian", "da": "Danish", "hu": "Hungarian", "ta": "Tamil", "no": "Norwegian",
    "th": "Thai", "ur": "Urdu", "hr": "Croatian", "bg": "Bulgarian", "lt": "Lithuanian",
    "la": "Latin", "mi": "Maori", "ml": "Malayalam", "cy": "Welsh", "sk": "Slovak",
    "te": "Telugu", "fa": "Persian", "lv": "Latvian", "bn": "Bengali", "sr": "Serbian",
    "az": "Azerbaijani", "sl": "Slovenian", "kn": "Kannada", "et": "Estonian",
    "mk": "Macedonian", "br": "Breton", "eu": "Basque", "is": "Icelandic", "hy": "Armenian",
    "ne": "Nepali", "mn": "Mongolian", "bs": "Bosnian", "kk": "Kazakh", "sq": "Albanian",
    "sw": "Swahili", "gl": "Galician", "mr": "Marathi", "pa": "Punjabi", "si": "Sinhala",
    "km": "Khmer", "sn": "Shona", "yo": "Yoruba", "so": "Somali", "af": "Afrikaans",
    "oc": "Occitan", "ka": "Georgian", "be": "Belarusian", "tg": "Tajik", "sd": "Sindhi",
    "gu": "Gujarati", "am": "Amharic", "yi": "Yiddish", "lo": "Lao", "uz": "Uzbek",
    "fo": "Faroese", "ht": "Haitian Creole", "ps": "Pashto", "tk": "Turkmen",
    "nn": "Nynorsk", "mt": "Maltese", "sa": "Sanskrit", "lb": "Luxembourgish",
    "my": "Myanmar", "bo": "Tibetan", "tl": "Tagalog", "mg": "Malagasy", "as": "Assamese",
    "tt": "Tatar", "haw": "Hawaiian", "ln": "Lingala", "ha": "Hausa", "ba": "Bashkir",
    "jw": "Javanese", "su": "Sundanese",
}
EXTRA_NAMES = {"ku": "Kurdish"}

# Default locale when a language has voices in several.
PREFERRED_LOCALE = {
    "en": "en_US", "es": "es_ES", "pt": "pt_BR", "nl": "nl_NL", "zh": "zh_CN",
    "fr": "fr_FR", "de": "de_DE",
}
# Default voice where the first medium voice is a poor pick.
PREFERRED_VOICE = {
    "en": "phonon-31m-en", "ru": "piper-ru_RU-irina-medium",
    "de": "phonon-40m-de", "fr": "phonon-40m-fr", "es": "phonon-40m-es", "pt": "phonon-40m-pt",
}
# Gradium Phonon speakers (gradium/phonon-voices, Apache 2.0), one female and one male per country:
# a Phonon voice speaks with the one of bia's gender (registry phonon_speaker), downloaded on demand.
PHONON_SPEAKERS = {
 "phonon-speaker-en_US-female": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Zoey (female, Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/NbpkqMVS3CJeq2j8.safetensors",
  "size": 256136,
  "sha256": "97c7f8c253413574406ab80dd23f49c3ebb2517163b00a9bf86b9c4cf43e7e23"
 },
 "phonon-speaker-en_US-male": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Russell (male, Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/_6Aslh2DxfmnRLmP.safetensors",
  "size": 256136,
  "sha256": "beae9e4030efce0a935fcb0f807dc0784d598bcaa87ad4aacb047436b1eaa411"
 },
 "phonon-speaker-en_GB-female": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Maeve (female, Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/6PWnV0Nq4wu7RVBT.safetensors",
  "size": 256136,
  "sha256": "56494ee67d533ad227ff0dfd0b1c13ff5aa91f1ad6e596e66c2986ba3005e844"
 },
 "phonon-speaker-en_GB-male": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Toby (male, Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/dME3IWyZBvmh1n1q.safetensors",
  "size": 256136,
  "sha256": "09ab315c7f4b72b4d71e66cb756184cedfb1f14d222d096e115bf95bfe7b29dc"
 },
 "phonon-speaker-es_ES-female": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Celia (female, Young Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/rmLBOdHrfkFym9MM.safetensors",
  "size": 256136,
  "sha256": "6ed37f47fe59674b0c9f2c099ab983d4a847ca14d09aedf80f1608a11148c757"
 },
 "phonon-speaker-es_ES-male": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Marcos (male, Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/jvPx8j8zLGQ3utZz.safetensors",
  "size": 256136,
  "sha256": "be8c5f329070f40c39007bea13cee9503fe71599704cfe55c67d6eb51f5e6eb2"
 },
 "phonon-speaker-es_MX-female": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Regina (female, Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/s58clrg2fe0MO7Y-.safetensors",
  "size": 256136,
  "sha256": "ab923d4fd9ed09954e3a91c61780bcd536f5bb5787e1d0541cb6ff56dd7ff531"
 },
 "phonon-speaker-es_MX-male": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Lalo (male, Young Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/F05gqkzX7WhKVpSL.safetensors",
  "size": 256136,
  "sha256": "08159aad0d92cb391361abaf8c4bf6ac0d8358ab1514cce8cf5c89b448395ce5"
 },
 "phonon-speaker-fr_FR-female": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Tiphaine (female, Middle-age), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/0fvH6XAKvA748v2v.safetensors",
  "size": 256136,
  "sha256": "5646677e9cf4a517e8cc316f94a34e18fa987e224925d916d6fe13396579b95b"
 },
 "phonon-speaker-fr_FR-male": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Augustin (male, Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/Tek4tJXiX6_yvXq7.safetensors",
  "size": 256136,
  "sha256": "0106f9a0d53685471695a76827f7912e6c890f21fea10b5e5160379da38ffe5b"
 },
 "phonon-speaker-de_DE-female": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Annika (female, Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/p6Uutkyi3j2iNAUu.safetensors",
  "size": 256136,
  "sha256": "0a4ec738c4222645f175dca1015686b0a628f100650a5e0ab26e88d0a9b60fd4"
 },
 "phonon-speaker-de_DE-male": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Anton (male, Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/3ZKKapPOvuWFcw9f.safetensors",
  "size": 256136,
  "sha256": "b645c79148a02f6cd2ef7a6b3658373166e19a9a1c49fb81408be5d79667e6cb"
 },
 "phonon-speaker-pt_BR-female": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Débora (female, Middle-age), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/K8mj96kYHMy8q3Hb.safetensors",
  "size": 256136,
  "sha256": "00d4323db427bb68d8b6eed15b1294840e2037bcabc1d6fe6385191efae414b0"
 },
 "phonon-speaker-pt_BR-male": {
  "kind": "phonon-speaker",
  "note": "Gradium Phonon voice Davi (male, Adult), Apache 2.0",
  "url": "https://huggingface.co/gradium/phonon-voices/resolve/da6c9ec0d47be8df5c87c730a3aa97187f3229c3/voices/NuUr_x5V90hSHzCJ.safetensors",
  "size": 256136,
  "sha256": "593c8c56619008116b30d7ad1bae5433d6834060b5b757e51799574601badd99"
 }
}

# Measured voice genders (tools/piper-genders.json: sample pitch, else a clear name).
GENDERS = json.load(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "piper-genders.json")))["genders"]

# Gradium Phonon voices (kind "phonon", streaming). Files pinned to a commit with their
# sha256 (tools: download at the commit and hash; the 40m models are gated on the Hub).
PHONON_VOICES = {
    "phonon-40m-fr": {"kind": "phonon", "langs": ["fr"], "locale": "fr_FR", "speaker": "default", "quality": "streaming", "note": "Gradium Phonon 40m (French): streams as it speaks, comes with bia; CC BY-NC 4.0 (non-commercial)", "url": "https://github.com/zond80/bia/releases/download/phonon-voices-2026-11-25/phonon-40m-fr.tar.bz2", "size": 61259306, "sha256": "907ea4ece7ecbc8c648173562bcb4ff95923eb47fbc0bcf468affae83d97b377"},
    "phonon-40m-de": {"kind": "phonon", "langs": ["de"], "locale": "de_DE", "speaker": "default", "quality": "streaming", "note": "Gradium Phonon 40m (German): streams as it speaks, comes with bia; CC BY-NC 4.0 (non-commercial)", "url": "https://github.com/zond80/bia/releases/download/phonon-voices-2026-11-25/phonon-40m-de.tar.bz2", "size": 61290997, "sha256": "4cb95676be698e6bf353f36078d77fe9eb8d19e9e3858dd5c82f3536e81e89c2"},
    "phonon-40m-es": {"kind": "phonon", "langs": ["es"], "locale": "es_ES", "speaker": "default", "quality": "streaming", "note": "Gradium Phonon 40m (Spanish): streams as it speaks, comes with bia; CC BY-NC 4.0 (non-commercial)", "url": "https://github.com/zond80/bia/releases/download/phonon-voices-2026-11-25/phonon-40m-es.tar.bz2", "size": 61220170, "sha256": "257674d39c434e286ce97746702ef005d02bb32bb7a61f07f04c26a2e336f34a"},
    "phonon-40m-pt": {"kind": "phonon", "langs": ["pt"], "locale": "pt_BR", "speaker": "default", "quality": "streaming", "note": "Gradium Phonon 40m (Portuguese): streams as it speaks, comes with bia; CC BY-NC 4.0 (non-commercial)", "url": "https://github.com/zond80/bia/releases/download/phonon-voices-2026-11-25/phonon-40m-pt.tar.bz2", "size": 61282207, "sha256": "e8c36a26f4d211702c952803a99fe92f19e3113803b00b55274d6f849a3144b6"},

    "phonon-31m-en": {"kind": "phonon", "langs": ["en"], "locale": "en_US", "speaker": "default",
                      "quality": "streaming",
                      "note": "Gradium Phonon 31m: streams as it speaks (first sound in well under a second, even on a phone), Apache 2.0",
                      "url": "", "size": 0, "sha256": "", "files": [
                       {
                        "kind": "",
                        "url": "https://huggingface.co/gradium/phonon-31m-en/resolve/92741c5b07d085ff840e26fea8ce43110b87852f/config.json",
                        "size": 4634,
                        "sha256": "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85",
                        "note": ""
                       },
                       {
                        "kind": "",
                        "url": "https://huggingface.co/gradium/phonon-31m-en/resolve/92741c5b07d085ff840e26fea8ce43110b87852f/tokenizer.json",
                        "size": 277967,
                        "sha256": "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936",
                        "note": ""
                       },
                       {
                        "kind": "",
                        "url": "https://huggingface.co/gradium/phonon-31m-en/resolve/92741c5b07d085ff840e26fea8ce43110b87852f/model.q8.gguf",
                        "size": 64512352,
                        "sha256": "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae",
                        "note": ""
                       },
                       {
                        "kind": "",
                        "url": "https://huggingface.co/gradium/phonon-31m-en/resolve/92741c5b07d085ff840e26fea8ce43110b87852f/default-voice.safetensors",
                        "size": 256136,
                        "sha256": "dc537478eaadc1a5257fcda2e3501ab81e14c111a5d95a5838f350db2afd0f1a",
                        "note": ""
                       }
                      ]},
}
# Character voices (game robots and the like) are never a default.
NOVELTY = ("glados", "turret", "jarvis")
# Broken in sherpa-onnx's conversion: trained on raw text (piper phoneme_type "text")
# but exported as an espeak model, so most of every sentence is dropped.
BROKEN = {"piper-uk_UA-ukrainian_tts-medium"}
# Character-based voices outside the Piper set (no espeak data):
# id -> (release asset, lang, speaker, quality, note)
EXTRA_VOICES = {
    "mms-ukr": ("vits-mms-ukr.tar.bz2", "uk", "male", "medium",
                "Meta MMS, male; license CC-BY-NC 4.0 (non-commercial use only)"),
    "coqui-uk-mai": ("vits-coqui-uk-mai.tar.bz2", "uk", "female", "medium",
                     "Coqui TTS (M-AILABS data), female"),
}
# Defaults prefer low (16 kHz, fastest: a phone speaks it at 0.6x real time, -high at
# 5x); people who want more pick another voice with lang_install(voice=…).
QUALITY_RANK = {"streaming": 0, "low": 0, "medium": 1, "x_low": 2, "high": 3}

WHISPER_ASR = {
    "whisper-tiny": ("sherpa-onnx-whisper-tiny.tar.bz2", "tiny", "fast; bundled; used for calls and language detection"),
    "whisper-base": ("sherpa-onnx-whisper-base.tar.bz2", "base", "better accuracy, about 2x slower than tiny"),
    "whisper-small": ("sherpa-onnx-whisper-small.tar.bz2", "small", "best accuracy here, slow on CPU; voice notes only"),
}
# NeMo transducers: no language detection, a fixed language list
# id -> (release asset, size name, languages, note)
TRANSDUCER_ASR = {
    "parakeet-v3": ("sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8.tar.bz2", "parakeet",
                    ["bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "hr", "hu", "it", "lt", "lv",
                     "mt", "nl", "pl", "pt", "ro", "ru", "sk", "sl", "sv", "uk"],
                    "NVIDIA Parakeet TDT 0.6B v3: 25 European languages, about 10x faster than whisper-small "
                    "and as accurate; voice notes in other languages use the best Whisper installed"),
}

# Moonshine: English only, very fast on a phone (call model). The release asset predates
# GitHub's digests, so its size and sha256 are pinned here (hashed from the download).
# id -> (url, size, sha256, languages, size name, note)
MOONSHINE_ASR = {
    "moonshine-tiny-en": ("https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-moonshine-tiny-en-int8.tar.bz2",
                          107600538, "d5fe6ec4334fef36255b2a4010412cad4c007e33103fec62fb5d17cad88086f2", ["en"], "moonshine",
                          "Moonshine tiny (Useful Sensors, MIT): English only, made for phones and small boards: 8x faster than speaking on a Snapdragon 660 with Parakeet-like accuracy on calls; other languages in a call go to the best Whisper installed"),
}

# Kroko streaming zipformers (Apache 2.0): decode while the caller speaks (call model).
# id -> (asr-models asset, size name, languages, note)
KROKO_NAMES = {"en": "English", "fr": "French", "de": "German", "es": "Spanish"}
KROKO_ASR = {
    f"kroko-{l}": (f"sherpa-onnx-streaming-zipformer-{l}-kroko-2025-08-06.tar.bz2", "kroko", [l],
                   f"Kroko streaming zipformer ({n}, Apache 2.0): writes words down while the caller speaks, with capitals and punctuation, so the text is ready when they stop; made for phones. {n} only; other languages in a call go to the best Whisper installed")
    for l, n in KROKO_NAMES.items()
}

# NeMo CTC models for one language, published as separate files on Hugging Face (pinned
# revision; sizes and hashes from the repo's LFS records, so nothing is downloaded here)
# id -> (repo, revision, languages, size name, note, [(file, size, sha256)])
CTC_ASR = {
    "shenava-fa": ("Reza2kn/Shenava-Rizeh-v1.0-sherpa-onnx", "57173ab4b3f6a646e1664e02f8bbec5a9386cabc", ["fa"], "shenava",
                   "Shenava Rizeh v1.0 (Apache-2.0): Persian only, about 3x fewer errors than whisper-small and 40x "
                   "faster; numbers come out as words",
                   [("model.onnx", 116700660, "ec66d191f1eee10a1cc4b58ce5d2d328e160193975e118139e4600102550255b"),
                    ("tokens.txt", 12236, "8e192963f6e666dfa5721e5cbd4710bc1ef592460a45f08cefc94b2db16a6954")]),
}

KIND_OF_FILE = {"model.onnx": "model", "tokens.txt": "tokens"}


def get_json(url):
    req = urllib.request.Request(url, headers={"User-Agent": "bia-catalog", "Accept": "application/vnd.github+json"})
    tok = os.environ.get("GITHUB_TOKEN")
    if tok:
        req.add_header("Authorization", f"Bearer {tok}")
    with urllib.request.urlopen(req) as r:
        return json.load(r)


def assets(tag):
    return {a["name"]: a for a in get_json(API + tag)["assets"]}


class Hasher:
    def __init__(self, cache):
        self.cache = cache
        os.makedirs(cache, exist_ok=True)
        self.path = os.path.join(cache, "hashes.json")
        self.known = json.load(open(self.path)) if os.path.exists(self.path) else {}

    def sha256(self, asset):
        d = asset.get("digest") or ""
        if d.startswith("sha256:"):
            return d[7:]
        url = asset["browser_download_url"]
        if url in self.known and self.known[url]["size"] == asset["size"]:
            return self.known[url]["sha256"]
        print(f"  hashing {asset['name']} ({asset['size'] // 1_000_000} MB)", file=sys.stderr)
        h = hashlib.sha256()
        req = urllib.request.Request(url, headers={"User-Agent": "bia-catalog"})
        n = 0
        with urllib.request.urlopen(req) as r:
            while True:
                b = r.read(1 << 20)
                if not b:
                    break
                h.update(b)
                n += len(b)
        if n != asset["size"]:
            raise SystemExit(f"{url}: got {n} bytes, expected {asset['size']}")
        self.known[url] = {"size": n, "sha256": h.hexdigest()}
        json.dump(self.known, open(self.path, "w"), indent=1)
        return h.hexdigest()


def file_entry(h, a):
    return {"url": a["browser_download_url"], "size": a["size"], "sha256": h.sha256(a)}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default="source/flash/MCPs/lang/catalog.json")
    ap.add_argument("--cache", default=os.path.expanduser("~/.cache/bia-speech-catalog"))
    args = ap.parse_args()
    h = Hasher(args.cache)
    tts, asr = assets("tts-models"), assets("asr-models")
    enh, spk = assets("speech-enhancement-models"), assets("speaker-recongition-models")

    voices, by_lang = {}, {}
    for name, a in sorted(tts.items()):
        m = re.fullmatch(r"vits-piper-(([a-z]{2,3})_([A-Z]{2})-(.+)-(x_low|low|medium|high))-int8\.tar\.bz2", name)
        if not m:
            continue
        full, lang, region, speaker, quality = m.groups()
        vid = f"piper-{full}"
        if vid in BROKEN:
            continue
        voices[vid] = {
            "kind": "vits", "langs": [lang], "locale": f"{lang}_{region}",
            "speaker": speaker, "quality": quality, **file_entry(h, a),
        }
        by_lang.setdefault(lang, []).append(vid)

    for vid, (file, lang, speaker, quality, note) in EXTRA_VOICES.items():
        a = tts.get(file)
        if not a:
            continue
        voices[vid] = {"kind": "vits", "langs": [lang], "locale": "", "speaker": speaker,
                       "quality": quality, "note": note, **file_entry(h, a)}
        by_lang.setdefault(lang, []).append(vid)

    # Gradium Phonon: streaming voices, separate files on Hugging Face pinned to a commit
    for vid, v in PHONON_VOICES.items():
        voices[vid] = v
        for l in v["langs"]:
            by_lang.setdefault(l, []).insert(0, vid)

    kokoro = tts.get("kokoro-int8-multi-lang-v1_0.tar.bz2")
    if kokoro and kokoro.get("digest"):
        voices["kokoro-multi-v1_0"] = {
            "kind": "kokoro", "langs": ["en", "zh"], "locale": "", "speaker": "53 voices (sid)",
            "quality": "high", "note": "one speaker across English and Chinese; slower than Piper",
            **file_entry(h, kokoro),
        }
        for l in ("en", "zh"):
            by_lang.setdefault(l, []).append("kokoro-multi-v1_0")

    def default_voice(lang, ids):
        pref = PREFERRED_VOICE.get(lang)
        if pref in ids:
            # the same speaker in low quality when there is one
            low = pref.rsplit("-", 1)[0] + "-low"
            return low if low in ids else pref
        piper = [v for v in ids if v.startswith("piper-") and not any(n in v for n in NOVELTY)]
        piper = piper or [v for v in ids if voices[v]["kind"] == "vits"]
        if not piper:
            return ids[0]
        loc = PREFERRED_LOCALE.get(lang)
        piper.sort(key=lambda v: (voices[v]["locale"] != loc, QUALITY_RANK[voices[v]["quality"]], v))
        return piper[0] if piper else ids[0]

    languages = {}
    for code in sorted(set(WHISPER) | set(by_lang)):
        ids = sorted(by_lang.get(code, []))
        languages[code] = {
            "name": WHISPER.get(code) or EXTRA_NAMES.get(code, code),
            "hear": code in WHISPER,
            "voices": ids,
            "default_voice": default_voice(code, ids) if ids else "",
        }

    asr_models = {}
    for mid, (file, size, note) in WHISPER_ASR.items():
        a = asr[file]
        asr_models[mid] = {"kind": "whisper", "langs": [], "size_name": size, "note": note, **file_entry(h, a)}
    for mid, (file, size, langs, note) in TRANSDUCER_ASR.items():
        asr_models[mid] = {"kind": "nemo_transducer", "langs": langs, "size_name": size, "note": note, **file_entry(h, asr[file])}
    for mid, (url, n, sha, langs, size, note) in MOONSHINE_ASR.items():
        asr_models[mid] = {"kind": "moonshine", "langs": langs, "size_name": size, "note": note,
                           "url": url, "size": n, "sha256": sha}
    for mid, (file, size, langs, note) in KROKO_ASR.items():
        asr_models[mid] = {"kind": "online_transducer", "langs": langs, "size_name": size, "note": note, **file_entry(h, asr[file])}
    for mid, (repo, rev, langs, size, note, files) in CTC_ASR.items():
        asr_models[mid] = {
            "kind": "nemo_ctc", "langs": langs, "size_name": size, "note": note, "url": "", "size": 0, "sha256": "",
            "files": [{"kind": KIND_OF_FILE[name], "url": f"https://huggingface.co/{repo}/resolve/{rev}/{name}",
                       "size": n, "sha256": sha, "note": ""} for name, n, sha in files],
        }

    extras = {
        "silero-vad": {"kind": "vad", **file_entry(h, asr["silero_vad.onnx"])},
        "gtcrn": {"kind": "denoiser", **file_entry(h, enh["gtcrn_simple.onnx"])},
        "speaker-campplus": {
            "kind": "speaker", "note": "speaker check (opt-in)",
            **file_entry(h, spk["wespeaker_en_voxceleb_CAM++.onnx"]),
        },
    }

    extras.update(PHONON_SPEAKERS)
    for vid, v in voices.items():
        g = GENDERS.get(vid) or (v.get("speaker") if v.get("speaker") in ("male", "female") else "")
        if g:
            v["gender"] = g

    out = {
        "version": 1,
        "source": f"https://github.com/{REPO}/releases",
        "languages": languages,
        "voices": voices,
        "asr": asr_models,
        "extras": extras,
    }
    os.makedirs(os.path.dirname(args.out), exist_ok=True)
    with open(args.out, "w") as f:
        json.dump(out, f, indent=1, ensure_ascii=False, sort_keys=True)
        f.write("\n")
    spoken = sum(1 for l in languages.values() if l["voices"])
    print(f"{args.out}: {len(languages)} languages ({spoken} spoken), {len(voices)} voices, {len(asr_models)} asr models")


if __name__ == "__main__":
    main()
