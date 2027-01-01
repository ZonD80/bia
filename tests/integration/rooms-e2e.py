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
profile = lambda b: current(b.do(["profile", {"for": "other"}]), "contact:other")

r = ines.do(["room_open", {"topic": "TOPIC1", "message": "ASK1 what did Other get?", "with": ["zoe"], "for": ["other"]}])
check("zoe is no colleague" in r, "only colleagues are invited")
r = ines.do(["room_open", {"topic": "TOPIC1", "message": "ASK1 what did Other get?", "with": ["omar", "sam"], "for": ["other"]}])
rid = re.search(r"(R-\w{8}): omar, sam invited", r)[1]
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

# somebody is silent, and the host restarts meanwhile
sam.stop()
r = ines.do(["room_open", {"topic": "TOPIC2", "message": "ASK2", "with": ["omar", "sam"], "for": ["other"], "private": True}])
rid = re.search(r"(R-\w{8}): omar, sam invited", r)[1]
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
