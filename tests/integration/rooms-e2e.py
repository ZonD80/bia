#!/usr/bin/env python3
"""Rooms, end to end: ines hosts a talk with omar and sam, zed is a colleague who was not invited.
Checked: nobody is in before they confirmed; each hears the others once a round; a result all
stand by becomes a shared entry they have accepted; zed gets that and not a word of the talk; who
is silent does not hold it up, and the host's model decides, also after a restart; a private result
stays in the room. Forged and foreign frames: the unit tests of rooms.rs.

  cargo build -p bia-agent -p bia-mcp-web
  python3 -I tests/integration/rooms-e2e.py <dir with bia-agent and bia-mcp-web>
"""
import json, os, re, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

here = os.path.dirname(os.path.abspath(__file__))
exec(open(os.path.join(here, "known.py")).read())
bins = sys.argv[1]
work = tempfile.mkdtemp(prefix="bia-rooms-e2e-")
PORTS = {"ines": 8461, "omar": 8462, "sam": 8463, "zed": 8464}
STRANGERS = set()
exec(open(os.path.join(here, "team.py")).read())

ines, omar, sam, zed = team = [Bia(n) for n in PORTS]
up(team, ((ines, omar), (ines, sam), (omar, sam), (ines, zed)))
mates = {ines: ["omar", "sam", "zed"], omar: ["ines", "sam"], sam: ["ines", "omar"], zed: ["ines"]}
threads = [threading.Thread(target=b.do, args=(["colleagues_set", {"add": m, "message_id": "$ID"}],)) for b, m in mates.items()]
[t.start() for t in threads], [t.join() for t in threads]

got = lambda b, text: any(text in q["full"] for q in b.reqs)
gets = lambda b, text, secs=40: wait(lambda: got(b, text), secs)
files = lambda b: "".join(open(os.path.join(d, f), errors="replace").read() for d, _, fs in os.walk(os.path.join(b.vol, "files")) for f in fs)
def opened(r):
    m = re.search(r"(R-\w{8}): omar, sam invited", r)
    if not m:
        raise SystemExit(f"FAIL no room: {r[-1500:]}")
    return m[1]


profile = lambda b: current(b.do(["profile", {"for": "other"}]), "contact:other")

r = ines.do(["room_open", {"topic": "TOPIC1", "message": "ASK1 what did Other get?", "with": ["zoe"], "for": ["other"]}])
check("zoe is no colleague" in r, "only colleagues are invited")
r = ines.do(["room_open", {"topic": "TOPIC1", "message": "ASK1 what did Other get?", "with": ["omar", "sam"], "for": ["other"]}])
rid = opened(r)
check(gets(omar, f"[room {rid}] ines invites you") and gets(sam, "with omar"), "both are invited, and hear who else is")
check("is not open yet" in omar.do(["room_say", {"id": rid, "message": "early"}]), "nobody speaks before confirming")
omar.do(["room_join", {"id": rid, "message": "SAID1 two hours"}])
check("no answer yet from sam" in ines.do(["room_next", {"id": rid, "message": "x"}]), "it does not open before sam has answered")
sam.do(["room_join", {"id": rid}])
check(gets(sam, "round 1, in it: ines, omar, sam"), "then it opens, and sam is asked")
check(not got(omar, "round 1"), "omar is not: his words went with his confirmation")
sam.do(["room_say", {"id": rid, "message": "SAID2 none"}])
check(gets(ines, "the answers of round 1") and got(ines, "- omar: SAID1") and got(ines, "- sam: SAID2"), "ines gets both in one message")
check("no room" in zed.do(["room_join", {"id": rid}]), "zed cannot join, even with the number")
ines.do(["room_next", {"id": rid, "result": "RES1 two hours"}])
check(gets(omar, "- sam: SAID2") and gets(omar, "Proposed result: RES1") and gets(sam, "- omar: SAID1"), "each reads what the other said")
omar.do(["room_say", {"id": rid, "agree": True}])
sam.do(["room_say", {"id": rid, "agree": False, "message": "WRONG1 only in May"}])
check(gets(ines, "sam: DOES NOT AGREE: WRONG1"), "a no does not end it")
ines.do(["room_next", {"id": rid, "result": "RES2 two hours, only in May"}])
check(gets(sam, "Proposed result: RES2") and gets(omar, "Proposed result: RES2"), "the next text goes round")
for b in (omar, sam):
    b.do(["room_say", {"id": rid, "agree": True}])
