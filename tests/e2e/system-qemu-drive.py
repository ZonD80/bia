#!/usr/bin/env python3
"""Boot tests/e2e/system-qemu.sh's stick and take it through the scenario. The model is a script
served here (the guest reaches this computer as 10.0.77.2; bia gives no links
to 10.0.2.x, QEMU's usual network): it calls bia's real tools one by one
and checks what they answer; this computer is the outside visitor of the share page.
Env: LE (dir with stick.img), ARCH, MEM, CPUS, TIMEOUT (minutes), MODEL=real (see the .sh)."""
import json, os, re, ssl, sys, threading, time, urllib.error, urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e_vm
from e2e_vm import LE, VM, stamp

REAL = os.environ.get("MODEL") == "real"
T = int(os.environ.get("TIMEOUT", "15")) * 60
WEB = 18447
e2e_vm.SHOW = re.compile(r"Kernel panic|bia-grow: growing|Ready for commands|dream task")
bad = []

def check(cond, what):
    print(f"{stamp()} " + ("  ok   " if cond else "  FAIL ") + what, flush=True)
    if not cond:
        bad.append(what)

def visit(method, url, body=None):
    path = re.sub(r"^https://[^/]+", "", url)
    c = ssl._create_unverified_context()
    try:
        with urllib.request.urlopen(urllib.request.Request(f"https://127.0.0.1:{WEB}{path}", data=body, method=method), context=c, timeout=20) as r:
            return r.status, r.read()
    except urllib.error.HTTPError as e:
        return e.code, e.read()

def bash(cmd, **a):
    return {"call": "bash", "arguments": {"command": cmd, "user": "root", **a}}
RM = "case $PWD in */bia-cwd/*) rm -rf /home/bia/files/tmp/sc *;; esac"
share = {}

def visitor(text):
    share["page"] = re.search(r"https://[^\s)]*/s/\w+", text).group(0)
    share["file"] = re.search(r"https://[^\s)]*/f/[^\s)]+", text).group(0)
    def go():
        s, b = visit("GET", share["page"]); check(s == 200 and b"<html" in b.lower(), f"a visitor without a key opens the share page ({s})")
        s, b = visit("GET", share["page"] + "/list"); check(s == 200 and b"report.txt" in b, f"it lists the file ({s})")
        s, b = visit("GET", share["file"]); check(s == 200 and b == b"for the visitor\n", f"the direct link downloads it ({s})")
        s, b = visit("GET", "/v1/status"); check(s == 401, f"nothing else is open to the visitor ({s})")
        s, b = visit("POST", share["page"] + "/up?name=reply.txt", b"from the visitor\n"); check(s == 200, f"the visitor uploads a file ({s})")
    threading.Thread(target=go, daemon=True).start()

def now_locked(_):
    a, b = visit("GET", share["file"])[0], visit("GET", share["page"] + "/list")[0]
    check((a, b) == (401, 401), f"signed_in_only=true shuts the visitor out at once ({a}, {b})")

def now_closed(_):
    a, b = visit("GET", share["file"])[0], visit("GET", share["page"] + "/list")[0]
    check((a, b) == (410, 410), f"after web_share_close both links are dead ({a}, {b})")

# (what the model calls, what must come back, what it proves, then)
STEPS = [
    (bash("mkdir -p /home/bia/MCPs/my-crm /home/bia/files/tmp /home/bia/files/notes; echo '480 clients' > /home/bia/MCPs/my-crm/db; echo n > /home/bia/files/notes/mine.md;"
          f" echo x > /home/bia/files/tmp/sc; echo at=$PWD n=$(ls -A | wc -l); {RM}; cat /home/bia/MCPs/my-crm/db; test -e /home/bia/files/tmp/sc || echo step-$((40+1))"),
     r"at=/var/tmp/bia-cwd/\S+ n=0\s+480 clients\s+step-41", "a root command starts in an empty folder; a stray * deletes nothing of bia's", None),
    ({"call": "schedule_create", "arguments": {"title": "clean", "at": "in 3s", "user": "root", "command": f"echo at=$PWD n=$(ls -A | wc -l) > /home/bia/files/sched; {RM}"}}, r"(?s).", "", None),
    (bash("sleep 20; cat /home/bia/files/sched /home/bia/MCPs/my-crm/db; ls -A /var/tmp/bia-cwd | wc -l; echo step-$((40+2))"),
     r"at=/var/tmp/bia-cwd/\S+ n=0\s+480 clients\s+1\s+step-42", "a scheduled program too; the used folders are gone", None),
    ({"path": "mcp/carry", "enable": True}, r"(?s).", "", None),
    ({"call": "carry_fold", "arguments": {"daily": True}}, r"/bia-archive/daily\.unfold-\d+\.tar\.gz\s+[\d.]+ \w+ gzip", "carry_fold(daily=true) writes the archive", None),
    (bash("rm -rf /home/bia/MCPs/my-crm /home/bia/files/notes; echo step-$((40+3))"), r"step-43", "", None),
    ({"call": "carry_fold", "arguments": {"daily": True}}, r"not replaced yet, you decide: .*MCPs/my-crm", "after an accident it stops and leaves the decision to bia", None),
    (bash("mkdir x; tar -xzf /bia-archive/daily.*.tar.gz -C x home/bia/MCPs/my-crm home/bia/files/notes && cp -a x/home/bia/MCPs/my-crm /home/bia/MCPs/ && cp -a x/home/bia/files/notes /home/bia/files/; rm -rf ./x; cat /home/bia/MCPs/my-crm/db /home/bia/files/notes/mine.md; echo step-$((40+4))"),
     r"480 clients\s+n\s+step-44", "what was lost comes back from the archive", None),
    ({"call": "carry_fold", "arguments": {"daily": True}}, r"It replaced the last one", "and the next archive replaces the last", None),
    (bash("echo 'for the visitor' > /home/bia/files/report.txt; echo step-$((40+5))"), r"step-45", "", None),
    ({"path": "mcp/web", "enable": True}, r"(?s).", "", None),
    ({"call": "web_share_open", "arguments": {"files": ["report.txt"], "uploads": True}}, r"signed_in_only=false", "a share session must say who it is for", None),
    ({"call": "web_share_open", "arguments": {"files": ["report.txt"], "uploads": True, "signed_in_only": False}}, r"(?s)https://\S*/s/\w+.*https://\S*/f/\w+", "web_share_open gives the page and a direct link", visitor),
    (None, r"(?s)\[share\].*uploaded.*files/inbox/shares/1/reply\.txt", "bia hears of the upload", None),
    (bash("cat /home/bia/files/inbox/shares/1/reply.txt; stat -c %U /home/bia/files/inbox/shares/1/reply.txt; echo step-$((40+6))"), r"from the visitor\s+bia\s+step-46", "the uploaded file is there, bia's", None),
    ({"call": "web_share_open", "arguments": {"session": 1, "signed_in_only": True}}, r"(?i)signed", "", now_locked),
    ({"call": "web_share_close", "arguments": {"session": 1}}, r"closed", "", now_closed),
]
st = {"i": -1, "n": 0, "buf": "", "seen": set()}
over = threading.Event()
lock = threading.Lock()

