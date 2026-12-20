#!/usr/bin/env python3
"""The machine's console while no brain answers, on the real image (tests/e2e/mem-qemu.sh console).
Scripted brains on this computer: HANG takes requests and never replies, GOOD answers.

1. boot with HANG as the only brain: /status answers while the brain is checked.
2. /reboot, network unplugged: /status and /call system_model_list (the real system MCP, which
   nobody has asked for yet) run while bia waits for the network, then /status in the
   fallback's pause.
3. network back: a mistyped /call names the right function, and /call system_model_use sets
   GOOD, which gets the waiting boot notice; /model lists GOOD first, HANG second.
4. /reboot: GOOD thinks at once; /poweroff.

Env: LE (dir with console.img, a copy of the stick), ARCH, MEM, CPUS. Logs there: console.log (serial),
console-requests.jsonl (what the brains were sent).
"""
import json, os, re, sys, threading, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import e2e_vm
from e2e_vm import LE, VM, die

reqs, lock = [], threading.Lock()
reqlog = open(f"{LE}/console-requests.jsonl", "w", buffering=1)
bad = []


def check(ok, what):
    print(("ok   " if ok else "FAIL ") + what, flush=True)
    if not ok:
        bad.append(what)


class LLM(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        self.send_response(404)
        self.end_headers()

    def do_POST(self):
        brain = self.path.strip("/").split("/")[0]
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        with lock:
            reqs.append((brain, json.dumps(body.get("messages", []))))
            reqlog.write(json.dumps({"t": time.time(), "brain": brain, "path": self.path, "body": reqs[-1][1][-4000:]}) + "\n")
        if brain != "good":
            time.sleep(600)
            return
        usage = {"prompt_tokens": 3000, "completion_tokens": 5}
        self.send_response(200)
        if not body.get("stream"):
            out = json.dumps({"choices": [{"message": {"role": "assistant", "content": "OK"}, "finish_reason": "stop"}], "usage": usage}).encode()
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(out)))
            self.end_headers()
            self.wfile.write(out)
            return
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for e in [{"choices": [{"delta": {"content": "good brain here"}, "finish_reason": None}]},
                  {"choices": [{"delta": {}, "finish_reason": "stop"}], "usage": usage}]:
            self.wfile.write(f"data: {json.dumps(e)}\n\n".encode())
        self.wfile.write(b"data: [DONE]\n\n")


srv = ThreadingHTTPServer(("127.0.0.1", 0), LLM)
srv.daemon_threads = True
threading.Thread(target=srv.serve_forever, daemon=True).start()
base = f"http://10.0.2.2:{srv.server_address[1]}"
models = f"{LE}/console-models.json"
json.dump({"models": [{"provider": "test", "api": "openai", "base_url": f"{base}/hang/v1",
                       "api_key": "hang-key", "model": "mock-hang", "ctx": 131072}]}, open(models, "w"))

e2e_vm.SHOW = re.compile(r"Kernel panic|\[100%\]|brain|stopping for|running /|did you mean|starting mcp")
vm = VM("console", ["-drive", f"if=none,id=d0,format=raw,file={LE}/console.img",
                    "-device", "virtio-blk-pci,drive=d0,serial=stick,bootindex=0",
                    "-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0,id=nic0",
                    "-fw_cfg", f"name=opt/bia/models.json,file={models}"])


def quick(line, pat, what, limit=10):
    """Type `line`; its output must come within `limit` seconds."""
    t = time.time()
    vm.send(line)
    vm.expect(what, pat, 120)
    took = time.time() - t
    check(took < limit, f"{what} ({took:.1f}s)")


def hangs():
    with lock:
        return sum(b == "hang" for b, _ in reqs)


def until(cond, secs, what):
    end = time.time() + secs
    while not cond():
        if time.time() > end or vm.proc.poll() is not None:
            die(what, vm)
        time.sleep(0.2)


STATUS = r"machine   [\s\S]*?consoles  "
# 1. the brain hangs in its boot check
until(lambda: hangs() >= 1, 420, "the first boot never asked the brain")
quick("/status", STATUS, "1. /status while the brain is checked at boot")

# 2. reboot without a network
vm.send("/reboot")
vm.expect("the machine goes down", r"rebooting|Restarting system|reboot: ", 120)
print("monitor: link off", vm.mon("set_link nic0 off")[-40:].strip(), flush=True)
vm.expect("the second boot waits for the network", r"waiting for default route|waiting for DNS", 240)
quick("/status", STATUS, "2. /status while bia waits for the network")
quick("/call system_model_list", r"starting mcp/system", "2. /call starts the system MCP after the reboot")
vm.expect("run question", r"run system_model_list\(.*\? \[Y/n\]", 60)
quick("y", r"started job:\w+", "2. /call system_model_list ran")
vm.expect("a pause of the fallback", r"one more try in 10s|round \d/3 in 30s", 120)
quick("/status", STATUS, "2. /status in the fallback's pause")

# 3. network back, a new brain from the console
vm.mon("set_link nic0 on")
time.sleep(8)  # DHCP
quick("/call system_model_set", r"did you mean: system_model_use", "3. a mistyped function is named right")
vm.send("/call system_model_use")
values = {"api_key": "good-key", "model": "mock-good", "base_url": f"{base}/good/v1", "api": "openai"}
for _ in range(40):
    m = vm.expect("a value or the run question", r"\n\s*(\w+)> |(\[Y/n\])", 60)
    if m.group(2):
        break
    vm.send(values.get(m.group(1), ""))
t = time.time()
vm.send("y")
vm.expect("the new brain is loaded", r"brain: \S*mock-good ctx", 120)
until(lambda: any(b == "good" and "system booted" in h for b, h in reqs), 60, "GOOD never got the boot notice")
vm.expect("GOOD's reply on the console", r"good brain here", 60)
check(True, f"3. /call system_model_use set GOOD, which took the waiting boot notice ({time.time() - t:.1f}s)")
time.sleep(3)
vm.send("/model")
m = vm.expect("/model", r"#1 (\S+)[\s\S]*?#2 (\S+)", 30)
check("mock-good" in m.group(1) and "mock-hang" in m.group(2), f"3. models.json: {m.group(1)} first, {m.group(2)} second")

# 4. it stays after a reboot
n = hangs()
vm.send("/reboot")
vm.expect("the third boot", r"ready: \d+ tools", 150)
vm.expect("GOOD answers at boot", r"brain: \S*mock-good ctx \d+ \(.*answered", 120)
vm.expect("GOOD's reply on the console", r"good brain here", 60)
check(hangs() == n, "4. after a reboot GOOD thinks; HANG is not asked")
quick("/status", STATUS, "4. /status with a working brain")
vm.send("/poweroff")
vm.stop()
t = vm.text()
check("panicked" not in t and "unexpected halt" not in t and "after a crash" not in t, "the agent never crashed")
sys.exit(1 if bad else 0)
