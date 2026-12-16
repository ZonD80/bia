"""The brain fallback end to end: the real bia-agent (dev mode) with scripted cloud brains and a
fake telegram bus, no real accounts.

Brains on one mock server: GOOD always answers, BAD always fails ("RetryRequest: Empty
response", as Abacus RouteLLM did), FLAKY answers until the test breaks it. models.json lists
the brains in order: the first thinks, the others are the fallbacks.

1. dead at start (bia #11, 2026-12-15): models.json is [BAD (9 failures), BAD-2, GOOD,
   NOWHERE]: BAD's load check fails at boot and no brain is loaded. Checks: the agent falls back
   on its own (BAD again, BAD-2, then GOOD), GOOD gets the switch notice and answers the chat,
   models.json becomes [GOOD, BAD, BAD-2, NOWHERE] (model_back returns to BAD), BAD counts 10
   failures in a row and the notice offers deleting it.
2. dies mid-session: [FLAKY, GOOD]. FLAKY answers the first message; then it breaks, and the
   second message is answered by GOOD after the switch; models.json is [GOOD, FLAKY].
3. no brain answers: [FLAKY], broken after its first step: the agent itself tells root, once.
4. bllm: [BLLM, GOOD]: root's home computer answers (no key); when it is off, GOOD does.
5. update from 2.8.2: no models.json, only the old fmm.json (GOOD, enabled), fmm.prev.json
   (BAD-2), fmm.working.json ([BAD with 3 failures, GOOD]) and fmm.vendored.json (VEND).
   The agent folds them into models.json in fallback order [GOOD, BAD-2, BAD, VEND] with
   BAD's failures kept, renames the old files *.old, and GOOD answers.

  cargo build -p bia-agent
  python3 -I tests/integration/fallback-e2e.py <dir with bia-agent>
"""
import json, os, re, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

bins = sys.argv[1]

def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what, flush=True)
    if not cond:
        check.failed = True
check.failed = False

work = tempfile.mkdtemp(prefix="bia-fallback-e2e-work-")
reqlog = os.path.join(work, "requests.jsonl")
lock = threading.Lock()
st = {"flaky_ok": True, "said": {}, "enabled": False, "bllm_ok": True}

def content_of(m):
    c = m.get("content")
    if isinstance(c, list):
        return " ".join(b.get("text", "") for b in c if isinstance(b, dict))
    return c or ""

