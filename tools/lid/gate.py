"""Simulated calls through bia's call rule (pipeline::call_lang + LangState::evidence/discover):
how often a call in a learned language asks "should I switch?" (false), and how soon a call
in a language bia has not learned asks it (right)."""
import json, os, sys, numpy as np, onnxruntime as ort
src = open("src/bench.py").read(); exec(src[:src.index("# --- HF whisper")].replace("data = sys.argv[1]; tiny_dir = sys.argv[2]", "data='data'; tiny_dir='tiny'"))
labels = open("onnx/labels.txt").read().split(); labels[labels.index("iw")] = "he"
sess = ort.InferenceSession("onnx/lid.q8.onnx", providers=["CPUExecutionProvider"])
cache = "data/gate.json"
if os.path.exists(cache): U = json.load(open(cache))
else:
    U = []
    for c in clips:
        for v, x in variants(c).items():
            if v not in ("1.5s", "3.0s", "full"): continue
            p = np.exp(sess.run(None, {"wav": x[None]})[0][0])
            U.append({"lang": c["lang"], "v": v, "secs": len(x) / 16000, "w": list(sherpa_tiny(x))[0], "sb": dict(zip(labels, map(float, p)))})
    json.dump(U, open(cache, "w"))
SHARE = 0.8
def call_lang(known, cur, w, sb):
    best = max(known, key=lambda l: sb.get(l, 0))
    if w and w not in known and w in sb and sb[w] > sb[best]: return w
    if best != cur and sb[best] < SHARE * (sb[best] + sb[cur]): return cur
    return best
def run_call(utts, known, cur):
    win = []
    for i, u in enumerate(utts):
        d = min(u["secs"], 20); l = call_lang(known, cur, u["w"], u["sb"])
        if d >= 1.0: win = (win + [(l, d)])[-8:]
        for c in {x for x, _ in win if x not in known}:
            n = sum(1 for x, _ in win if x == c); s = sum(t for x, t in win if x == c); tot = sum(t for _, t in win)
            if n >= 3 and s >= 6.0 and s >= 0.6 * tot: return c, i + 1
        if l in known: cur = l
    return None, None
rng = np.random.default_rng(0)
for v in ("1.5s", "3.0s", "full"):
    by = {}
    for u in U:
        if u["v"] == v: by.setdefault(u["lang"], []).append(u)
    print(f"\n== utterances {v}, 10 per call, 500 calls per row")
    for L in sorted(by):
        # learned: L and en (en: en+ru) — a false question
        known = [L, "ru" if L == "en" else "en"]
        fa = {}
        for _ in range(500):
            c, _ = run_call([by[L][i] for i in rng.integers(0, len(by[L]), 10)], known, L)
            if c: fa[c] = fa.get(c, 0) + 1
        # not learned: bia knows en+ru (ru+en for... ) caller speaks L
        res = "-"
        if L not in ("en", "ru"):
            hit = wrong = 0; when = []
            for _ in range(500):
                c, i = run_call([by[L][j] for j in rng.integers(0, len(by[L]), 10)], ["en", "ru"], "en")
                if c == L: hit += 1; when.append(i)
                elif c: wrong += 1
            res = f"asked about {L}: {hit/5:.0f}% (after ~{np.median(when) if when else 0:.0f} phrases), about another language {wrong/5:.0f}%"
        print(f"{L}: known call wrongly asks {sum(fa.values())/5:.1f}% {dict(sorted(fa.items(), key=lambda x:-x[1])[:3])} | new: {res}")

print("\n== today's rule (whisper-tiny alone), utterances 1.5s / full: known calls that wrongly learn a language")
def call_lang(known, cur, w, sb): return w or cur
for v in ("1.5s", "full"):
    by = {}
    for u in U:
        if u["v"] == v: by.setdefault(u["lang"], []).append(u)
    out = []
    for L in sorted(by):
        known = [L, "ru" if L == "en" else "en"]; fa = {}
        for _ in range(500):
            c, _ = run_call([by[L][i] for i in rng.integers(0, len(by[L]), 10)], known, L)
            if c: fa[c] = fa.get(c, 0) + 1
        out.append(f"{L} {sum(fa.values())/5:.0f}% {dict(sorted(fa.items(), key=lambda x:-x[1])[:2])}")
    print(v, " | ".join(out))
