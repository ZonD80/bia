"""The brain fallback end to end: the real bia-agent (dev mode) with scripted cloud brains and a
fake telegram bus, no real accounts.

Three brains on one mock server: GOOD always answers, BAD always fails ("RetryRequest: Empty
response", as Abacus RouteLLM did), FLAKY answers until the test breaks it.

1. dead at start (bia #11, 2026-12-15): fmm.json is BAD, so its load check fails at boot and
   no brain is loaded; fmm.prev.json is another bad brain, fmm.vendored.json points nowhere;
   only fmm.working.json still lists GOOD (it answered before). Checks: the agent falls back
   on its own, GOOD gets the switch notice and answers the chat, fmm.json becomes GOOD and
   fmm.prev.json BAD, and fmm.working.json now starts with GOOD.
2. dies mid-session: fmm.json is FLAKY (also the vendored copy) and fmm.working.json lists
   GOOD from before. FLAKY answers the first message and goes to the top of fmm.working.json;
   then it breaks, and the second message is answered by GOOD after the switch.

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
st = {"flaky_ok": True, "said": {}, "enabled": False}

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

    def do_POST(self):
        brain = self.path.strip("/").split("/")[0]
        n = int(self.headers.get("Content-Length", 0))
        body = json.loads(self.rfile.read(n) or b"{}")
        msgs = body.get("messages", [])
        all_text = "\n".join(content_of(m) for m in msgs)
        k = max([i for i, m in enumerate(msgs) if m.get("role") == "assistant"], default=-1)
        new = "\n".join(content_of(m) for m in msgs[k + 1:])
        last_user = next((content_of(m) for m in reversed(msgs) if m.get("role") == "user"), "")
        reflect = "REFLECT. Do not call tools." in last_user
        # a load test or a switch check only wants a short answer: no scripted call
        check_only = "[FMM switch check]" in last_user or last_user.strip() == "Reply with the single word OK."
        ok = brain == "good" or (brain == "flaky" and st["flaky_ok"])
        with lock:
            open(reqlog, "a").write(json.dumps({"t": time.time(), "brain": brain, "ok": ok,
                                                "notice": "Brain switched to the" in new,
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

def brain(name, key=None):
    return {"provider": "openai", "api_key": key or f"key-{name}", "model": f"mock-{name}",
            "base_url": f"http://127.0.0.1:{port}/{name}/v1", "enabled": True, "ctx": 64000}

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

def setup(name, fmm, prev=None, vendored=None, working=(), who="Friend (5)", chat="telegram:5"):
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
    # the vendored copy first: the agent keeps the first fmm.json it sees as vendored
    json.dump(vendored or fmm, open(os.path.join(state, "fmm.vendored.json"), "w"))
    json.dump(fmm, open(os.path.join(state, "fmm.json"), "w"))
    if prev:
        json.dump(prev, open(os.path.join(state, "fmm.prev.json"), "w"))
    if working:
        json.dump([c if "config" in c else {"at": 1, "config": c} for c in working], open(os.path.join(state, "fmm.working.json"), "w"))
    json.dump({"name": "Milo", "gender": "male"}, open(os.path.join(state, "self.json"), "w"))
    json.dump({"contacts": [
        {"id": "boss", "name": "Boss", "trust": "root", "channels": ["telegram:1"]},
        {"id": "friend", "name": "Friend", "trust": "normal", "channels": ["telegram:5"]},
    ]}, open(os.path.join(state, "addressbook.json"), "w"))
    return vol, state, sendlog, trigger

def start(vol, name):
    log = os.path.join(work, f"{name}-agent.log")
    p = subprocess.Popen([os.path.join(bins, "bia-agent"), "--volume", vol], stdin=subprocess.PIPE,
                         stdout=open(log, "w"), stderr=subprocess.STDOUT, cwd=vol, env=dict(os.environ, NO_COLOR="1"))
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
print("1. the main brain fails its check at start; only fmm.working.json knows a good one")
GOOD, BAD = brain("good"), brain("bad")
vol, state, sendlog, _ = setup("dead", BAD, prev=brain("bad", "key-bad-2") | {"model": "mock-bad-2"},
                               vendored={**brain("nowhere"), "base_url": "http://127.0.0.1:9/v1"},
                               working=[{"at": 1, "config": BAD, "fails": 9}, GOOD])
t0 = time.time()
p, log = start(vol, "dead")
ok = wait_for(lambda: any("MSG-ONE-REPLY" in str(s.get("text", "")) for s in sends(sendlog)), 240, p)
took = time.time() - t0
stop(p)
check(ok, f"the chat got an answer without anyone at the console ({took:.0f}s)")
check(any(s.get("chat_id") == "5" and "from good" in str(s.get("text", "")) for s in sends(sendlog)), "GOOD answered it")
note = next((r["new"] for r in reqs() if r["brain"] == "good" and r["notice"]), "")
check("Brain switched to the earlier working #2 configuration: the main brain openai/mock-bad stopped working" in note
      and "its check failed: HTTP 500" in note and "Empty response" in note and "Now answering: cloud brain openai/mock-good" in note and "Tell root" in note,
      f"GOOD got the system notice: failed brain, error, new brain, tell root ({note[-300:]!r})")
check((jload(os.path.join(state, "fmm.json")) or {}).get("model") == "mock-good", "fmm.json is GOOD now")
check((jload(os.path.join(state, "fmm.prev.json")) or {}).get("model") == "mock-bad", "fmm.prev.json is the failed brain (fmm_back returns to it)")
w = jload(os.path.join(state, "fmm.working.json")) or []
check(bool(w) and w[0]["config"].get("model") == "mock-good", "GOOD is at the top of fmm.working.json")
check([e["config"].get("model") for e in w] == ["mock-good", "mock-bad"], f"the failed brain stays in the list: every brain that worked is kept ({[e['config'].get('model') for e in w]})")
check(len(w) == 2 and w[1].get("fails") == 10 and "Empty response" in w[1].get("last_error", ""), f"its failures in a row are counted, with the last error ({w[1:] and {k: w[1].get(k) for k in ('fails', 'last_error')}})")
check("Saved brains that keep failing: #2 openai/mock-bad (10 failures in a row" in note and "fmm_brain_delete" in note,
      "at 10 failures the notice tells bia to offer root deleting it")
check(oct(os.stat(os.path.join(state, "fmm.working.json")).st_mode & 0o777) == "0o600", "fmm.working.json is 0600")
text = open(log, errors="replace").read()
check("switched to the earlier working #2 brain" in text, "the console names the earlier working brain")
if check.failed:
    tail(log)

# ---- 2. dies mid-session ----
print("2. the brain dies mid-session")
failed_before = check.failed
open(reqlog, "w").close()
st["enabled"] = False
st["said"] = {}
FLAKY = brain("flaky")
vol, state, sendlog, trigger = setup("flaky", FLAKY, working=[GOOD])
p, log = start(vol, "flaky")
ok1 = wait_for(lambda: any("MSG-ONE-REPLY" in str(s.get("text", "")) for s in sends(sendlog)), 90, p)
check(ok1 and any("MSG-ONE-REPLY from flaky" in str(s.get("text", "")) for s in sends(sendlog)), "FLAKY answered the first message")
w = jload(os.path.join(state, "fmm.working.json")) or []
check([e["config"].get("model") for e in w] == ["mock-flaky", "mock-good"], f"FLAKY went to the top of fmm.working.json ({[e['config'].get('model') for e in w]})")
st["flaky_ok"] = False
open(trigger, "w").close()
ok2 = wait_for(lambda: any("MSG-TWO-REPLY" in str(s.get("text", "")) for s in sends(sendlog)), 120, p)
stop(p)
check(ok2 and any("MSG-TWO-REPLY from good" in str(s.get("text", "")) for s in sends(sendlog)), "after FLAKY broke, GOOD answered the second message")
check((jload(os.path.join(state, "fmm.json")) or {}).get("model") == "mock-good", "fmm.json is GOOD now")
note = next((r["new"] for r in reqs() if r["brain"] == "good" and r["notice"]), "")
check("Brain switched to the earlier working #2 configuration: the main brain openai/mock-flaky stopped working" in note
      and "RetryRequest: Empty response" in note and "Now answering: cloud brain openai/mock-good" in note and "Tell root" in note,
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
vol, state, sendlog, trigger = setup("none", FLAKY, who="Boss (1)", chat="telegram:1")
p, log = start(vol, "none")
told = lambda: [x for x in sends(sendlog) if x.get("chat_id") == "1" and "no brain answers" in str(x.get("text", ""))]
ok = wait_for(lambda: told(), 240, p)
check(ok, "root got the agent's own message in the chat root wrote from")
t = str(told()[0].get("text", "")) if ok else ""
check("openai/mock-flaky fails" in t and "Empty response" in t and "/fmm" in t, f"it names the brain, its error and the fix ({t!r})")
open(trigger, "w").close()
wait_for(lambda: "FMM: no brain answered in 3 rounds" in open(log, errors="replace").read().split("MSG-TWO")[-1], 240, p)
stop(p)
check(len(told()) == 1, f"only once per outage, though a second message failed too ({len(told())})")
check(not any(r["ok"] for r in reqs() if "MSG-" in r["new"]), "no brain answered the messages")
if check.failed:
    tail(log)

if check.failed:
    print(f"logs: {work}")
    sys.exit(1)
print("all fallback checks passed")
