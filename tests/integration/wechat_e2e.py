"""What the two WeChat tests share: bia-mcp-wechat over stdio."""
import json, os, signal, subprocess, sys, tempfile, threading, time

binary = os.path.abspath(sys.argv[1])
root = tempfile.mkdtemp(prefix="bia-wechat-")
failed = []


def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what, flush=True)
    if not cond:
        failed.append(what)


def wait_for(cond, wait=20):
    end = time.time() + wait
    while time.time() < end:
        v = cond()
        if v:
            return v
        time.sleep(0.05)
    return None


class Mcp:
    def __init__(self, files, hub="", token="", **more):
        self.files = files
        os.makedirs(files, exist_ok=True)
        env = dict(os.environ, BIA_FILES=files, **more)
        if hub:
            env.update(BIA_WECHAT_HUB=hub, BIA_WECHAT_TOKEN_FILE=token)
        self.log = open(os.path.join(files, "mcp.log"), "a")
        self.p = subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.log, env=env, text=True, bufsize=1)
        self.results, self.inbound, self.other, self.rid = {}, [], [], 0
        threading.Thread(target=self.reader, daemon=True).start()
        self.rpc("initialize", {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "e2e", "version": "0"}})

    def reader(self):
        for line in self.p.stdout:
            v = json.loads(line)
            d = (v.get("params") or {}).get("data")
            if isinstance(d, dict):
                (self.inbound if d.get("t") == "inbound" else self.other).append(d)
            elif "id" in v:
                self.results[v["id"]] = v

    def rpc(self, method, params=None, wait=90):
        self.rid += 1
        i = self.rid
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params or {}}) + "\n")
        self.p.stdin.flush()
        if not wait_for(lambda: i in self.results, wait):
            raise SystemExit(f"no reply to {method} {params}:\n" + open(os.path.join(self.files, "mcp.log")).read()[-3000:])
        return self.results.pop(i)

    def tool(self, tool, /, **args):
        r = self.rpc("tools/call", {"name": tool, "arguments": args})["result"]
        text = "".join(c.get("text", "") for c in r.get("content", []))
        return ("error: " + text) if r.get("isError") else text

    def heard(self, needle, wait=20):
        return wait_for(lambda: next((d for d in self.inbound if needle in json.dumps(d, ensure_ascii=False)), None), wait)

    def stop(self):
        self.p.stdin.close()
        self.p.send_signal(signal.SIGTERM)
        self.p.wait(20)


def text_of(d):
    return next((d[k] for k in ("text", "message", "body") if isinstance((d or {}).get(k), str)), json.dumps(d))


def done():
    print(f"\n{len(failed)} failed; files in {root}")
    sys.exit(bool(failed))
