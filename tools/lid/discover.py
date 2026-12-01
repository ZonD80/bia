"""Open-set discovery with SpeechBrain: per-utterance confidence and 3-in-a-row evidence."""
import json, os, sys, itertools
import numpy as np, torch
sys.argv = [sys.argv[0], "data", "tiny"]
src = open("src/bench.py").read()
src = src[:src.index("MODELS = {")]  # load helpers + models only
src = src.replace('W = {}\nfor name in ("tiny", "base"):', 'W = {}\nfor name in ():')
src = src.replace("slid = sherpa_onnx", "slid = None and sherpa_onnx")
exec(src)
rows = []
for c in clips:
    for v, x in variants(c).items():
        pr = speechbrain(x); top = max(pr, key=pr.get)
        rows.append((c["lang"], v, top, float(pr[top]), c["wav"]))
json.dump(rows, open("data/sb-open.json", "w"))
rng = np.random.default_rng(0)
for v in ("1.0s", "1.5s", "3.0s", "full"):
    R = [r for r in rows if r[1] == v]
    print(f"\n== {v}  (n={len(R)})")
    for p in (0.5, 0.7, 0.8, 0.9, 0.95):
        sure = [r for r in R if r[3] >= p]
        right = sum(r[2] == r[0] for r in sure)
        wrong = len(sure) - right
        # 3 utterances of one speaker: a wrong language reported only if all 3 agree on it at >= p
        by = {}
        for r in R: by.setdefault(r[0], []).append(r)
        fa = hit = trials = 0
        for L, rs in by.items():
            for _ in range(300):
                pick = [rs[i] for i in rng.choice(len(rs), 3, replace=False)]
                trials += 1
                if all(q[3] >= p for q in pick) and len({q[2] for q in pick}) == 1:
                    if pick[0][2] == L: hit += 1
                    else: fa += 1
        print(f"p>={p:.2f}: confident {len(sure)/len(R):4.0%} of utterances, of those wrong {wrong/max(1,len(sure)):4.0%} | 3 in a row: found {hit/trials:4.0%}, false new language {fa/trials:5.1%}")
