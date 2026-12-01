"""Share of phrases transcribed in the right language in calls where bia knows both
languages (the call starts in the caller's language), today's rule vs the new one."""
import json, numpy as np
U = json.load(open("data/gate.json")); rng = np.random.default_rng(0)
def new(known, cur, w, sb):
    best = max(known, key=lambda l: sb.get(l, 0))
    if w and w not in known and w in sb and sb[w] > sb[best]: return w
    if best != cur and sb[best] < 0.8 * (sb[best] + sb[cur]): return cur
    return best
def old(known, cur, w, sb): return w
def call(utts, known, cur, rule):
    pending = None; ok = 0
    for u in utts:
        l = rule(known, cur, u["w"], u["sb"]); d = u["secs"]
        if l in known:  # LangState::route for a learned language
            if l == cur: pending = None
            elif d >= 1.5 or pending == l: cur, pending = l, None
            else: pending = l
            used = cur
        else: used = l  # a language bia does not know: decoded as that (rough)
        ok += used == u["lang"]
    return ok / len(utts)
for v in ("1.5s", "3.0s", "full"):
    by = {}
    for u in U:
        if u["v"] == v: by.setdefault(u["lang"], []).append(u)
    row = []
    for L in sorted(by):
        known = [L, "ru" if L == "en" else "en"]
        r = [np.mean([call([by[L][i] for i in rng.integers(0, len(by[L]), 10)], known, L, f) for _ in range(300)]) for f in (old, new)]
        row.append(f"{L} {r[0]:.0%}→{r[1]:.0%}")
    print(v, " | ".join(row))
