import json, sys, numpy as np, onnxruntime as ort
src = open("src/bench.py").read(); exec(src[:src.index("# --- sherpa")].replace("data = sys.argv[1]; tiny_dir = sys.argv[2]", "data = 'data'"))
labels = open("onnx/labels.txt").read().split()
OTHER = {"en": "ru"}
for name in sys.argv[1:]:
    s = ort.InferenceSession(f"onnx/{name}", providers=["CPUExecutionProvider"]); res = {}
    for c in clips:
        L = c["lang"]; pair = [L, OTHER.get(L, "en")]
        for v, x in variants(c).items():
            p = s.run(None, {"wav": x[None].astype(np.float32)})[0][0]; d = dict(zip(labels, p))
            r = res.setdefault(v, [0, 0, 0, 0]); r[0] += labels[p.argmax()] == L; r[1] += max(LANGS, key=d.get) == L; r[2] += max(pair, key=d.get) == L; r[3] += 1
    print(name, "  ".join(f"{v}: open {a/n:.0%} 8 {b/n:.0%} pair {c/n:.0%}" for v, (a, b, c, n) in sorted(res.items())))
