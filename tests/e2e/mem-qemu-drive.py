#!/usr/bin/env python3
"""Boot the memory test's stick (tests/e2e/mem-qemu.sh run) with a scripted model on this computer.

Chrome is never started: the notices must not depend on it.

1. low: a job fills memory to 15% left and stays. The model is warned once, with the job, and ends it
   with job_kill; nothing was killed.
2. kernel: the kernel's own OOM killer (sysrq f) ends a job's program. The notice names it and the job.
3. full: a job takes memory without end, as a careless search did on a real bia. It is ended, named
   as the likely cause with its job, root is not asked for more RAM, and the agent still answers.

Env: LE (dir with stick.img), ARCH, MEM, CPUS. Files there: stick.log (serial), requests.jsonl
(what the model was sent), memory.log (memguard's log from the machine).
"""
import json, os, re, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e_vm
from e2e_vm import LE, VM, die, stamp

HOG = r'''cat > /tmp/hog.py <<'P'
import sys, time
left, hold, adj = float(sys.argv[1]), float(sys.argv[2]), sys.argv[3]
open("/proc/self/oom_score_adj", "w").write(adj)
def pct():
    m = {l.split(":")[0]: int(l.split()[1]) for l in open("/proc/meminfo")}
    return m["MemAvailable"] * 100 / m["MemTotal"]
a = []
while pct() > left:
    a.append(bytearray(b"x") * (32 << 20))
    time.sleep(0.03)
print("holding", len(a) * 32, "MB", flush=True)
time.sleep(hold)
P
'''
LOW = HOG + "python3 /tmp/hog.py 15 600 0"
KERNEL = "sleep 12; python3 /tmp/hog.py 40 600 900 & sleep 25; echo f > /proc/sysrq-trigger; wait"
FULL = "sleep 35; python3 /tmp/hog.py -1 0 0"
END = "echo MEMLOG-BEGIN; cat /home/bia/files/state/memguard/memory.log; echo MEMLOG-END; systemctl is-active bia-memguard bia"

reqlog = open(f"{LE}/requests.jsonl", "w", buffering=1)
lock = threading.Lock()
st = {"phase": "boot", "n": 0, "notices": [], "jobs": {}, "end": ""}
done = threading.Event()


def content_of(m):
    c = m.get("content")
    if isinstance(c, list):
        return " ".join(b.get("text", "") for b in c if isinstance(b, dict))
    return c or ""


def step(new):
    """The next tool call for what is new since the model's last turn, or None."""
    found = [m.group(0) for m in re.finditer(r"\[memory\][^\n]*", new)]
    for n in found:
        st["notices"].append((st["phase"], n))
        print(f"{stamp()} [{st['phase']}] {n}", flush=True)
    bash = lambda c: {"call": "bash", "arguments": {"command": c, "timeout_secs": 900}}
    if st["phase"] == "boot":
        if "system booted" not in new:  # the agent's probe at start
            return None
        st["phase"] = "low"
        return bash(LOW)
    if st["phase"] == "low" and found:
        st["phase"] = "kill"
        m = re.search(r"your running job:(\w+)", found[-1])
        st["jobs"]["low"] = m.group(1) if m else None
        return {"call": "job_kill", "arguments": {"id": st["jobs"]["low"] or "none"}}
    if st["phase"] == "kill":
        st["phase"] = "kernel"
        return bash(KERNEL)
    if st["phase"] == "kernel" and any("Ended because" in n for n in found):
        st["phase"] = "full"
        return bash(FULL)
    if st["phase"] == "full" and any("Ended because" in n for n in found):
        st["phase"] = "end"
        return bash(END)
    if st["phase"] == "end" and "MEMLOG-END" in new and "MEMLOG-BEGIN" in new:
        st["end"] = new
        done.set()
    return None


