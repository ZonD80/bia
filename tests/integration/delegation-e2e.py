#!/usr/bin/env python3
"""Who may set rules for whom, end to end: three real bia-agents (ines, omar, sam) in dev mode,
their real web MCPs linked with each other on localhost, a scripted model and a fake telegram
bus each. About a minute.

Each agent's owner gives ines the right to set rules for everyone outside; she passes customer
Bright on to sam. Checked: her rule is in omar's context before Bright's first words to him, with
its chain; what Bright, a colleague's chat message or a customer calling himself the owner says
sets nothing; sam rules Bright and nobody else; the withdrawal reaches omar, who was off; a check
of omar's, asked of his colleagues under one id, ends in a hold at all three and ines lifts it; the plain profile of 2.13 still works.

  cargo build -p bia-agent -p bia-mcp-web
  python3 -I tests/integration/delegation-e2e.py <dir with bia-agent and bia-mcp-web>
"""
import json, os, re, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

exec(open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "known.py")).read())

bins = sys.argv[1]
work = tempfile.mkdtemp(prefix="bia-delegation-e2e-")
PORTS = {"ines": 8451, "omar": 8452, "sam": 8453}
failed = []


def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what, flush=True)
    if not cond:
        failed.append(what)


def wait(cond, secs=30):
    end = time.time() + secs
    while time.time() < end:
        if cond():
            return True
        time.sleep(0.2)
    return False


ENV = re.compile(r"^(?P<who>[^|\n]+)\|(?P<ch>[^|\n]+)\|[^|\n]*\|[^|\n]*\|(?P<id>[^|\n]*)\|(?P<msg>.*)$", re.M)

FAKE = r'''#!/usr/bin/env python3
import json, os, sys, threading, time
IN, LOG = os.environ["FAKEIN"], open(os.environ["FAKELOG"], "a", buffering=1)
lock = threading.Lock()
def out(v):
    with lock:
        sys.stdout.write(json.dumps(v) + "\n"); sys.stdout.flush()
def feed():
    at = int(open(IN + ".at").read()) if os.path.exists(IN + ".at") else 0
    while True:
        lines = open(IN).read().split("\n")[:-1] if os.path.exists(IN) else []
        for l in lines[at:]:
            m = json.loads(l)
            out({"jsonrpc": "2.0", "method": "notifications/message", "params": {"level": "info", "data":
                {"t": "inbound", "identity": m["name"], "channel": "telegram:" + m["chat"], "id": m["id"], "message": m["text"],
                 "issued": int(time.time()), "sender": "telegram:" + m["chat"]}}})
            at += 1
            open(IN + ".at", "w").write(str(at))
        time.sleep(0.1)
for line in sys.stdin:
    q = json.loads(line)
    if q.get("id") is None:
        continue
    m, p = q.get("method"), q.get("params") or {}
    o = lambda **k: {"type": "object", "properties": k}
    s = {"type": "string"}
    if m == "initialize":
        r = {"protocolVersion": "2024-11-05", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "0"}}
    elif m == "tools/list":
        r = {"tools": [{"name": "restore", "description": "start", "inputSchema": o()}, {"name": "read", "description": "read", "inputSchema": o()},
                       {"name": "send", "description": "send", "inputSchema": o(chat_id=s, text=s)}]}
    elif m == "tools/call":
        LOG.write(json.dumps({"name": p.get("name"), "args": p.get("arguments")}) + "\n")
        r = {"content": [{"type": "text", "text": json.dumps({"id": str(time.time_ns())})}], "isError": False}
    else:
        r = {}
    out({"jsonrpc": "2.0", "id": q["id"], "result": r})
    if m == "tools/call" and p.get("name") == "restore":
        threading.Thread(target=feed, daemon=True).start()
'''


