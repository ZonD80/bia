"""Several real bias for a test (delegation-e2e.py, rooms-e2e.py), run with exec: real bia-agents
in dev mode, their real web MCPs linked on localhost, a scripted model and a fake telegram each.
The test sets before: bins, work (a directory), PORTS (name -> port), STRANGERS ((who, whom):
whose profile who has not written yet)."""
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
        known(self.state, "contact:boss", f"contact:client-{self.name}", "contact:other",
              *[f"contact:{p}" for p in PORTS if p != self.name and (self.name, p) not in STRANGERS])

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


def up(team, pairs):
    """Set up trust between these pairs, then start the agents."""
    for b in team:
        b.web()
    for a, b in pairs:
        a.tool("peer_add", url=f"https://127.0.0.1:{PORTS[b.name]}", note="colleague")
        d = os.path.join(b.state, "pki", "requests")
        ids = [json.load(open(os.path.join(d, f)))["id"] for f in os.listdir(d)]
        for i in ids:
            b.tool("pki_approve", id=i)
    ok = wait(lambda: all(len(b.peers()) == sum(b in p for p in pairs) for b in team), 60)
    check(ok, f"the bias trust each other: {[b.peers() for b in team]}")
    for b in team:
        b.w.terminate()
        b.w.wait()
        b.prepare()
        b.start()
    check(wait(lambda: all(b.opened for b in team), 60), "the agents are up")


current = lambda text, subject: text[text.rfind(f"[profile {subject} v"):] if f"[profile {subject} v" in text else ""
