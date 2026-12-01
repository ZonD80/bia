"""Fetch test clips: MInDS-14 (real 8 kHz phone calls, CC-BY-4.0) + Common Voice fa (wideband)."""
import json, os, subprocess, sys, urllib.request, time
cache = sys.argv[1]; n = int(sys.argv[2])
os.makedirs(cache, exist_ok=True)
sets = [("en", "PolyAI/minds14", "en-US", "train"), ("en", "PolyAI/minds14", "en-GB", "train"),
        ("ru", "PolyAI/minds14", "ru-RU", "train"), ("es", "PolyAI/minds14", "es-ES", "train"),
        ("de", "PolyAI/minds14", "de-DE", "train"), ("fr", "PolyAI/minds14", "fr-FR", "train"),
        ("pl", "PolyAI/minds14", "pl-PL", "train"), ("zh", "PolyAI/minds14", "zh-CN", "train"),
        ("fa", "hezarai/common-voice-13-fa", "default", "test")]
out = []
for lang, ds, cfg, split in sets:
    k = n // 2 if lang == "en" else n
    url = f"https://datasets-server.huggingface.co/rows?dataset={ds}&config={cfg}&split={split}&offset=0&length={k}"
    for attempt in range(3):
        try:
            rows = json.load(urllib.request.urlopen(url, timeout=60))["rows"]; break
        except Exception as e:
            print("retry", cfg, e); time.sleep(5)
    for i, r in enumerate(rows):
        a = r["row"]["audio"]; src = (a[0] if isinstance(a, list) else a)["src"]
        raw = os.path.join(cache, f"{cfg}-{i:02d}.src"); wav = os.path.join(cache, f"{cfg}-{i:02d}.wav")
        if not os.path.exists(wav):
            urllib.request.urlretrieve(src, raw)
            subprocess.run(["ffmpeg", "-loglevel", "error", "-y", "-i", raw, "-ar", "16000", "-ac", "1", wav], check=True)
            os.remove(raw)
        out.append({"wav": wav, "lang": lang, "set": cfg, "phone": ds.startswith("PolyAI")})
    print(cfg, len(rows))
json.dump(out, open(os.path.join(cache, "clips.json"), "w"), indent=1)
