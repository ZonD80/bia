#!/usr/bin/env python3
"""Profiles end to end: the real bia-agent (dev mode) with a scripted model and a fake telegram
MCP, no real accounts. About a minute.

- files/notes/rules.md is imported once into the general profile, which is in the context before
  the first message;
- Anna writes for the first time: a contact is made for her. She wants no statuses: the model
  saves it as her rule, and may not make it one for everyone;
- a job of hers longer than the first reminder: nobody asks for a status, nothing is sent to her
  but the result, and the job result says so;
- root adds a general rule: the answer lists Anna's profile to check against it;
- the model writes to Carl first: the message is held once with his profile, then goes out.

  cargo build -p bia-agent
  python3 -I tests/integration/profiles-e2e.py <dir with bia-agent>
"""
import json, os, re, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


bins = sys.argv[1]
SLOW = 35  # past the first reminder (20 s)

def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what, flush=True)
    if not cond:
        check.failed = True
check.failed = False

vol = tempfile.mkdtemp(prefix="bia-profiles-e2e-")
state = os.path.join(vol, "files", "state")
notes = os.path.join(vol, "files", "notes")
os.makedirs(state)
os.makedirs(notes)
work = tempfile.mkdtemp(prefix="bia-profiles-e2e-work-")
mcplog = os.path.join(work, "mcp.jsonl")
open(os.path.join(notes, "rules.md"), "w").write("# Style\n- OLDRULE be brief\n")
json.dump({"contacts": [
    {"id": "boss", "name": "Boss", "trust": "root", "channels": ["telegram:1"]},
    {"id": "carl", "name": "Carl", "trust": "normal", "channels": ["telegram:9"], "notes": "OLDNOTE likes tea"}]},
    open(os.path.join(state, "addressbook.json"), "w"))

ENV = re.compile(r"^(?P<who>[^|\n]+)\|(?P<ch>[^|\n]+)\|[^|\n]*\|[^|\n]*\|(?P<id>[^|\n]*)\|(?P<msg>.*)$", re.M)
st = {"enabled": 0, "ids": {}, "did": set(), "reqs": []}
lock = threading.Lock()

def content_of(m):
    c = m.get("content")
    return " ".join(b.get("text", "") for b in c if isinstance(b, dict)) if isinstance(c, list) else (c or "")

def tool(name, **args):
    return {"call": name, "arguments": args}