class LLM(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        self.send_response(404)
        self.end_headers()

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        msgs = body.get("messages", [])
        k = max([i for i, m in enumerate(msgs) if m.get("role") == "assistant"], default=-1)
        new = "\n".join(content_of(m) for m in msgs[k + 1:] if m.get("role") != "system")
        with lock:
            st["n"] += 1
            reqlog.write(json.dumps({"t": time.time(), "phase": st["phase"], "new": new[-20000:]}) + "\n")
            call = step(new)
            n = st["n"]
        usage = {"prompt_tokens": 3000, "completion_tokens": 5}
        if call:
            evs = [{"choices": [{"delta": {"tool_calls": [{"index": 0, "id": f"c{n}", "function": {"name": "discover", "arguments": json.dumps(call)}}]}, "finish_reason": None}]},
                   {"choices": [{"delta": {}, "finish_reason": "tool_calls"}], "usage": usage}]
        else:
            evs = [{"choices": [{"delta": {"content": "ok"}, "finish_reason": None}]},
                   {"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": usage}]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for e in evs:
            self.wfile.write(f"data: {json.dumps(e)}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")


srv = ThreadingHTTPServer(("127.0.0.1", 0), LLM)
threading.Thread(target=srv.serve_forever, daemon=True).start()
models = f"{LE}/models.json"
json.dump({"models": [{"provider": "test", "api": "openai", "base_url": f"http://10.0.2.2:{srv.server_address[1]}/v1",
                       "api_key": "test-key", "model": "scripted", "ctx": 131072}]}, open(models, "w"))

e2e_vm.SHOW = re.compile(r"(?i)Ready for commands|Kernel panic|Out of memory|bia-grow: growing")
vm = VM("stick", ["-drive", f"if=none,id=d0,format=raw,file={LE}/stick.img",
                  "-device", "virtio-blk-pci,drive=d0,serial=stick,bootindex=0",
                  "-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0",
                  "-fw_cfg", f"name=opt/bia/models.json,file={models}"])
limits = {"boot": 420, "low": 240, "kill": 60, "kernel": 180, "full": 300, "end": 90}
phase, since = "boot", time.time()
while not done.wait(1):
    if st["phase"] != phase:
        phase, since = st["phase"], time.time()
        print(f"{stamp()} -- phase {phase}", flush=True)
    if time.time() - since > limits[phase]:
        die(f"phase {phase}: nothing for {limits[phase]} s", vm)
    if vm.proc.poll() is not None:
        die("QEMU exited", vm)
vm.send("/poweroff")
vm.stop()

bad = []


def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what, flush=True)
    if not ok:
        bad.append(what)


by = lambda p: [n for q, n in st["notices"] if q == p]
log = st["end"].split("MEMLOG-BEGIN")[-1].split("MEMLOG-END")[0]
open(f"{LE}/memory.log", "w").write(log)
low = by("low")[0]
check("running low" in low and "python3" in low, "low: warned, the program named")
check(bool(st["jobs"]["low"]), "low: the running job named, and job_kill took it")
check("Nothing was ended" in low, "low: nothing was ended yet")
check(sum("running low" in n for _, n in st["notices"]) == 1, "the warning came once in the whole run")
ker = [n for n in by("kernel") if "Ended because" in n][0]
check(re.search(r"Ended because memory ran out: python3 \(\d+ MB, from your (running )?job:\w+", ker), "kernel: its kill told, with the job")
check("the kernel ended python3" in log, "kernel: in memguard's log")
full = " ".join(by("full"))
check(re.search(r"python3 \(\d+ MB, from your (running )?job:\w+", full), "full: the program and its job named")
check("likely cause is python3" in full, "full: named as the likely cause")
check(vm.text().count("ready: ") == 1 and "unexpected halt" not in vm.text(), "the agent was never restarted")
check(not any("Tell root" in n for _, n in st["notices"]), "root is never asked for more RAM")
check(st["end"].count("active") >= 2 and "inactive" not in st["end"], "memguard and the agent still run")
sys.exit(1 if bad else 0)