def content_of(m):
    c = m.get("content")
    return " ".join(b.get("text", "") for b in c if isinstance(b, dict)) if isinstance(c, list) else c or ""

def decide(msgs):
    for m in msgs:
        t = content_of(m)
        if m.get("role") in ("user", "tool") and t not in st["seen"]:
            st["seen"].add(t)
            st["buf"] += "\n" + t
    last = next((content_of(m) for m in reversed(msgs) if m.get("role") == "user"), "")
    if "REFLECT. Do not call tools." in last:
        return None
    buf = st["buf"]
    if st["i"] < len(STEPS):
        if st["i"] < 0:
            if "system booted" not in buf:
                return None
        else:
            _, want, what, then = STEPS[st["i"]]
            m = re.search(want, buf)
            if not m:
                return None
            if what:
                check(True, what)
            if then:
                then(buf)
        st["i"] += 1
        st["buf"] = ""
        if st["i"] == len(STEPS):
            over.set()
            return None
        return STEPS[st["i"]][0]
    return None

class LLM(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        with lock:
            st["n"] += 1
            n = st["n"]
            open(f"{LE}/requests.jsonl", "a").write(json.dumps({"n": n, "step": st["i"], "last": [content_of(m)[-3000:] for m in body.get("messages", [])[-3:]]}) + "\n")
            call = decide(body.get("messages", []))
        reflect = "REFLECT. Do not call tools." in content_of((body.get("messages") or [{}])[-1])
        if call:
            delta, why = {"tool_calls": [{"index": 0, "id": f"c{n}", "function": {"name": "discover", "arguments": json.dumps(call)}}]}, "tool_calls"
        else:
            delta, why = {"content": "REFLECTION category=summary\nreflection\ntest\nEND" if reflect else "ok"}, "stop"
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for e in ({"choices": [{"delta": delta, "finish_reason": None}]}, {"choices": [{"delta": {}, "finish_reason": why}], "usage": {"prompt_tokens": 3000, "completion_tokens": 5}}):
            self.wfile.write(b"data: " + json.dumps(e).encode() + b"\n\n")
        self.wfile.write(b"data: [DONE]\n\n")

if os.path.exists(f"{LE}/requests.jsonl"):
    os.remove(f"{LE}/requests.jsonl")
if not REAL:
    srv = ThreadingHTTPServer(("127.0.0.1", 18099), LLM)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
vm = VM("stick", ["-netdev", f"user,id=n0,net=10.0.77.0/24,hostfwd=tcp:127.0.0.1:{WEB}-:443", "-device", "virtio-net-pci,netdev=n0",
                  "-drive", f"if=none,id=d0,format=raw,file={LE}/stick.img", "-device", "virtio-blk-pci,drive=d0,serial=stick,bootindex=0"])
if REAL:
    vm.expect("the boot conversation", r"system booted", T, fail=r"Kernel panic")
    # its clock says about 04:00 (system-qemu-img.py): the night starts after 20 quiet minutes
    vm.expect("the nightly task, from bia's own scheduler", r"dream task updates:", 35 * 60)
    vm.expect("the model looks for updates", r"mcp_update", T)
    vm.expect("then makes the archive", r"/bia-archive/daily\.unfold-\d+", T)
    check(True, "a real model checked for updates, then made the archive")
    time.sleep(60)
elif not over.wait(T):
    i = st["i"]
    check(False, f"step {i} did not get its answer: {STEPS[i] if 0 <= i < len(STEPS) else 'the boot notice'}; last text: {st['buf'][-1500:]!r}")
vm.send("/poweroff")
vm.stop()
print(f"{stamp()} " + ("FAILED: " + "; ".join(bad) if bad else "all passed"))
sys.exit(1 if bad else 0)