class LLM(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def sse(self, events):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for e in events:
            self.wfile.write(b"data: " + json.dumps(e).encode() + b"\n\n")
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()

    def fail(self):
        body = json.dumps({"error": {"message": "provider error: RetryRequest: Empty response"}}).encode()
        self.send_response(500)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(b'{"data": []}')

    BRAIN = None

    def do_POST(self):
        brain = self.BRAIN or self.path.strip("/").split("/")[0]
        n = int(self.headers.get("Content-Length", 0))
        body = json.loads(self.rfile.read(n) or b"{}")
        msgs = body.get("messages", [])
        all_text = "\n".join(content_of(m) for m in msgs)
        k = max([i for i, m in enumerate(msgs) if m.get("role") == "assistant"], default=-1)
        new = "\n".join(content_of(m) for m in msgs[k + 1:])
        last_user = next((content_of(m) for m in reversed(msgs) if m.get("role") == "user"), "")
        reflect = "REFLECT. Do not call tools." in last_user
        # a load test or a switch check only wants a short answer: no scripted call
        check_only = "[brain switch check]" in last_user or last_user.strip() == "Reply with the single word OK."
        ok = brain == "good" or (brain == "flaky" and st["flaky_ok"]) or (brain == "bllm" and st["bllm_ok"])
        with lock:
            open(reqlog, "a").write(json.dumps({"t": time.time(), "brain": brain, "ok": ok,
                                                "path": self.path, "model": body.get("model"),
                                                "auth": self.headers.get("Authorization"),
                                                "notice": "Brain switched to" in new,
                                                "new": new[-4000:]}) + "\n")
        if not ok:
            self.fail()
            return
        usage = {"prompt_tokens": len(all_text) // 4 + 1000, "completion_tokens": 5}
        call = None
        with lock:
            if not reflect and not check_only:
                if "booted" in all_text and not st["enabled"]:
                    st["enabled"] = True
                    call = {"path": "mcp/telegram", "enable": True}
                    if st.get("break_after_enable"):
                        st["flaky_ok"] = False
                if call is None:
                    for mark in re.findall(r"MSG-[A-Z]+", new):
                        if mark not in st["said"]:
                            st["said"][mark] = brain
                            call = {"call": "say", "arguments": {"identity": "Friend (5)", "channel": "telegram:5",
                                                                 "message": f"{mark}-REPLY from {brain}"}}
                            break
        if reflect:
            text = "REFLECTION category=summary\nreflection\nmock summary\nEND"
            self.sse([{"choices": [{"delta": {"content": text}, "finish_reason": None}]},
                      {"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": usage}])
        elif call:
            self.sse([{"choices": [{"delta": {"tool_calls": [{"index": 0, "id": f"c{time.time_ns()}", "function": {"name": "discover", "arguments": json.dumps(call)}}]}, "finish_reason": None}]},
                      {"choices": [{"delta": {}, "finish_reason": "tool_calls"}], "usage": usage}])
        else:
            self.sse([{"choices": [{"delta": {"content": "ok"}, "finish_reason": None}]},
                      {"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": usage}])

srv = ThreadingHTTPServer(("127.0.0.1", 0), LLM)
threading.Thread(target=srv.serve_forever, daemon=True).start()
port = srv.server_address[1]

# stands in for the web MCP's bllm proxy (the home computer's model) on 127.0.0.1:<BIA_BLLM_PORT>
class Home(LLM):
    BRAIN = "bllm"

home_srv = ThreadingHTTPServer(("127.0.0.1", 0), Home)
threading.Thread(target=home_srv.serve_forever, daemon=True).start()
BLLM_PORT = home_srv.server_address[1]

def brain(name, key=None):
    return {"provider": "openai", "api": "openai", "api_key": key or f"key-{name}", "model": f"mock-{name}",
            "base_url": f"http://127.0.0.1:{port}/{name}/v1", "ctx": 64000}

def models_in(state):
    return (jload(os.path.join(state, "models.json")) or {}).get("models", [])

# ---- the fake telegram MCP: MSG-ONE at start, MSG-TWO once the trigger file appears ----
FAKE = r'''#!/usr/bin/env python3
import json, os, sys, threading, time
SENDS = open(os.environ["SENDLOG"], "a", buffering=1)
lock = threading.Lock()
def out(v):
    with lock:
        sys.stdout.write(json.dumps(v) + "\n"); sys.stdout.flush()
seq = [0]
WHO, CHAT = os.environ["WHO"], os.environ["CHAT"]
def msg(text):
    seq[0] += 1
    out({"jsonrpc": "2.0", "method": "notifications/message", "params": {"level": "info", "data": {
        "t": "inbound", "identity": WHO, "channel": CHAT, "id": str(1000 + seq[0]),
        "message": text, "issued": int(time.time()), "sender": CHAT}}})
def script():
    time.sleep(2)
    msg("MSG-ONE hello, are you there?")
    while not os.path.exists(os.environ["TRIGGER"]):
        time.sleep(0.5)
    msg("MSG-TWO and now?")
sent = [5000]
for line in sys.stdin:
    req = json.loads(line)
    m, rid = req.get("method"), req.get("id")
    if rid is None:
        continue
    if m == "initialize":
        out({"jsonrpc": "2.0", "id": rid, "result": {"protocolVersion": "2024-11-05", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake-telegram", "version": "0"}}})
    elif m == "tools/list":
        tools = [{"name": n, "description": n, "inputSchema": {"type": "object", "properties": {}}} for n in ("restore", "send", "read", "typing")]
        out({"jsonrpc": "2.0", "id": rid, "result": {"tools": tools}})
    elif m == "tools/call":
        p = req.get("params") or {}
        text = "ok"
        if p.get("name") == "send":
            sent[0] += 1
            SENDS.write(json.dumps({"t": time.time(), **(p.get("arguments") or {})}) + "\n")
            text = f"sent message_id={sent[0]}"
        out({"jsonrpc": "2.0", "id": rid, "result": {"content": [{"type": "text", "text": text}]}})
        if p.get("name") == "restore":
            threading.Thread(target=script, daemon=True).start()
    else:
        out({"jsonrpc": "2.0", "id": rid, "result": {}})
'''

def setup(name, models, who="Friend (5)", chat="telegram:5", old=None):
    vol = tempfile.mkdtemp(prefix=f"bia-fallback-e2e-{name}-")
    state = os.path.join(vol, "files", "state")
    os.makedirs(state)
    sendlog = os.path.join(work, f"{name}-sends.jsonl")
    trigger = os.path.join(work, f"{name}-trigger")
    mcp_dir = os.path.join(vol, "MCPs", "telegram")
    os.makedirs(mcp_dir)
    open(os.path.join(mcp_dir, "fake.py"), "w").write(FAKE)
    os.chmod(os.path.join(mcp_dir, "fake.py"), 0o755)
    json.dump({"name": "telegram", "version": "0", "description": "fake telegram", "command": "fake.py",
               "boot_tool": "restore", "env": {"SENDLOG": sendlog, "TRIGGER": trigger, "WHO": who, "CHAT": chat}},
              open(os.path.join(mcp_dir, "mcp.json"), "w"))
    if models is not None:
        json.dump({"models": models}, open(os.path.join(state, "models.json"), "w"))
    for fname, content in (old or {}).items():
        json.dump(content, open(os.path.join(state, fname), "w"))
    json.dump({"name": "Milo", "gender": "male"}, open(os.path.join(state, "self.json"), "w"))
    json.dump({"contacts": [
        {"id": "boss", "name": "Boss", "trust": "root", "channels": ["telegram:1"]},
        {"id": "friend", "name": "Friend", "trust": "normal", "channels": ["telegram:5"]},
    ]}, open(os.path.join(state, "addressbook.json"), "w"))
    return vol, state, sendlog, trigger

def start(vol, name):
    log = os.path.join(work, f"{name}-agent.log")
    p = subprocess.Popen([os.path.join(bins, "bia-agent"), "--volume", vol], stdin=subprocess.PIPE,
                         stdout=open(log, "w"), stderr=subprocess.STDOUT, cwd=vol,
                         env=dict(os.environ, NO_COLOR="1", BIA_BLLM_PORT=str(BLLM_PORT)))
    return p, log

def stop(p):
    p.terminate()
    try:
        p.wait(10)
    except subprocess.TimeoutExpired:
        p.kill()

def sends(path):
    return [json.loads(l) for l in open(path)] if os.path.exists(path) else []

def wait_for(cond, secs, p):
    end = time.time() + secs
    while time.time() < end and p.poll() is None:
        if cond():
            return True
        time.sleep(0.5)
    return cond()

def reqs():
    return [json.loads(l) for l in open(reqlog)] if os.path.exists(reqlog) else []

def jload(path):
    try:
        return json.load(open(path))
    except (OSError, ValueError):
        return None

def tail(log):
    print("agent log tail:")
    print("".join(open(log, errors="replace").readlines()[-60:]))

# ---- 1. dead at start ----
print("1. the brain fails its check at start; the third in models.json is good")
GOOD, BAD = brain("good"), brain("bad")
BAD2 = brain("bad", "key-bad-2") | {"model": "mock-bad-2"}
NOWHERE = {**brain("nowhere"), "base_url": "http://127.0.0.1:9/v1"}
vol, state, sendlog, _ = setup("dead", [BAD | {"fails": 9}, BAD2, GOOD, NOWHERE])
t0 = time.time()
p, log = start(vol, "dead")
ok = wait_for(lambda: any("MSG-ONE-REPLY" in str(s.get("text", "")) for s in sends(sendlog)), 240, p)
took = time.time() - t0
stop(p)
check(ok, f"the chat got an answer without anyone at the console ({took:.0f}s)")
check(any(s.get("chat_id") == "5" and "from good" in str(s.get("text", "")) for s in sends(sendlog)), "GOOD answered it")
note = next((r["new"] for r in reqs() if r["brain"] == "good" and r["notice"]), "")
check("Brain switched to #3 openai/mock-good: the brain openai/mock-bad stopped working" in note
      and "its check failed: HTTP 500" in note and "Empty response" in note and "Now answering: openai/mock-good" in note and "Tell root" in note,
      f"GOOD got the system notice: failed brain, error, new brain, tell root ({note[-300:]!r})")
m = models_in(state)
check([e.get("model") for e in m] == ["mock-good", "mock-bad", "mock-bad-2", "mock-nowhere"],
      f"models.json: GOOD first, the failed brain second (model_back returns to it), the rest in order ({[e.get('model') for e in m]})")
check(len(m) == 4 and m[1].get("fails") == 10 and "Empty response" in m[1].get("last_error", ""), f"its failures in a row are counted, with the last error ({m[1:2] and {k: m[1].get(k) for k in ('fails', 'last_error')}})")
check(len(m) == 4 and m[0].get("worked_at", 0) > 0 and not m[0].get("fails"), "GOOD is marked as answering")
check("Brains that keep failing: #2 openai/mock-bad (10 failures in a row" in note and "model_delete" in note,
      "at 10 failures the notice tells bia to offer root deleting it")
check(oct(os.stat(os.path.join(state, "models.json")).st_mode & 0o777) == "0o600", "models.json is 0600")
text = open(log, errors="replace").read()
check("switched to #3 openai/mock-good" in text, "the console names the brain that took over")
if check.failed:
    tail(log)

# ---- 2. dies mid-session ----
print("2. the brain dies mid-session")
failed_before = check.failed
open(reqlog, "w").close()
st["enabled"] = False
st["said"] = {}
FLAKY = brain("flaky")
vol, state, sendlog, trigger = setup("flaky", [FLAKY, GOOD])
p, log = start(vol, "flaky")
ok1 = wait_for(lambda: any("MSG-ONE-REPLY" in str(s.get("text", "")) for s in sends(sendlog)), 90, p)
check(ok1 and any("MSG-ONE-REPLY from flaky" in str(s.get("text", "")) for s in sends(sendlog)), "FLAKY answered the first message")
st["flaky_ok"] = False
open(trigger, "w").close()
ok2 = wait_for(lambda: any("MSG-TWO-REPLY" in str(s.get("text", "")) for s in sends(sendlog)), 120, p)
stop(p)
check(ok2 and any("MSG-TWO-REPLY from good" in str(s.get("text", "")) for s in sends(sendlog)), "after FLAKY broke, GOOD answered the second message")
check([e.get("model") for e in models_in(state)] == ["mock-good", "mock-flaky"], f"models.json is [GOOD, FLAKY] ({[e.get('model') for e in models_in(state)]})")
note = next((r["new"] for r in reqs() if r["brain"] == "good" and r["notice"]), "")
check("Brain switched to #2 openai/mock-good: the brain openai/mock-flaky stopped working" in note
      and "RetryRequest: Empty response" in note and "Now answering: openai/mock-good" in note and "Tell root" in note,
      f"the system notice names the failed brain, the error and the new one, and says to tell root ({note[-300:]!r})")
if check.failed and not failed_before:
    tail(log)

# ---- 3. no brain answers at all ----
print("3. no brain answers at all: the agent itself tells root, once")
failed_before = check.failed
open(reqlog, "w").close()
st["enabled"] = False
st["said"] = {}
st["flaky_ok"], st["break_after_enable"] = True, True
vol, state, sendlog, trigger = setup("none", [FLAKY], who="Boss (1)", chat="telegram:1")
p, log = start(vol, "none")
told = lambda: [x for x in sends(sendlog) if x.get("chat_id") == "1" and "no brain answers" in str(x.get("text", ""))]
ok = wait_for(lambda: told(), 240, p)
check(ok, "root got the agent's own message in the chat root wrote from")
t = str(told()[0].get("text", "")) if ok else ""
check("openai/mock-flaky fails" in t and "Empty response" in t and "/model" in t, f"it names the brain, its error and the fix ({t!r})")
open(trigger, "w").close()
wait_for(lambda: "brain: none answered in 3 rounds" in open(log, errors="replace").read().split("MSG-TWO")[-1], 240, p)
stop(p)
check(len(told()) == 1, f"only once per outage, though a second message failed too ({len(told())})")
check(not any(r["ok"] for r in reqs() if "MSG-" in r["new"]), "no brain answered the messages")
if check.failed:
    tail(log)

# ---- 4. bllm: the home computer's model; it goes off ----
print("4. provider bllm (no key) thinks on the home computer; when it is off, the next brain answers")
failed_before = check.failed
open(reqlog, "w").close()
st["enabled"] = False
st["said"] = {}
st["break_after_enable"] = False
BLLM = {"provider": "bllm", "model": "default", "ctx": 32000}
vol, state, sendlog, trigger = setup("bllm", [BLLM, GOOD])
p, log = start(vol, "bllm")
ok1 = wait_for(lambda: any("MSG-ONE-REPLY" in str(s.get("text", "")) for s in sends(sendlog)), 90, p)
check(ok1 and any("MSG-ONE-REPLY from bllm" in str(s.get("text", "")) for s in sends(sendlog)), "the home computer's model answered (no key needed, no local GGUF)")
hr = [r for r in reqs() if r["brain"] == "bllm"]
check(bool(hr) and all(r["path"] == "/v1/chat/completions" and r["model"] == "default" for r in hr),
      f"requests go to 127.0.0.1:<bllm port>/v1/chat/completions, model left to the home side ({hr and {k: hr[0][k] for k in ('path', 'model')}})")
st["bllm_ok"] = False
open(trigger, "w").close()
ok2 = wait_for(lambda: any("MSG-TWO-REPLY" in str(s.get("text", "")) for s in sends(sendlog)), 120, p)
stop(p)
check(ok2 and any("MSG-TWO-REPLY from good" in str(s.get("text", "")) for s in sends(sendlog)), "home computer off: the next brain answered")
m = models_in(state)
check([e.get("provider") for e in m] == ["openai", "bllm"], f"models.json: GOOD first, bllm second: model_back returns to it ({[e.get('provider') for e in m]})")
if check.failed and not failed_before:
    tail(log)

# ---- 5. a 2.8.2 bia's old brain files ----
print("5. updated from 2.8.2: the old fmm*.json files become models.json")
failed_before = check.failed
open(reqlog, "w").close()
st["enabled"] = False
st["said"] = {}
st["bllm_ok"] = True
old = lambda b: {k: v for k, v in b.items() if k != "api"} | {"enabled": True}
VEND = brain("vend")
vol, state, sendlog, trigger = setup("old", None, old={
    "fmm.json": old(GOOD),
    "fmm.prev.json": old(BAD2),
    "fmm.working.json": [{"at": 100, "config": old(BAD), "fails": 3, "last_error": "HTTP 500 old", "failed_at": 90},
                         {"at": 200, "config": old(GOOD)}],
    "fmm.vendored.json": old(VEND),
})
p, log = start(vol, "old")
ok = wait_for(lambda: any("MSG-ONE-REPLY" in str(s.get("text", "")) for s in sends(sendlog)), 90, p)
stop(p)
check(ok and any("MSG-ONE-REPLY from good" in str(s.get("text", "")) for s in sends(sendlog)), "GOOD (the old fmm.json) answered")
m = models_in(state)
check([e.get("model") for e in m] == ["mock-good", "mock-bad-2", "mock-bad", "mock-vend"],
      f"models.json in fallback order: fmm.json, prev, working, vendored ({[e.get('model') for e in m]})")
bad = next((e for e in m if e.get("model") == "mock-bad"), {})
check(bad.get("fails") == 3 and bad.get("last_error") == "HTTP 500 old", f"failures from fmm.working.json kept ({ {k: bad.get(k) for k in ('fails', 'last_error')} })")
check(all(e.get("api") == "openai" and e.get("api_key") for e in m), "every entry has its API and key")
names = sorted(os.listdir(state))
check(not any(n.startswith("fmm") and n.endswith(".json") for n in names) and "fmm.json.old" in names,
      f"old files renamed *.old ({[n for n in names if n.startswith('fmm')]})")
check(oct(os.stat(os.path.join(state, "models.json")).st_mode & 0o777) == "0o600", "models.json is 0600")
if check.failed and not failed_before:
    tail(log)

if check.failed:
    print(f"logs: {work}")
    sys.exit(1)
print("all fallback checks passed")
