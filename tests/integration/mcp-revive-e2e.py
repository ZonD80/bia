#!/usr/bin/env python3
"""A dead MCP comes back by itself, end to end: the real bia-agent (dev mode, a scripted model that
only says ok) with the real web MCP and a fake one that dies as soon as it has started.

- the web server, killed (signal 9) while bia is idle, answers again within seconds with no message
  to wake bia, twice in a row;
- killed while the model is busy with a long task, it is back at the task's next step;
- the log says why it died;
- a phone linked while bia runs (files/phone/link.json appears) starts the phone MCP by itself;
- an MCP that keeps dying is tried less and less often, and bia stays up.

  cargo build -p bia-agent -p bia-mcp-web
  python3 -I tests/integration/mcp-revive-e2e.py <dir with bia-agent and bia-mcp-web>      (about 60 s)
"""
import http.client, json, os, shutil, signal, ssl, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

bins, failed, PORT = sys.argv[1], [], 18460


def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what, flush=True)
    if not cond:
        failed.append(what)


busy = {"until": 0, "steps": 0}


class LLM(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if time.time() < busy["until"]:  # a long task: a tool call every two seconds
            busy["steps"] += 1
            time.sleep(2)
            call = {"path": "calendar", "enable": True}
            d = {"tool_calls": [{"index": 0, "id": f"c{time.time()}", "function": {"name": "discover", "arguments": json.dumps(call)}}]}
            evs = [{"choices": [{"delta": d, "finish_reason": None}]}, {"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}]
        else:
            evs = [{"choices": [{"delta": {"content": "ok"}, "finish_reason": None}]}, {"choices": [{"delta": {}, "finish_reason": "stop"}]}]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write("".join(f"data: {json.dumps(e)}\n\n" for e in evs).encode() + b"data: [DONE]\n\n")


srv = ThreadingHTTPServer(("127.0.0.1", 0), LLM)
threading.Thread(target=srv.serve_forever, daemon=True).start()

vol = tempfile.mkdtemp(prefix="bia-revive-e2e-")
state = f"{vol}/files/state"
os.makedirs(state)
os.makedirs(f"{vol}/MCPs/web")
os.makedirs(f"{vol}/files/telegram")
open(f"{vol}/files/telegram/ferogram.session", "w").close()  # a login on disk: started at boot
os.makedirs(f"{vol}/MCPs/telegram")
shutil.copy(f"{bins}/bia-mcp-web", f"{vol}/MCPs/web/bia-mcp-web")
json.dump({"name": "web", "version": "0", "description": "web", "command": "bia-mcp-web", "boot_tool": "restore",
           "env": {"BIA_WEB_PORT": str(PORT), "BIA_WEB_HTTP_PORT": "0", "BIA_FILES": f"{vol}/files"}}, open(f"{vol}/MCPs/web/mcp.json", "w"))
with open(f"{vol}/MCPs/telegram/run.py", "w") as f:
    f.write(f"""#!/usr/bin/env python3
import json, sys, time
open({vol!r} + "/starts", "a").write(str(time.time()) + "\\n")
for line in sys.stdin:
    r = json.loads(line)
    if r.get("id") is None: continue
    res = {{"tools": [{{"name": "x", "description": "x", "inputSchema": {{"type": "object"}}}}]}} if r["method"] == "tools/list" else {{}}
    print(json.dumps({{"jsonrpc": "2.0", "id": r["id"], "result": res}}), flush=True)
    if r["method"] == "tools/call" or len(open({vol!r} + "/starts").readlines()) > 1: time.sleep(.2); sys.exit(3)
""")
os.chmod(f"{vol}/MCPs/telegram/run.py", 0o755)
json.dump({"name": "telegram", "version": "0", "description": "dies", "command": "run.py", "boot_tool": "x"}, open(f"{vol}/MCPs/telegram/mcp.json", "w"))
os.makedirs(f"{vol}/MCPs/phone")
with open(f"{vol}/MCPs/phone/run.py", "w") as f:
    f.write(f"""#!/usr/bin/env python3
import json, sys
open({vol!r} + "/phone-starts", "a").write("x")
for line in sys.stdin:
    r = json.loads(line)
    if r.get("id") is None: continue
    res = {{"tools": [{{"name": "send", "description": "x", "inputSchema": {{"type": "object"}}}}]}} if r["method"] == "tools/list" else {{}}
    print(json.dumps({{"jsonrpc": "2.0", "id": r["id"], "result": res}}), flush=True)
""")
os.chmod(f"{vol}/MCPs/phone/run.py", 0o755)
json.dump({"name": "phone", "version": "0", "description": "phone line", "command": "run.py"}, open(f"{vol}/MCPs/phone/mcp.json", "w"))
json.dump({"provider": "openai", "api_key": "mock-key", "model": "mock", "base_url": f"http://127.0.0.1:{srv.server_address[1]}/v1", "enabled": True, "ctx": 64000}, open(f"{state}/models.json", "w"))
json.dump({"name": "Milo"}, open(f"{state}/self.json", "w"))
log = f"{vol}/agent.log"
agent = subprocess.Popen([f"{bins}/bia-agent", "--volume", vol], stdin=subprocess.PIPE, stdout=open(log, "w"), stderr=subprocess.STDOUT, cwd=vol, env=dict(os.environ, NO_COLOR="1"))
nov = ssl.create_default_context()
nov.check_hostname, nov.verify_mode = False, ssl.CERT_NONE


def up():
    try:
        c = http.client.HTTPSConnection("127.0.0.1", PORT, context=nov, timeout=3)
        c.request("GET", "/v1/whoami")
        return c.getresponse().status == 401
    except OSError:
        return False


def web_pid():
    for p in os.listdir("/proc"):
        try:
            if p.isdigit() and os.readlink(f"/proc/{p}/exe").startswith(f"{vol}/MCPs/web/"):
                return int(p)
        except OSError:
            pass


def back(secs):
    """Seconds until the web server answers again, or None."""
    t = time.time()
    while time.time() - t < secs:
        if up():
            return time.time() - t
        time.sleep(0.1)


try:
    check(back(30) is not None, "the web server is up")
    time.sleep(6)  # the boot notice is answered: bia is idle
    for n, limit in ((1, 8), (2, 12)):
        old = web_pid()
        os.kill(old, signal.SIGKILL)
        time.sleep(0.2)
        s = back(limit)
        check(s is not None and web_pid() != old, f"killed while bia is idle ({n}): " + (f"back after {s:.1f} s" if s is not None else f"still down after {limit} s"))
    text = open(log, errors="replace").read()
    check("MCP web restarted: killed (signal 9" in text, "the log says why")
    starts = lambda: os.path.getsize(f"{vol}/phone-starts") if os.path.exists(f"{vol}/phone-starts") else 0
    check(starts() == 0, "no phone linked: no phone MCP")
    os.makedirs(f"{vol}/files/phone")
    open(f"{vol}/files/phone/link.json", "w").write('{"url": "http://127.0.0.1:1", "token": "t", "remote": true}')
    t0 = time.time()
    while not starts() and time.time() - t0 < 10:
        time.sleep(0.1)
    check(starts() == 1, f"a phone linked while bia is idle: its MCP starts ({time.time() - t0:.1f} s)")
    os.utime(f"{vol}/files/phone/link.json", (1, 1))  # written again (the web server restarted)
    busy["until"] = time.time() + 14
    agent.stdin.write(b"do something long\n")
    agent.stdin.flush()
    time.sleep(3)
    os.kill(web_pid(), signal.SIGKILL)
    time.sleep(0.2)
    s = back(12)
    check(s is not None and time.time() < busy["until"] and busy["steps"] > 1, "killed during a long task: " + (f"back after {s:.1f} s, before the task ends" if s is not None else "still down"))
    time.sleep(8)
    t = [float(x) for x in open(f"{vol}/starts")]
    gaps = [b - a for a, b in zip(t, t[1:])]
    check(3 <= len(t) <= 9 and gaps[-1] > gaps[1], f"an MCP that keeps dying: {len(t)} starts, gaps " + ", ".join(f"{g:.0f}" for g in gaps) + " s")
    check(starts() == 1, "and only once")
    check(agent.poll() is None and up(), "bia and the web server are still up")
finally:
    agent.kill()
    p = web_pid()
    if p:
        os.kill(p, signal.SIGKILL)
    if failed:
        print("--- agent log\n" + open(log, errors="replace").read()[-3000:])
    shutil.rmtree(vol, ignore_errors=True)
print("RESULT", "FAILED" if failed else "PASSED")
sys.exit(1 if failed else 0)
