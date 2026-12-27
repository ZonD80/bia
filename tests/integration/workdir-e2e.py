"""Where bia's shell commands start: the real bia-agent (dev mode) with a scripted model.

Each command, from the bash tool and from a schedule, starts in a new empty folder outside bia's
home, so `rm -rf …/files/tmp/sc *` (the stray space that once deleted a bia's secrets, MCPs and
memory) deletes nothing else. Files left there are named in the result; cwd still works.

  cargo build -p bia-agent
  python3 -I tests/integration/workdir-e2e.py <dir with bia-agent>      (as root)
"""
import json, os, re, subprocess, sys, tempfile, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

bins = sys.argv[1]
failed = []

def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what, flush=True)
    if not cond:
        failed.append(what)

vol = tempfile.mkdtemp(prefix="bia-workdir-e2e-")
state, tmp = f"{vol}/files/state", f"{vol}/files/tmp"
os.makedirs(state), os.makedirs(tmp), os.makedirs(f"{vol}/project")
keep = [f"{vol}/secrets", f"{vol}/rules.md"]
for f in keep + [f"{tmp}/sc"]:
    open(f, "w").write("x")

# the accident; it runs only in a folder of its own, so a broken build cannot delete anything here
RM = f"case $PWD in */bia-cwd/*) rm -rf {tmp}/sc *;; esac"
steps = [
    ("bash", {"command": f"echo at=$PWD n=$(ls -A | wc -l); {RM}; echo mark-one"}),
    ("bash", {"command": "echo at=$PWD n=$(ls -A | wc -l); echo x > out.csv; echo mark-two"}),
    ("bash", {"command": "echo at=$PWD; echo mark-three", "cwd": f"{vol}/project"}),
    ("schedule_create", {"title": "clean", "at": "in 2s", "user": "root", "command": f"echo at=$PWD n=$(ls -A | wc -l); {RM}; echo mark-four > {vol}/four; echo $PWD >> {vol}/four"}),
]
st = {"next": 0, "n": 0}
seen = []
lock = threading.Lock()

def content_of(m):
    c = m.get("content")
    return " ".join(b.get("text", "") for b in c if isinstance(b, dict)) if isinstance(c, list) else c or ""

class LLM(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        text = "\n".join(content_of(m) for m in body.get("messages", []) if m.get("role") != "system")
        call = None
        with lock:
            st["n"] += 1
            seen.append(text)
            i = st["next"]
            if i == 0:  # not at the brain check before the boot notice
                done = "system booted" in text
            else:  # the command before has answered
                mark = ("mark-one", "mark-two", "mark-three", None)[i - 1]
                done = bool(mark) and re.search(r"exit 0\nat=[^|]*" + mark, text) is not None
            if done:
                name, args = steps[st["next"]]
                st["next"] += 1
                call = {"call": name, "arguments": args}
            n = st["n"]
        if call:
            delta, why = {"tool_calls": [{"index": 0, "id": f"c{n}", "function": {"name": "discover", "arguments": json.dumps(call)}}]}, "tool_calls"
        else:
            delta, why = {"content": "ok"}, "stop"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for e in ({"choices": [{"delta": delta, "finish_reason": None}]},
                  {"choices": [{"delta": {}, "finish_reason": why}], "usage": {"prompt_tokens": 3000, "completion_tokens": 5}}):
            self.wfile.write(b"data: " + json.dumps(e).encode() + b"\n\n")
        self.wfile.write(b"data: [DONE]\n\n")

srv = ThreadingHTTPServer(("127.0.0.1", 0), LLM)
threading.Thread(target=srv.serve_forever, daemon=True).start()
json.dump({"provider": "openai", "api_key": "mock-key", "model": "mock", "base_url": f"http://127.0.0.1:{srv.server_address[1]}/v1",
           "enabled": True, "ctx": 64000}, open(f"{state}/models.json", "w"))
json.dump({"name": "Milo", "gender": "male"}, open(f"{state}/self.json", "w"))
log = f"{vol}-agent.log"
agent = subprocess.Popen([f"{bins}/bia-agent", "--volume", vol], stdin=subprocess.PIPE, stdout=open(log, "w"),
                         stderr=subprocess.STDOUT, cwd=vol, env=dict(os.environ, NO_COLOR="1"))
end = time.time() + 50
while time.time() < end and agent.poll() is None and not os.path.exists(f"{vol}/four"):
    time.sleep(0.5)
time.sleep(2)
agent.terminate()
try:
    agent.wait(10)
except subprocess.TimeoutExpired:
    agent.kill()

text = max(seen, key=len, default="")
def result(mark):
    m = re.search(r"exit 0\nat=(\S+)(?: n=(\d+))?\s+" + mark + r"([^|]*)", text)
    return m.groups() if m else ("", "", "")
one, two, three = result("mark-one"), result("mark-two"), result("mark-three")
check("/bia-cwd/" in one[0] and one[1] == "0", f"a command starts in an empty folder of its own ({one[:2]})")
check(all(os.path.exists(f) for f in keep), "a stray * in rm deletes nothing of bia's")
check(not os.path.exists(f"{tmp}/sc"), "and what it named by its full path is gone")
check(bool(one[0]) and not os.path.exists(one[0]), "its empty folder is gone after it")
check("/bia-cwd/" in two[0] and two[0] != one[0] and two[1] == "0", f"the next command gets another empty one ({two[:2]})")
check("files left in" in two[2] and "out.csv" in two[2] and os.path.exists(f"{two[0]}/out.csv"), "files left there stay, and the result names them")
check(three[0] == f"{vol}/project", f"cwd still chooses the folder ({three[0]})")
four = open(f"{vol}/four").read().split() if os.path.exists(f"{vol}/four") else []
check(len(four) == 2 and "/bia-cwd/" in four[1] and not os.path.exists(four[1]), f"a scheduled program too ({four})")
if failed:
    print("".join(open(log, errors="replace").readlines()[-50:]))
    sys.exit(1)
print("all workdir checks passed")