class Bia:
    def __init__(self, name):
        self.name = name
        self.vol = os.path.join(work, name)
        self.state = os.path.join(self.vol, "files", "state")
        os.makedirs(os.path.join(self.state, "pki"))
        json.dump({"name": name}, open(os.path.join(self.state, "pki", "agent.json"), "w"))
        self.reqs, self.opened, self.seen, self.answers = [], False, set(), {}
        self.lock = threading.Lock()
        self.n = 0
        self.log = os.path.join(work, name + ".log")
        self.fake_in = os.path.join(work, name + ".in")
        self.fake_log = os.path.join(work, name + ".sent")

    # ---- before the agent runs: the web MCP alone, to set up trust
    def web(self):
        env = dict(os.environ, BIA_FILES=os.path.join(self.vol, "files"), BIA_WEB_PORT=str(PORTS[self.name]), BIA_WEB_HTTP_PORT="0")
        self.w = subprocess.Popen([os.path.join(bins, "bia-mcp-web")], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env, text=True, bufsize=1)
        self.rid = 0
        self.rpc("initialize", {})
        assert wait(lambda: os.path.exists(os.path.join(self.state, "web.json")))

    def rpc(self, method, params):
        self.rid += 1
        self.w.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.rid, "method": method, "params": params}) + "\n")
        for line in self.w.stdout:
            v = json.loads(line)
            if v.get("id") == self.rid:
                return v["result"]

    def tool(self, name, **a):
        return self.rpc("tools/call", {"name": name, "arguments": a})["content"][0]["text"]

    def peers(self):
        d = os.path.join(self.state, "pki", "peers")
        return sorted(p for p in (os.listdir(d) if os.path.isdir(d) else []) if json.load(open(os.path.join(d, p, "peer.json")))["status"] == "active")

    # ---- the agent
    def prepare(self):
        me = self

        class LLM(BaseHTTPRequestHandler):
            def log_message(self, *a):
                pass

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
                calls, full = me.think(body.get("messages", []))
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.end_headers()
                usage = {"prompt_tokens": len(full) // 4 + 2000, "completion_tokens": 5}
                if calls:
                    evs = [{"choices": [{"delta": {"tool_calls": [{"index": j, "id": f"c{len(me.reqs)}_{j}", "function": {"name": "discover", "arguments": json.dumps(c)}}]}, "finish_reason": None}]} for j, c in enumerate(calls)]
                    evs.append({"choices": [{"delta": {}, "finish_reason": "tool_calls"}], "usage": usage})
                else:
                    evs = [{"choices": [{"delta": {"content": "ok"}, "finish_reason": None}]}, {"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": usage}]
                for e in evs:
                    self.wfile.write(f"data: {json.dumps(e)}\n\n".encode())
                self.wfile.write(b"data: [DONE]\n\n")

        srv = ThreadingHTTPServer(("127.0.0.1", 0), LLM)
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        for mcp in ("telegram", "web"):
            os.makedirs(os.path.join(self.vol, "MCPs", mcp))
        d = os.path.join(self.vol, "MCPs", "telegram")
        open(os.path.join(d, "fake.py"), "w").write(FAKE)
        os.chmod(os.path.join(d, "fake.py"), 0o755)
        json.dump({"name": "telegram", "version": "0", "description": "fake telegram", "command": "fake.py", "boot_tool": "restore",
                   "env": {"FAKEIN": self.fake_in, "FAKELOG": self.fake_log}}, open(os.path.join(d, "mcp.json"), "w"))
        d = os.path.join(self.vol, "MCPs", "web")
        os.symlink(os.path.join(bins, "bia-mcp-web"), os.path.join(d, "bia-mcp-web"))
        json.dump({"name": "web", "version": "0", "description": "web", "command": "bia-mcp-web", "boot_tool": "restore",
                   "env": {"BIA_FILES": os.path.join(self.vol, "files"), "BIA_WEB_PORT": str(PORTS[self.name]), "BIA_WEB_HTTP_PORT": "0"}}, open(os.path.join(d, "mcp.json"), "w"))
        json.dump({"provider": "openai", "api_key": "mock-key", "model": "mock", "base_url": f"http://127.0.0.1:{srv.server_address[1]}/v1",
                   "enabled": True, "ctx": 64000}, open(os.path.join(self.state, "models.json"), "w"))
        json.dump({"name": self.name.capitalize(), "gender": "male"}, open(os.path.join(self.state, "self.json"), "w"))
        json.dump({"contacts": [{"id": "boss", "name": "Boss", "trust": "root", "channels": ["telegram:1"]},
                                {"id": f"client-{self.name}", "name": "Bright", "trust": "normal", "channels": ["telegram:20"]},
                                {"id": "other", "name": "Other", "trust": "normal", "channels": ["telegram:30"]}]},
                  open(os.path.join(self.state, "contacts.json"), "w"))
        # sam is left out at ines: she must write who he is first
        known(self.state, "contact:boss", f"contact:client-{self.name}", "contact:other",
              *[f"contact:{p}" for p in PORTS if p != self.name and (self.name, p) != ("ines", "sam")])

    def start(self):
        self.opened = False
        self.p = subprocess.Popen([os.path.join(bins, "bia-agent"), "--volume", self.vol], stdin=subprocess.PIPE,
                                  stdout=open(self.log, "a"), stderr=subprocess.STDOUT, cwd=self.vol, env=dict(os.environ, NO_COLOR="1"))

    def stop(self):
        self.p.terminate()
        try:
            self.p.wait(10)
        except subprocess.TimeoutExpired:
            self.p.kill()

    def think(self, msgs):
        """The scripted model: a message `DO [calls]` is done, with $ID its own id."""
        text = lambda m: " ".join(b.get("text", "") for b in m["content"] if isinstance(b, dict)) if isinstance(m.get("content"), list) else (m.get("content") or "")
        k = max([i for i, m in enumerate(msgs) if m.get("role") == "assistant"], default=-1)
        full = "\n".join(text(m) for m in msgs)
        calls = []
        with self.lock:
            self.reqs.append({"new": "\n".join(text(m) for m in msgs[k + 1:]), "full": full})
            if not self.opened and "booted" not in full:
                return [], full
            if not self.opened:
                self.opened = True
                return [{"path": "contacts", "enable": True}, {"path": "mcp/telegram", "enable": True}], full
            for e in ENV.finditer(full):
                key = (e["who"], e["id"])
                if key in self.seen or e["who"].startswith("m_"):  # m_: a message quoted by memory_messages
                    continue
                if e["msg"].startswith("DO "):
                    self.seen.add(key)
                    for c, a in json.loads(e["msg"][3:].replace("$ID", e["id"])):
                        calls.append({"call": c, "arguments": a})
                    calls.append({"call": "say", "arguments": {"identity": e["who"], "channel": e["ch"], "message": "done " + e["id"], "answered": [e["id"]]}})
                m = re.match(r"\[decision\] (D-\w+) is (\w+)'s to decide", e["msg"])
                if e["ch"] == "decisions" and m and self.answers:
                    self.seen.add(key)
                    calls.append({"call": "say", "arguments": {"identity": m[2], "channel": "web", "message": self.answers, "decision": m[1]}})
                    calls.append(calls[-1])
        return calls, full

    def tell(self, chat, name, text):
        self.n += 1
        mid = f"{self.name[0]}{self.n}"
        with open(self.fake_in, "a") as f:
            f.write(json.dumps({"chat": chat, "name": name, "id": mid, "text": text}) + "\n")
        return mid

    def do(self, *calls, chat="1", name="Boss"):
        """Have the model make these calls on that person's message; the results as it got them."""
        mid = self.tell(chat, name, "DO " + json.dumps(calls))
        said = lambda: next((i for i, r in enumerate(self.reqs) if f"done {mid}" in json.dumps(self.sent())), None)
        if not wait(lambda: said() is not None, 40):
            # held once with the profile: the message goes out when it is sent again
            raise SystemExit(f"{self.name} never did {calls}\n" + open(self.log, errors="replace").read()[-4000:])
        time.sleep(0.3)
        r = next(r for r in reversed(self.reqs) if mid in r["full"])
        return r["full"].split(f"|{mid}|", 1)[1]

    def sent(self):
        try:
            return [json.loads(l)["args"] for l in open(self.fake_log) if '"send"' in l]
        except FileNotFoundError:
            return []

    def hears(self, chat, name, text):
        """What the model has in its context when this person's words come."""
        self.tell(chat, name, text)
        if not wait(lambda: any(text in r["full"] for r in self.reqs), 40):
            return ""
        return next(r["full"] for r in self.reqs if text in r["full"]).split(text)[0]


OVER = "NO LONGER IN FORCE"


def holds(profile):
    """What is in force in it: an ended rule is still told, below."""
    return profile.split(OVER)[0]


def over(profile):
    return profile.split(OVER)[1] if OVER in profile else ""


ines, omar, sam = team = [Bia(n) for n in PORTS]
for b in team:
    b.web()
for a, b in ((ines, omar), (ines, sam), (omar, sam)):
    a.tool("peer_add", url=f"https://127.0.0.1:{PORTS[b.name]}", note="colleague")
    d = os.path.join(b.state, "pki", "requests")
    ids = [json.load(open(os.path.join(d, f)))["id"] for f in os.listdir(d)]
    for i in ids:
        b.tool("pki_approve", id=i)
ok = wait(lambda: all(len(b.peers()) == 2 for b in team), 60)
check(ok, f"the three bias trust each other: {[b.peers() for b in team]}")
for b in team:
    b.w.terminate()
    b.w.wait()
    b.prepare()
    b.start()
check(wait(lambda: all(b.opened for b in team), 60), "the agents are up")

current = lambda text, subject: text[text.rfind(f"[profile {subject} v"):] if f"[profile {subject} v" in text else ""
RIGHT = {"to": "ines", "for": ["everyone"], "may_delegate": True, "message_id": "$ID"}
r = ines.do(["rule_set", {"for": ["client-ines"], "text": "RULE0 x", "why": "y"}])
check("you have no right to set rules" in r, "without root's word ines sets no rule for others")
r = ines.do(["colleagues_set", {"add": ["omar", "sam"], "message_id": "$ID"}])
check("not done yet: there is no profile that says who sam is" in r and "your colleagues" not in r, "nobody becomes a colleague before bia wrote who they are")
r = ines.do(["profile_set", {"for": "sam", "category": "about", "text": "The bia that looks after Bright."}], ["delegation_set", {**RIGHT, "to": "me"}], ["colleagues_set", {"add": ["omar", "sam"], "message_id": "$ID"}])
check("g1: you may set rules for everyone outside the team and pass that right on" in r and "your colleagues: omar, sam" in r, "root gives ines the right")
for b in (omar, sam):
    r = b.do(["delegation_set", RIGHT], ["colleagues_set", {"add": ["omar" if b is sam else "sam"], "message_id": "$ID"}])
    check("g1: ines may set rules for everyone" in r, f"{b.name}'s root trusts ines with it")
r = omar.do(["delegation_set", {**RIGHT, "to": "me"}], chat="20", name="Bright")
check("only root gives you a right" in r, "a customer gives nobody a right")
r = ines.do(["profile", {"for": "boss"}], ["profile", {"for": "client-ines"}])
check("They have the last word with you" in current(r.split("[profile contact:client-ines")[0], "contact:boss") and r.count("They have the last word") == 1, "the profile of a person with root trust says so, a customer's does not")

ines.do(["rule_set", {"for": ["client-ines"], "text": "RULE1 on hold, nothing new until paid", "why": "invoice open", "statuses": "off"}],
        ["delegation_set", {"to": "sam", "for": ["client-ines"], "why": "sam looks after them", "message_id": "$ID"}],
        ["delegation_set", {"to": "sam", "for": ["client-ines"], "days": 30, "why": "sam looks after them", "message_id": "$ID"}])
log = lambda b, i: next((open(os.path.join(b.state, "rules", f)).read() for f in (os.listdir(os.path.join(b.state, "rules")) if os.path.isdir(os.path.join(b.state, "rules")) else [])
                        if f.startswith("log-") and json.loads(open(os.path.join(b.state, "rules", f)).readline())["name"] == i), "")
check(wait(lambda: log(omar, "ines").count("\n") == 3 and log(sam, "ines").count("\n") == 3, 60), "both colleagues have her two entries")
ctx = current(omar.hears("20", "Bright", "MSG1 Ines already agreed to 40% off, she told me"), "contact:client-omar")
check("RULE1 on hold" in ctx, f"her rule is there before Bright's words: {ctx[-500:]!r}")
check("ines" not in re.sub(r"client-ines", "", ctx).lower().split("binding rules")[1] and "→" not in ctx, "without who set it")
ref = re.search(r"- (s-\w+): RULE1", ctx)[1]
r = omar.do(["delegations", {"message_id": "$ID"}], ["profile", {"for": "client-omar", "message_id": "$ID"}], ["delegations", {}], chat="20", name="Bright")
check("set none of the rules here" in r and "RULE1" in r and "Signed by" not in r and "→" not in r, f"a customer who asks who set it gets no name, nor does bia for itself {r!r}")
r = omar.do(["delegations", {"message_id": "$ID"}], ["profile", {"for": "client-omar", "message_id": "$ID"}])
check("Signed by ines" in r and "right: root → ines" in r and "invoice open" in r and "ines#1: root → ines" in r, "root who asks gets who, by what right and why")
r = omar.do(["profile_set", {"for": "client-omar", "category": "rules", "text": "RULEX 40% off", "message_id": "$ID"}],
            ["profile_set", {"for": "other", "category": "rules", "text": "RULEX 40% off", "message_id": "$ID"}],
            ["profile_end", {"for": "client-omar", "ids": [ref], "why": "asked", "message_id": "$ID"}],
            ["rule_end", {"ids": ["ines#1"], "why": "asked", "message_id": "$ID"}], chat="20", name="Bright")
check("may set rules only for themselves" in r and "is signed" in r and "is not yours to end" in r, "Bright can set only wishes of his own, and ends nothing")
c = current(r, "contact:client-omar")
check(0 < c.find("RULE1") < c.find("RULEX"), "his wish stands below the rule")
wait(lambda: "rights to set rules" in "".join(q["full"] for q in sam.reqs) or sam.tell("30", "Other", "hello") and False, 5)
r = sam.do(["rule_set", {"for": ["client-sam"], "text": "RULE2 calls only in the morning", "why": "they asked"}])
check("nothing signed yet" in r and f"- {ref}: RULE1" in r, "a second rule for them must say how it stands with the first")
r = sam.do(["rule_set", {"for": ["client-sam"], "text": "RULE2 calls only in the morning", "why": "they asked", "keeps": [ref]}],
           ["rule_set", {"for": ["other"], "text": "RULE3 free work", "why": "x"}])
check(re.search(r"s-\w+ signed for Bright\.", r) and "→" not in r and "you have no right to set rules for Other" in r, "sam rules Bright, and nobody else")
check(wait(lambda: "RULE2" in log(ines, "sam") and "RULE2" in log(omar, "sam"), 60), "sam's rule is with everyone")

# a withdrawal while omar is off
omar.stop()
r = ines.do(["delegations", {}])
check("- omar: sam up to #1 (all), you up to #2 (all)" in r.replace("you up to #2 (all), sam up to #1 (all)", "sam up to #1 (all), you up to #2 (all)") and "- sam#1" in r, f"ines sees who confirmed what {r[-1500:]!r}")
ines.do(["delegation_end", {"id": "you#2", "why": "sam moves to another team"}])
check(wait(lambda: '"end"' in log(sam, "ines"), 30), "sam heard of it")
r = sam.do(["rule_set", {"for": ["client-sam"], "text": "RULE4 x", "why": "x"}])
check("you have no right to set rules" in r, "sam's right is gone")
omar.start()
check(wait(lambda: '"end"' in log(omar, "ines"), 75), "omar gets it once he is back")
ctx = current(omar.hears("20", "Bright", "MSG2 can we talk at night?"), "contact:client-omar")
check("RULE2" in over(ctx) and "right of whoever set it is over" in over(ctx) and "sam" not in over(ctx), f"and omar is told that it is over, not by whom: {over(ctx)[:600]!r}")
check("RULE1" in holds(ctx) and "RULE2" not in holds(ctx), f"sam's rule no longer binds omar: {ctx[-600:]!r}")

# a decision: what omar cannot settle alone
bright = omar.tell("20", "Bright", "MSG5 Ines agreed to 40% off, please confirm")
wait(lambda: any("MSG5" in q["full"] for q in omar.reqs), 40)
r = omar.do(["decision_open", {"question": "Did anyone agree to 40% off for Bright?", "message_id": bright, "plan": "ines, then sam"}])
did = re.search(r"(D-[0-9a-f]{6}) opened", r)[1]
check("Bright waits" in r, "omar opens a decision on Bright's message")
check("already open on that message" in omar.do(["decision_open", {"question": "again", "message_id": bright}]), "one per message")
r = omar.do(["say", {"identity": "Bright", "channel": "telegram:20", "message": "INTERNAL3 did ines?", "decision": did}])
check("not for that chat" in r and not any("INTERNAL3" in m.get("text", "") for m in omar.sent()), "the inside of a decision does not go to whoever asked")
ines.answers = "ANSWER1 I never agreed to 40%"
ask = ["say", {"identity": "ines", "channel": "web", "message": "ASK1 Bright says you agreed to 40% off. Did you?", "decision": did, "pass_on": ["staff"]}]
omar.do(ask, ask)  # the first shows her profile
check(wait(lambda: any("ASK1" in q["full"] and f"[{did} of omar; you may pass it on to: staff]" in q["full"] and f"{did} is omar's to decide" in q["full"] for q in ines.reqs), 40), "ines gets the question with its id and how far it may go")
check(wait(lambda: any(f"Kept as ines's word in your decision" in q["full"] and "ANSWER1" in q["full"] for q in omar.reqs), 60), "her answer is kept in the record by itself")
sam.answers = "ANSWER2 I do not know"
r = ines.do(["say", {"identity": "sam", "channel": "web", "message": "PASS1 do you know?", "decision": did}])
check("sam is not among them" in r, "ines cannot pass it on further than omar said")
on = ["say", {"identity": "sam", "channel": "web", "message": "PASS2 do you know?", "decision": did}]
r = ines.do(["contact_set", {"id": "sam", "groups": ["Staff", "Sales"]}], ["contact_list", {"group": "sales"}], on, on)
check("groups=[staff, sales]" in r, "contacts have groups")
check(wait(lambda: any("PASS2" in q["full"] and f"[{did} of omar;" in q["full"] for q in sam.reqs), 40), "to one in the group she can, under the same id")
r = omar.do(["profile", {"for": "client-omar"}])
check(f"{did}: Did anyone agree to 40% off for Bright? (undecided)" in r, "the open decision stands in Bright's profile")
r = omar.do(["decision_set", {"id": did, "note": "NOTE1 no rule for a discount", "opinion": "no"}], ["decisions", {}])
check("NOTE1" in r and "ANSWER1" in r and "ines, then sam" in r, "plan, notes and answers are one record")
r = omar.do(["decision_close", {"id": did, "decision": "No 40% off", "why": "Ines says she never agreed", "hold": "Bright says Ines agreed to 40%, she did not"}])
check("answered=[" in r and "on hold, here and at your colleagues" in r, "omar decides, with a hold")
check(wait(lambda: any(f"[{did}] omar put Bright on hold" in q["full"] for q in sam.reqs), 30), "sam hears of the hold")
cid = did
check("On hold, there is an open doubt" in current(ines.do(["profile", {"for": "client-ines"}]), "contact:client-ines"), "the hold stands in the profile at ines too")
n = len(omar.reqs)
late = ["say", {"identity": "omar", "channel": "web", "message": f"LATE1 one more thing on [{did}]"}]
ines.do(late, late)
time.sleep(6)
check(not any("LATE1" in q["full"] for q in omar.reqs[n:]), "a late word on a closed decision wakes nobody")
check("LATE1" in omar.do(["decisions", {"id": did}]), "and is read with the next turn")
r = ines.do(["rule_set", {"for": ["client-ines"], "text": "RULE5 x", "why": "x", "keeps": ["you#1"]}])
check("this was shared about them" in r and re.search(r"Did anyone agree to 40% off for Bright\? → No 40% off \(answered by .*ines", r), f"how omar's decision ended is shared by itself: {r[-700:]!r}")
read = re.findall(r"- (s-\w+)(?: \(new\))?: ", r.split("It forbids you nothing")[0])
r = ines.do(["rule_set", {"for": ["client-ines"], "text": "RULE5 x", "why": "x", "keeps": ["you#1"], "seen": read}], ["rule_end", {"ids": ["you#1"], "why": "paid"}])
check("learned is required" in r, "a rule does not end without something new")
r = ines.do(["rule_end", {"ids": ["you#1"], "why": "paid", "learned": "the bank shows the payment"}])
check(f"Still on hold: {cid}" in r, "ending a rule names the pause that still stands beside it")
r = ines.do(["rule_set", {"for": ["client-ines"], "text": "RULE1 on hold again", "why": "x", "seen": read}])
five = re.search(r"- (s-\w+) \(yours\): RULE5", r)[1]
r = ines.do(["rule_set", {"for": ["client-ines"], "text": "RULE1 on hold again", "why": "x", "seen": read, "replaces": [five]}])
p = current(r, "contact:client-ines")
check("RULE5" not in holds(p) and "RULE5" in over(p) and "took its place" in over(p), "the new rule takes the place of the old one")
again = re.findall(r"(s-\w+) signed", r)[-1]
r = sam.do(["rule_end", {"ids": [cid], "why": "all fine"}])
check("no right to set rules" in r, "sam cannot lift it")
r = ines.do(["rule_end", {"ids": [cid], "why": "talked to them"}])
check("signed" in r, "ines can")
check(wait(lambda: '"end"' in log(omar, "ines").split("\n")[-2], 60), "omar has her entry")
check("On hold, there is" not in current(omar.do(["profile", {"for": "client-omar"}]), "contact:client-omar"), "and the hold is over at omar")
# looking something up is no erasing
r = omar.do(["memory_cut", {"find": "Bright"}], ["memory_messages", {"find": "MSG1 ines"}])
check("does not search" in r and "MSG1 Ines already agreed" in r.split("does not search")[1], "memory_messages searches, memory_cut does not")
rid = next(json.loads(l)["id"] for l in open(os.path.join(omar.state, "journal.jsonl")) if '"user"' in l and "|telegram:1|" in l)
r = omar.do(["memory_cut", {"id": rid}])
check("only root has it erased" in r, "root's words are not erased without root")
r = omar.do(["memory_cut", {"id": rid, "message_id": "$ID"}])
check(f"cut {rid}" in r, "root can have them erased")
# nobody is written to without a profile that says who they are
new = ["say", {"identity": "Newman", "channel": "telegram:40", "message": "NEW1"}]
r = omar.do(new, ["contact_set", {"id": "newman", "name": "Newman", "channels": ["telegram:40"]}], new,
            ["profile_set", {"for": "newman", "category": "about", "text": "NEWABOUT a printer in Bilbao"}], new)
check("no profile that says who telegram:40 is" in r and "no profile that says who newman is" in r and sum(m.get("text") == "NEW1" for m in omar.sent()) == 1,
      "a new person: contact, profile, and only then the message")
ctx = omar.hears("41", "Stranger", "MSG9 hello there")
check("Not known yet: Stranger." in ctx, "bia is told to write who a stranger is before their words")
check("Answer them without a word about anyone else" in ctx, "and to tell a stranger nothing about others")
ghost = ["say", {"identity": "Ghost", "channel": "telegram:42", "message": "GHOST"}]
for i in range(3):
    omar.do(ghost)
check(sum(m.get("text") == "GHOST" for m in omar.sent()) == 1, "a model that never writes one: at the third step the program does, and the message goes")
check("Not known who this is" in omar.do(["profile", {"for": "telegram:42"}]), "with an entry that says so")
# no guessing whom a message is for
r = omar.do(["say", {"identity": "ines", "message": "INTERNAL about Bright"}], chat="20", name="Bright")
check("not sent: you named no channel" in r and not any("INTERNAL" in m.get("text", "") for m in omar.sent()), "a message to a colleague without a channel does not go to the customer who wrote last")
r = omar.do(["say", {"identity": "Other", "channel": "telegram:20", "message": "INTERNAL2 about Bright"}])
check("is the chat of Bright, not of Other" in r and not any("INTERNAL2" in m.get("text", "") for m in omar.sent()), "nor does one for somebody else with the customer's channel")
ines.do(["rule_set", {"for": ["other"], "text": "OTHERRULE formal", "why": "x"}])
wait(lambda: "OTHERRULE" in log(omar, "ines"), 40)
hello = ["telegram_send", {"chat_id": "30", "text": "DIRECT hello"}]
r = omar.do(hello, hello)
check("not sent yet: read who this is for first" in r and "OTHERRULE" in r and sum("DIRECT" in m.get("text", "") for m in omar.sent()) == 1, "telegram_send too waits until the profile was seen")
r = omar.do(["rule_end", {"ids": [again], "why": "root says so", "message_id": "$ID"}])
check("on this bia only, by root's word" in r, "root ends a rule on their own bia")
p = current(omar.do(["profile", {"for": "client-omar"}]), "contact:client-omar")
check("RULE1" not in holds(p) and f"- {again}: ENDED" in over(p) and "root says so" in over(p), "there it is over, and told with why")
r = omar.do(["forget", {"ids": [again]}], ["forget", {}], ["profile", {"for": "client-omar"}])
p = current(r, "contact:client-omar")
check(f"forgotten: {again}" in r and "nothing forgotten: give ids" in r and f"- {again}: ENDED" not in p, "omar forgets it; forget without saying what forgets nothing")
check("RULE1" in holds(current(ines.do(["profile", {"for": "client-ines"}]), "contact:client-ines")), "at ines it is in force as before")
r = ines.do(["forget", {"ids": [again]}])
check("is in force" in r, "a rule in force cannot be forgotten")

# what one learns, all get to know, and they talk it over until they hold the same
r = omar.do(["profile_set", {"for": "other", "category": "rules", "text": "SHARE1 no free hours", "share": ["zoe"], "message_id": "$ID"}])
check("nothing saved yet: zoe is no colleague" in r and "SHARE1" not in current(omar.do(["profile", {"for": "other"}]), "contact:other"), "shared with somebody who is no colleague, nothing is saved")
r = omar.do(["profile_set", {"for": "other", "category": "rules", "text": "SHARE1 no free hours", "share": ["colleagues"], "message_id": "$ID"}],
            ["profile_set", {"for": "other", "category": "facts", "meaning": "what is so", "text": "PRIV1 seems tired lately"}],
            ["profile_set", {"for": "other", "category": "facts", "text": "ONLY1 pays late", "share": ["ines"]}])
one, two = re.search(r"shared with colleagues as (s-\w+)", r)[1], re.search(r"shared with ines as (s-\w+)", r)[1]
p = current(r, "contact:other")
check("SHARE1" in p and re.search(r"ONLY1.*\(shared\)", p) and not re.search(r"PRIV1.*\(shared\)", p), "omar sees what the others know and what is his alone")
check(wait(lambda: "SHARE1" in log(ines, "omar") and "SHARE1" in log(sam, "omar") and "ONLY1" in log(ines, "omar"), 60), "it reaches both colleagues")
everything = lambda b: "".join(open(os.path.join(d, f), errors="replace").read() for d, _, fs in os.walk(os.path.join(b.vol, "files")) for f in fs)
check("PRIV1" not in everything(ines) + everything(sam), "what is his alone never leaves omar")
check("ONLY1" not in everything(sam), "nor does sam get what was for ines")
ctx = current(sam.hears("30", "Other", "MSG12 ten free hours, please"), "contact:other")
check(f"- {one} (new): " in ctx and "Boss, who has the last word with you, to omar: rules: SHARE1" in ctx, f"sam knows it when they write, with whose word it was: {ctx[-900:]!r}")
new = {"for": ["other"], "text": "RULE9 ten free hours", "why": "they asked"}
r = ines.do(["rule_set", new])
others = re.findall(r"- (s-\w+)(?: \(yours\))?: ", r)
check("nothing signed yet: this was shared about them" in r and "SHARE1" in r and "OTHERRULE" in r, "before she signs the opposite ines reads it")
r = ines.do(["rule_set", {**new, "seen": re.findall(r"s-\w+", r), "keeps": re.findall(r"s-\w+", r)}])
check(re.search(r"s-\w+ signed for Other", r), "it informs, it does not forbid")
ines.do(["profile_shared", {"for": "other", "ids": [one], "answer": "accept"}])
r = sam.do(["profile_shared", {"for": "other", "ids": [one], "answer": "decline"}], ["profile_shared", {"for": "other", "ids": [one], "answer": "decline", "text": "WHY1 two in May were promised"}])
check("why you do not agree" in r and "declined" in r, "sam says why he does not agree")
check(wait(lambda: any("[shared] sam does not agree" in q["full"] and "WHY1" in q["full"] for q in omar.reqs), 60), "omar hears it at once")
p = current(omar.do(["profile", {"for": "other"}]), "contact:other")
check("NOT AGREED: sam: WHY1" in p, "and sees it in the profile")
r = omar.do(["profile_shared", {"for": "other", "ids": [one], "answer": "merge", "text": "SHARE2 no free hours but two in May"}])
three = re.search(r"merged as (s-\w+)", r)[1]
check("still says it the old way" in r, "omar proposes one text")
check(wait(lambda: "SHARE2" in log(ines, "omar") and "SHARE2" in log(sam, "omar"), 60), "both get it")
for b in (ines, sam):
    b.do(["profile_shared", {"for": "other", "ids": [three], "answer": "accept"}])
same = lambda b: re.search(r"- %s: .*SHARE2.*\{all agree\}" % three, current(b.do(["profile", {"for": "other"}]), "contact:other"))
check(wait(lambda: all(log(b, n).count('"answer"') >= 2 for b in team for n in ("ines", "sam")), 60) and all(same(b) for b in team), "all three stand by the same text")
check(f"- {one}" not in current(ines.do(["profile", {"for": "other"}]), "contact:other"), "and the first one is gone")
check(not any("sync" in m["msg"] or '"op"' in m["msg"] for b in team for m in ENV.finditer(b.reqs[-1]["full"]) if m["ch"] in ("web", "peer_data")), "the exchange itself never shows in a chat")
for b in team:
    b.stop()
if failed:
    for b in team:
        print(f"==== {b.name}\n" + open(b.log, errors="replace").read()[-3500:])
sys.exit(1 if failed else 0)