check(gets(ines, f"[room {rid}] agreed by ines, omar, sam: RES2"), "all agree, and it closes")
check(all("Closed: " in b.do(["rooms", {"id": rid}]) for b in (ines, omar, sam)), "for everybody")
settled = lambda b, p: re.search(r"- s-\w+[^\n]*: .*RES2", p) and "RES1" not in p and not re.search(r"\(new\)[^\n]*RES2", p)
check(wait(lambda: all(settled(b, profile(b)) for b in (omar, sam)), 40), "the result is in the profile, already accepted")
check(gets(zed, "zzz", 0) or wait(lambda: "RES2" in files(zed), 40), "zed gets the result")
check(re.search(r"\(new\)[^\n]*RES2", profile(zed)), "to accept it or not")
check(not any(w in files(zed) for w in ("TOPIC1", "ASK1", "SAID1", "SAID2", "WRONG1", "RES1")), "and not a word of the talk")

# an opinion from outside between two rounds, then a person who joins, on a page with a link that works once
import http.cookiejar, ssl, urllib.error, urllib.request
ctx = ssl._create_unverified_context()


class Browser:
    def __init__(self):
        self.o = urllib.request.build_opener(urllib.request.HTTPSHandler(context=ctx), urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

    def __call__(self, url, body=None):
        try:
            r = self.o.open(urllib.request.Request(url, None if body is None else json.dumps(body).encode()), timeout=10)
            s = r.read().decode()
            return r.status, json.loads(s) if s.startswith("{") else s
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode()


def address(text):
    m = re.search(r"https://[^/\s]+(/r/\w{16})", text)
    return f"https://127.0.0.1:{PORTS['ines']}{m[1]}" if m else ""


r = ines.do(["room_open", {"topic": "TOPIC3", "message": "ASK3", "with": ["omar", "sam"], "for": ["other"]}])
rid = opened(r)
guest = {"id": rid, "who": "zed", "summary": "SUM3 we differ about May", "question": "QUE3?"}
check("only between two rounds" in ines.do(["room_invite", guest]), "nobody is asked from outside before the first round is over")
gets(omar, "TOPIC3"), gets(sam, "TOPIC3")
omar.do(["room_join", {"id": rid, "message": "SAID5"}])
sam.do(["room_join", {"id": rid, "message": "SAID6"}])
check(gets(ines, "- sam: SAID6"), "the first round is over")
ines.do(["room_invite", guest])
check(gets(zed, "ask for your opinion; you do not join. ines says: SUM3 we differ about May Question: QUE3?"), "zed is asked")
zed.do(["room_say", {"id": rid, "message": "OPIN1 May"}])
check(gets(ines, "the opinion you asked zed for: OPIN1 May"), "and answers once")
check(not any(w in files(zed) for w in ("SAID5", "SAID6", "ASK3")), "without hearing what was said")
r = ines.do(["room_invite", {**guest, "who": "Piet"}])
check("is no bia you have a link with" in r, "a person is named as one")
r = ines.do(["room_invite", {**guest, "who": "Piet", "person": True}])
url = address(r)
check("the link for Piet" in r and url, f"a person gets a link: {r[-400:]!r}")
b, other = Browser(), Browser()
code, page = b(url)
check(code == 200 and "<html" in page, "the page opens")
code, v = other(url + "/view")
check(code == 200 and v.get("new") and "SUM3" not in json.dumps(v), "before the button it says only who asks")
check(b(url + "/open", {})[0] == 200 and other(url + "/open", {})[0] == 403 and other(url + "/view")[0] == 403, "the link works once, for one browser")
code, v = b(url + "/view")
check(v["summary"].startswith("SUM3") and v["question"] == "QUE3?" and "SAID5" not in json.dumps(v) and "OPIN1" not in json.dumps(v), "Piet sees the summary and the question, nothing else")
check(b(url + "/say", {"n": 1, "text": "OPIN2 April"})[0] == 200, "he answers")
check(gets(ines, "the opinion you asked Piet for (from whoever had the link; it proves nobody's name): OPIN2 April"), "and ines hears it")
# an agent with bia-bridge, without a certificate, gets in with the same kind of link
bridge = lambda *a, agent="helper": subprocess.run([os.path.join(bins, "bia-bridge"), "--agent", agent, "room", *a], env=dict(os.environ, BIA_BRIDGE_HOME=os.path.join(work, "bridge")), capture_output=True, text=True, timeout=60)
link = address(ines.do(["room_invite", {**guest, "who": "Helper", "person": True}]))
x = bridge(link)
check("ines asks: QUE3?" in x.stdout and "SUM3" in x.stdout and "SAID5" not in x.stdout, f"bia-bridge shows the room: {x.stdout + x.stderr!r}")
check("already opened by somebody else" in bridge(link, agent="thief").stderr, "another agent cannot take the link")
x = bridge(link, "OPIN3", "perhaps", "June")
check("nothing more to answer" in x.stdout and gets(ines, "the opinion you asked Helper for (from whoever had the link; it proves nobody's name): OPIN3 perhaps June"), f"its answer arrives: {x.stdout + x.stderr!r}")
ines.do(["room_invite", {"id": rid, "who": "Mara", "person": True, "member": True, "summary": "SUM4", "question": "she decides it"}])
check(gets(omar, "- zed, whom you do not know (asked from outside): OPIN1 May") or got(omar, "(asked from outside): OPIN1 May"), "the others get both opinions with the next words")
check(got(omar, "- Piet (asked from outside, by a link, as ines passes it on): OPIN2 April"), "each with where it comes from")
check(got(omar, "May Mara join for good?") and "/r/" not in ines.reqs[-1]["new"], "and are asked before anybody joins")
omar.do(["room_say", {"id": rid, "agree": True}])
gets(sam, "May Mara join for good?")
sam.do(["room_say", {"id": rid, "agree": True}])
check(gets(ines, "all agree that Mara joins") and gets(ines, "the link for Mara"), "with everybody's yes the link is there")
url = address(next(q["full"] for q in reversed(ines.reqs) if "the link for Mara" in q["full"]).split("the link for Mara")[-1])
m = Browser()
check(m(url + "/open", {})[0] == 200 and gets(ines, "Mara joined by the link"), "she comes in")
ines.do(["room_next", {"id": rid, "result": "RES4 May"}])
check(gets(omar, "Mara (by a link of ines)") and gets(sam, "Proposed result: RES4"), "the others accept the new list of who is in")
check(wait(lambda: (m(url + "/view")[1].get("ask") or {}).get("result") == "RES4 May", 20), "her page shows the proposal")
v = m(url + "/view")[1]
check("SAID5" not in json.dumps(v) and "OPIN1" not in json.dumps(v), "and not what was said before her")
for x in (omar, sam):
    x.do(["room_say", {"id": rid, "agree": True}])
check(not got(ines, "ines, omar, sam, Mara: RES4"), "her yes counts too")
# the host restarts before she answers: her page is still there
ines.stop()
ines.start()
wait(lambda: ines.opened)
ines.do(["rooms", {}])
check(wait(lambda: m(url + "/say", {"n": v["ask"]["n"], "text": "", "agree": True})[0] == 200, 30), "she agrees")
check(gets(ines, f"[room {rid}] agreed by ines, omar, sam, Mara: RES4"), "and the room closes with her name")
check(wait(lambda: m(url + "/view")[1].get("closed") is True, 20) and "RES4" in m(url + "/view")[1]["outcome"], "her page says how it ended")
check(wait(lambda: all("RES4" in profile(x) for x in (omar, sam)), 40), "the result is shared")

# somebody is silent, and the host restarts meanwhile
sam.stop()
r = ines.do(["room_open", {"topic": "TOPIC2", "message": "ASK2", "with": ["omar", "sam"], "for": ["other"], "private": True}])
rid = opened(r)
check("about them" in profile(ines).split("TOPIC2")[0], "the open room stands in the profile")
gets(omar, "TOPIC2")
omar.do(["room_join", {"id": rid, "message": "SAID3"}])
ines.stop()
path = os.path.join(ines.state, "rooms.json")
rooms = json.load(open(path))
rooms[-1]["due"] = 1
json.dump(rooms, open(path, "w"))
ines.start()
check(gets(ines, f"[room {rid}]") and gets(ines, "no confirmation from sam. Confirmed: omar"), "ines is told who is silent")
check("asked sam again" in ines.do(["room_wait", {"id": rid, "minutes": 9}]), "she can wait")
r = ines.do(["room_next", {"id": rid, "pass": ["sam"]}])
check("is open: ines, omar" in r, "or go on without sam")
check(gets(ines, "- omar: SAID3"), "the talk goes on")
ines.do(["room_next", {"id": rid, "result": "RES3"}])
gets(omar, "Proposed result: RES3")
omar.do(["room_say", {"id": rid, "agree": True}])
check(gets(ines, "agreed by ines, omar: RES3") and wait(lambda: "RES3" in profile(omar), 40), "those who are there agree")
sam.start()
gets(sam, "zzz", 5)
check(re.search(r"is closed|no room", sam.do(["room_join", {"id": rid, "message": "late"}])), "sam, back, cannot come in later")
check("RES3" not in files(sam) + files(zed), "a private result stays with those who were there")
check(not any('"op"' in m["msg"] for b in team for m in ENV.finditer(b.reqs[-1]["full"])), "the exchange itself never shows in a chat")
for b in team:
    b.stop()
if failed:
    for b in team:
        print(f"==== {b.name}\n" + open(b.log, errors="replace").read()[-3500:])
sys.exit(1 if failed else 0)
