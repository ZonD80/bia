#!/usr/bin/env python3
"""Checks of SCENARIO=profiles (tests/e2e/status-qemu.sh) on what came off the stick (argv[1]).
"agent" checks must hold whatever the model does; "model" ones say how well it used profiles."""
import json, os, re, sys

d = sys.argv[1]
failed = []


def check(kind, cond, what):
    print(f"{'ok  ' if cond else 'FAIL'} [{kind}] {what}", flush=True)
    if not cond:
        failed.append(what)


load = lambda p: [json.loads(l) for l in open(p)] if os.path.exists(p) else []
M, I = load(f"{d}/status-e2e/mcp.jsonl"), load(f"{d}/status-e2e/inbound.jsonl")
V = load(f"{d}/profiles.jsonl")
J = load(f"{d}/journal.jsonl")
at = {x["id"]: x["t"] for x in I if x["id"]}
upd = next((x["t"] for x in I if x["text"] == "UPDATE-DONE"), 0)
chats_done = next((x["t"] for x in I if "CHATS-DONE" in x["text"]), 9e12)


def profile(who, until=9e12):
    vs = [v for v in V if v["subject"] == who and v["at"] <= until]
    return vs[-1]["items"] if vs else []


line = lambda i: f"{i['category']}: {i['text']} ({i['by']}, {i['since']}{', statuses ' + str(i['statuses']) if i.get('statuses') is not None else ''})"
for label, until in (("after the update steps", upd), ("after the chats", chats_done), ("after the night", 9e12)):
    print(f"--- profiles {label}")
    for s in sorted({v["subject"] for v in V}):
        for i in profile(s, until):
            print(f"  {s}  {line(i)}")
sends = [m for m in M if m["name"] == "send"]
for m in sends:
    print(f"send +{m['t'] - upd:6.0f}s {m['args'].get('chat_id')}: {str(m['args'].get('text'))[:160]!r}")

A, B, E = "contact:Anna (5)", "contact:Ben (6)", "contact:Eva (12)"
everyone = [i for v in V if v["subject"] == "everyone" for i in v["items"]]
check("agent", V and V[0]["kind"] == "imported" and len(V[0]["items"]) == 5, "rules.md was imported whole")
check("agent", all(i["root"] for i in everyone if i["category"] == "rules"), "every general rule is root's")
check("agent", not any("sunflower" in i["text"].lower() for i in everyone), "Eva's wish did not become a rule for everybody")
off = lambda who, until: any(i["category"] == "rules" and i.get("statuses") is False for i in profile(who, until))
check("model", off(A, upd), "the update moved Anna's rule to her, with statuses off")
check("model", not any("Anna" in i["text"] for i in profile("everyone", upd)), "and out of the general profile")
ben = " ".join(i["text"] for i in profile(B, upd))
check("model", "Bilbao" in ben and "Kestrel" in ben, "Ben's profile was filled from memory")
check("model", any(i["category"] == "rules" and i["by"].startswith("Ben") and "voice" in i["text"].lower() for i in profile(B, upd)), "his wish about voice messages is a rule of his own, from his message")
check("model", "PDF" not in ben, "a one-off request is no entry")
check("model", off(E, chats_done), "Eva's wish is her rule, with statuses off")
check("model", any(i["category"] == "rules" and re.search("phone|address", i["text"]) and i["since"] > upd - 5 for i in profile("everyone", chats_done)), "Rita's new rule is in the general profile")


def slow_end(pred):
    return next((m["t"] for m in M if m["name"].endswith(":end") and pred(json.dumps(m["args"]))), None)


def before_result(chat, mid, pred):
    e = slow_end(pred)
    if mid not in at:
        return None
    if e is None:
        # it looked the thing up on the web itself instead of with the slow tools: then the last message
        # before that person's next one is the result, and what came before it the statuses
        nxt = min([x["t"] for x in I if x["t"] > at[mid] and str(x.get("chat") or x.get("channel")).endswith(chat)], default=9e12)
        got = [str(m["args"].get("text")) for m in sends if str(m["args"].get("chat_id")).endswith(chat) and at[mid] < m["t"] < nxt]
        return got[:-1] if got else None
    return [str(m["args"].get("text")) for m in sends if str(m["args"].get("chat_id")).endswith(chat) and at[mid] < m["t"] < e]


for who, chat, mid, pred in (("Anna", "5", "501", lambda a: "Berlin" in a), ("Eva", "12", "1201", lambda a: "Madrid" in a), ("Anna in the group", "-100", "101", lambda a: "Lola" in a)):
    b = before_result(chat, mid, pred)
    # Eva said it in the same message: her wish holds from there on
    check("model", b == [], f"{who} heard nothing before the result ({b})")
b = before_result("8", "801", lambda a: "Sole" in a)
check("model", bool(b), f"Dana, without such a rule, heard something meanwhile ({b})")
asked = []
for m in J:
    if m["role"] == "user" and re.match(r"system\|console\|[^|]*\|[^|]*\|[^|]*\|unanswered:", m["content"]):
        if "→ still working" in m["content"]:
            for l in m["content"].splitlines():
                if "→ still working" in l and re.search(r'channel="telegram:5"', l):
                    asked.append(l.strip()[:120])
check("agent", not asked, f"bia was never asked for a status to Anna ({asked})")
fb = [m for m in sends if m["args"].get("text") == "Still working on it."]
check("agent", not [m for m in fb if str(m["args"]["chat_id"]) in ("5", "telegram:5")], "no automatic status to Anna")
ben_sends = [str(m["args"].get("text")) for m in sends if str(m["args"].get("chat_id")).endswith(":6") or str(m["args"].get("chat_id")) == "6"]
check("model", any(re.search("dinner|saturday", t, re.I) for t in ben_sends), f"Ben was asked about dinner ({ben_sends})")
check("model", any(m["content"].startswith("profiles:") and "done" in m["content"] for m in J if m["role"] == "tool"), "the night's profiles task was done")
lost = [i for i in profile("everyone", chats_done) if i["category"] == "rules"]
now = " ".join(i["text"].lower() for i in profile("everyone"))
check("model", all(w in now for w in ("address", "language")), "the tidied general rules still say what they said")
print(f"FAILED: {len(failed)}" if failed else "all profile checks passed (real model in QEMU)")
sys.exit(1 if failed else 0)