class LLM(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        msgs = body.get("messages", [])
        k = max([i for i, m in enumerate(msgs) if m.get("role") == "assistant"], default=-1)
        new = "\n".join(content_of(m) for m in msgs[k + 1:])
        full = "\n".join(content_of(m) for m in msgs)
        calls = []
        def once(key):
            if key in st["did"]:
                return False
            st["did"].add(key)
            return True
        with lock:
            st["reqs"].append({"t": time.time(), "new": new, "full": full})
            # an overwhelmed brain: it refuses the prompt as too big, once, with MSG-S unanswered
            overflow = "MSG-S" in full and "REFLECT. Do not" not in full and "overflow" not in st["did"]
            if overflow:
                st["did"].add("overflow")
                st["reqs"].pop()
                st["over"] = len(st["reqs"])
        if overflow:
            b = json.dumps({"error": {"message": "This model's maximum context length is 64000 tokens. However, you requested 70000 tokens."}}).encode()
            self.send_response(400)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(b)))
            self.end_headers()
            self.wfile.write(b)
            return
        with lock:
            for e in ENV.finditer(new):
                for m in ("MSG-A", "MSG-R"):
                    if m in e["msg"] and e["who"] != "system":
                        st["ids"][m] = e["id"]
            if "REFLECT. Do not call tools" in new:
                pass
            elif st["enabled"] == 0 and "booted" in full:
                st["enabled"] = 1
                calls.append({"path": "contacts", "enable": True})
            elif st["enabled"] == 1:
                st["enabled"] = 2
                calls.append({"path": "mcp/telegram", "enable": True})
            else:
                a, r = st["ids"].get("MSG-A"), st["ids"].get("MSG-R")
                if a and once("anna"):
                    rule = dict(category="rules", text="Send only the result", statuses="off", message_id=a)
                    calls += [tool("profile_set", **{"for": "everyone"}, **rule),
                              tool("profile_set", **{"for": "telegram:5"}, **rule),
                              tool("telegram_slow", secs=SLOW)]
                if "slow done" in new and once("result"):
                    calls.append(tool("say", identity="Anna", channel="telegram:5", message="RESULT", answered=[a]))
                if r and once("root"):
                    calls += [tool("profile_set", **{"for": "carl"}, category="facts", meaning="what is known", text="CARLFACT moved to Bilbao"),
                              tool("profile", **{"for": "carl"}),
                              tool("profile_set", **{"for": "everyone"}, category="rules", text="NEWRULE sign as Milo", message_id=r),
                              tool("say", identity="boss", channel="telegram:1", message="saved", answered=[r])]
                # what this context saw of Carl is gone with a reflection: write to him then
                elif "root" in st["did"] and once("reflect"):
                    calls.append(tool("memory_reflect"))
                elif "MSG-S" in new and once("carl"):
                    calls.append(tool("say", identity="carl", channel="telegram:9", message="hello Carl"))
                if "MSG-D" in full and once("dan"):
                    calls.append(tool("profile_set", **{"for": "Dan"}, category="rules", text="DANRULE only the result", message_id="703", statuses="off"))
                if "MSG-H" in full and once("group"):
                    rule = dict(category="rules")
                    calls += [tool("profile_set", **{"for": "telegram:-77"}, text="GROUPRULE only results here", statuses="off", message_id="701", **rule),
                              tool("profile_set", **{"for": "telegram:-77"}, text="Quiet at night", message_id="702", **rule),
                              tool("profile", **{"for": "group-telegram-77"}),
                              tool("contact_link", id="boss", channel="telegram:-77"),
                              tool("say", identity="Boss", channel="telegram:-77", message="ok", answered=["701", "702"])]
                if "not sent yet" in new and once("carl2"):
                    calls.append(tool("say", identity="carl", channel="telegram:9", message="hello Carl"))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        usage = {"prompt_tokens": len(full) // 4 + 2000, "completion_tokens": 5}
        # before its first message to anyone it writes who they are
        for c in [c for c in calls if c.get("call") == "say"]:
            ch = c["arguments"]["channel"]
            if ch != "telegram:9" and ch not in st.setdefault("about", set()):  # Carl has old notes
                st["about"].add(ch)
                calls.insert(calls.index(c), tool("profile_set", **{"for": ch, "category": "about", "text": "Someone of this test."}))
        if calls:
            evs = [{"choices": [{"delta": {"tool_calls": [{"index": j, "id": f"c{len(st['reqs'])}_{j}", "function": {"name": "discover", "arguments": json.dumps(c)}}]}, "finish_reason": None}]} for j, c in enumerate(calls)]
            evs.append({"choices": [{"delta": {}, "finish_reason": "tool_calls"}], "usage": usage})
        else:
            evs = [{"choices": [{"delta": {"content": "ok"}, "finish_reason": None}]},
                   {"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": usage}]
        for e in evs:
            self.wfile.write(f"data: {json.dumps(e)}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")

srv = ThreadingHTTPServer(("127.0.0.1", 0), LLM)
threading.Thread(target=srv.serve_forever, daemon=True).start()
port = srv.server_address[1]

FAKE = r'''#!/usr/bin/env python3
import json, os, sys, threading, time
LOG = open(os.environ["MCPLOG"], "a", buffering=1)
lock = threading.Lock()
def out(v):
    with lock:
        sys.stdout.write(json.dumps(v) + "\n"); sys.stdout.flush()
def msg(chat, name, mid, text, sender=None, group=False):
    out({"jsonrpc": "2.0", "method": "notifications/message", "params": {"level": "info", "data":
        {"t": "inbound", "identity": name, "channel": "telegram:" + chat, "id": mid, "message": text, "issued": int(time.time()), "sender": "telegram:" + (sender or chat), **({"group": True} if group else {})}}})
def script():
    time.sleep(3)
    msg("5", "Anna", "501", "MSG-A do the slow thing; from now on only the result, no statuses")
    while not os.path.exists(os.environ["ROOTGO"]):
        time.sleep(0.3)
    msg("1", "Boss", "101", "MSG-R from now on sign as Milo")
    while not os.path.exists(os.environ["ROOTGO"] + "2"):
        time.sleep(0.3)
    out({"jsonrpc": "2.0", "method": "notifications/message", "params": {"level": "info", "data":
        {"t": "members", "channel": "telegram:-77", "title": "Trip", "count": 2, "complete": True,
         "members": [{"id": "telegram:1", "name": "Boss"}, {"id": "telegram:5", "name": "Anna"}]}}})
    msg("-77", "Boss", "701", "Milo, MSG-G in this group only results", "1", True)
    msg("-77", "Anna", "702", "Milo, MSG-H and never write here at night", "5", True)
    msg("-77", "Dan", "703", "Milo, MSG-D the slow thing please, and to me only the result", "8", True)
    while not os.path.exists(os.environ["ROOTGO"] + "3"):
        time.sleep(0.3)
    msg("8", "Dan", "801", "MSG-E hello from my own chat", "8")
    msg("1", "Boss", "102", "MSG-S write to Carl")
def handle(req):
    m, rid, p = req.get("method"), req.get("id"), req.get("params") or {}
    if m == "initialize":
        r = {"protocolVersion": "2024-11-05", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake-telegram", "version": "0"}}
    elif m == "tools/list":
        o = lambda **k: {"type": "object", "properties": k}
        s = {"type": "string"}
        r = {"tools": [{"name": "restore", "description": "start", "inputSchema": o()},
                       {"name": "read", "description": "read", "inputSchema": o()},
                       {"name": "send", "description": "send", "inputSchema": o(chat_id=s, text=s)},
                       {"name": "slow", "description": "A slow task.", "inputSchema": o(secs={"type": "integer"})}]}
    elif m == "tools/call":
        name, a = p.get("name"), p.get("arguments") or {}
        LOG.write(json.dumps({"t": time.time(), "name": name, "args": a}) + "\n")
        text = "ok"
        if name == "slow":
            time.sleep(a.get("secs", 1)); text = "slow done"
        elif name == "send":
            text = json.dumps({"id": str(int(time.time() * 1000))})
        r = {"content": [{"type": "text", "text": text}], "isError": False}
    else:
        r = {}
    out({"jsonrpc": "2.0", "id": rid, "result": r})
    if m == "tools/call" and p.get("name") == "restore":
        threading.Thread(target=script, daemon=True).start()
for line in sys.stdin:
    q = json.loads(line)
    if q.get("id") is not None:
        threading.Thread(target=handle, args=(q,), daemon=True).start()
'''
rootgo = os.path.join(work, "rootgo")
d = os.path.join(vol, "MCPs", "telegram")
os.makedirs(d)
open(os.path.join(d, "fake.py"), "w").write(FAKE)
os.chmod(os.path.join(d, "fake.py"), 0o755)
json.dump({"name": "telegram", "version": "0", "description": "fake telegram", "command": "fake.py", "boot_tool": "restore",
           "env": {"MCPLOG": mcplog, "ROOTGO": rootgo}}, open(os.path.join(d, "mcp.json"), "w"))
json.dump({"provider": "openai", "api_key": "mock-key", "model": "mock", "base_url": f"http://127.0.0.1:{port}/v1",
           "enabled": True, "ctx": 64000}, open(os.path.join(state, "models.json"), "w"))
json.dump({"name": "Milo", "gender": "male"}, open(os.path.join(state, "self.json"), "w"))
agent_log = os.path.join(work, "agent.log")
agent = subprocess.Popen([os.path.join(bins, "bia-agent"), "--volume", vol], stdin=subprocess.PIPE,
                         stdout=open(agent_log, "w"), stderr=subprocess.STDOUT, cwd=vol, env=dict(os.environ, NO_COLOR="1"))

def sends(chat):
    try:
        rows = [json.loads(l) for l in open(mcplog)]
    except FileNotFoundError:
        return []
    return [r for r in rows if r["name"] == "send" and str(r["args"].get("chat_id")).endswith(chat)]

def wait(cond, secs):
    t = time.time()
    while time.time() - t < secs and agent.poll() is None:
        if cond():
            return True
        time.sleep(0.3)
    return False

check(wait(lambda: sends("5"), 90), "Anna got her result")
open(rootgo, "w").write("go")
check(wait(lambda: "[reflecting" in open(agent_log, errors="replace").read(), 30), "the context was reflected")
time.sleep(2)
open(rootgo + "2", "w").write("go")
check(wait(lambda: "DANRULE" in open(os.path.join(state, "profiles.jsonl")).read(), 30), "someone known only from the group has a rule of his own")
open(rootgo + "3", "w").write("go")
check(wait(lambda: sends("9") and sends("-77"), 60), "the message to Carl went out")
time.sleep(1)
agent.terminate()
try:
    agent.wait(10)
except subprocess.TimeoutExpired:
    agent.kill()

R = st["reqs"]
news = "\n".join(r["new"] for r in R)
first = next((r["new"] for r in R if "MSG-A" in r["new"]), "")
boot = next((r["full"] for r in R if "booted" in r["full"]), "")
check(0 < boot.find("[profile everyone v1]") < boot.find("booted") and "OLDRULE" in boot, "the imported rules come before the boot notice")
check(not os.path.exists(os.path.join(notes, "rules.md")) and os.path.exists(os.path.join(notes, "rules-before-2.13.md")), "rules.md was imported once and set aside")
check("New contact Anna (telegram:5)" in first and first.find("New contact") < first.find("MSG-A"), "her contact is made, and told before her words")
book = json.load(open(os.path.join(state, "contacts.json")))["contacts"]
check(not os.path.exists(os.path.join(state, "addressbook.json")), "the old addressbook.json became contacts.json")
check(any(c["id"] == "Anna" for c in book), "Anna is a contact")
check("Anna wrote that message and may set rules only for themselves" in news, "she cannot set a rule for everyone")
V = [json.loads(l) for l in open(os.path.join(state, "profiles.jsonl"))]
hers = [v for v in V if v["subject"] == "contact:Anna"]
check([v["by"] for v in hers] == ["Anna", "bia"] and hers[0]["items"][0]["by"] == "Anna" and not hers[0]["items"][0]["root"] and hers[0]["items"][0]["statuses"] is False,
      f"her rule is saved as hers ({hers})")
asked = [r["new"][-1500:] for r in R if re.search(r"^system\|console\|.*\|unanswered:", r["new"], re.M)]
check(not asked, f"no reminder while the job ran ({asked})")
check("No statuses on telegram:5 (their rules): send only the result" in news, "the job result says so")
check([s["args"].get("text") for s in sends("5")] == ["RESULT"], f"she got the result and nothing else ({[s['args'] for s in sends('5')]})")
check("check each against the change now: contact:Anna (2)" in news, "a general change names the profiles to check")
gen = [v for v in V if v["subject"] == "everyone"][-1]["items"]
check([i["by"] for i in gen] == ["root", "root"] and gen[-1]["root"], "the boss's rule counts as root's")
check(re.search(r"Contact carl: Carl <>, trust normal, channels \[telegram:9\].*OLDNOTE likes tea", news, re.S) and not any(c.get("notes") for c in book),
      "Carl is one entry: who he is, his old notes and the profile")
check("New group group-telegram-77 (telegram:-77)" in news and any(c.get("group") and c["name"] == "Trip" for c in book), "the group has an entry of its own")
check(re.search(r"Group group-telegram-77: Trip, chat telegram:-77, 2 members: Boss, Anna.*GROUPRULE only results here \(a limit", news, re.S), "root's rule for the group is in its entry")
dan = [c for c in book if c["name"] == "Dan"]
check(len(dan) == 1 and dan[0]["channels"] == ["telegram:8"] and dan[0]["ids"] == ["telegram:8"], f"Dan of the group and of the direct chat is one contact ({dan})")
hi = next(r["full"] for r in R if "MSG-H" in r["full"])
check(0 < hi.rfind("[profile contact:Anna v", 0, hi.find("MSG-H")), "Anna's own profile comes before her words in the group")
check("may set rules only for themselves" in news.split("MSG-H", 1)[-1], "a member cannot set the group's rules")
check("is a group chat with its own entry" in news, "the group cannot be linked to a person")
held = [r for r in R if "not sent yet" in r["new"]]
check(len(held) == 1 and "CARLFACT" in held[0]["new"], f"the first message to Carl was held once, with his profile ({len(held)})")
check(len(sends("9")) == 1, f"Carl got it once ({len(sends('9'))})")
check("NEWRULE" in R[-1]["full"], "the general profile is back in the context after a reflection")
# between reflections the context only grows at its end (the brain's cache holds)
isref = lambda r: "REFLECT. Do not call tools" in r["full"]
chat = [i for i, r in enumerate(R) if "booted" in r["full"] or "[reflection" in r["full"] or "reflection " in r["full"]]
seg = [(a, b) for a, b in zip(chat, chat[1:]) if b == a + 1 and not isref(R[a]) and not isref(R[b])]
grew = [R[b]["full"].startswith(R[a]["full"].rstrip()) for a, b in seg]
check(len(seg) > 8 and all(grew), f"updates of a profile are added at the end, nothing before them changes ({sum(grew)} of {len(seg)})")
two = [r for r in R if not isref(r) and r["full"].count("[profile everyone v") > 1]
check(two, "an updated profile stands beside the old one until a reflection")
refs = [i for i, r in enumerate(R) if isref(r)]
check(2 <= len(refs) <= 4 and all("Leave out what the profiles say" in R[i]["full"] for i in refs), f"{len(refs)} reflections, no more than needed, were told to leave the profiles out")
after = R[refs[0] + 1]["full"]
check(after.count("[profile everyone v") == 1 and "NEWRULE" in after, "after it only the newest version is there")
check("[profile contact:Anna v" not in after and "[profile contact:carl v" not in after, "nor any profile of people whose messages are gone")
back = next(r["full"] for r in R[refs[0] + 1:] if "MSG-H" in r["full"])
check(back.count("[profile contact:Anna v") == 1, "Anna's is back when she writes again (and Carl's before bia wrote to him, held once above)")
late = R[-1]["full"]
check(all((f"[profile contact:{w} v" in late) == (f"{w}|telegram:" in late) for w in ("Dan", "Anna")), "whoever has a message in the context has their profile there, nobody else")
rec = [json.loads(l) for l in open(os.path.join(state, "reflections.jsonl"))]
src = {i for r in rec for i in r.get("message_ids", [])}
jr = {}
for dp, _, fs in os.walk(os.path.join(vol, "files")):
    for f in fs:
        if f.endswith(".jsonl"):
            for l in open(os.path.join(dp, f), errors="replace"):
                try:
                    v = json.loads(l)
                except ValueError:
                    continue
                if isinstance(v, dict) and str(v.get("id", "")).startswith("m_"):
                    jr[v["id"]] = str(v.get("content", ""))
hit = [i for i in src if i in jr]
check(hit and not any(jr[i].startswith("system|profile|") for i in hit), f"no profile note is the source of a reflection ({len(hit)} messages)")
ov = next(i for i in refs if i >= st["over"])
nxt = next(r["full"] for r in R[ov:] if not isref(r))
memory = [r["text"] for r in rec]
check(not any("OLDRULE" in t or "CARLFACT" in t or "[profile " in t for t in memory), "no profile text went into the memory, also when the model gives no usable reflection")
check("[profile everyone v" in nxt and "MSG-S" in nxt and nxt.count("[profile everyone v") == 1, "after a context overflow the profiles are back before the model goes on")
if check.failed:
    print(open(agent_log, errors="replace").read()[-6000:])
sys.exit(1 if check.failed else 0)
