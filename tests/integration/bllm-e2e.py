"""End-to-end: bllm, a home computer lending bia its local model. A real bia-mcp-web, a real
`bia-bridge brain` and a fake OpenAI-style model server (streaming, chunked like uvicorn).

  python3 -I tests/integration/bllm-e2e.py <bia-mcp-web> <bia-bridge>

Covers: pairing (one-time code, CA pin checked first), models and their context, streamed and
plain completions through 127.0.0.1:<bllm port>, the model filled in, the upstream key, the
brain key refused everywhere else, disconnect → 503 at once, reconnect without the code, a
used code refused, revoke cutting the link.
"""
import http.client, http.server, json, os, socket, subprocess, sys, tempfile, threading, time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import webbus  # noqa: E402

web_exe, bridge = sys.argv[1], sys.argv[2]
root = tempfile.mkdtemp(prefix="bia-bllm-e2e-")
files, home = f"{root}/bia", f"{root}/bridge"
os.makedirs(files)
failed = []
WEB_PORT = 8443


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


BLLM_PORT, FAKE_PORT = free_port(), free_port()
URL = f"https://127.0.0.1:{WEB_PORT}"


def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what, flush=True)
    if not cond:
        failed.append(what)


# ---- the fake model server at home ----
seen = []


class Fake(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def do_GET(self):
        seen.append(("GET", self.path, self.headers.get("Authorization"), None))
        if self.path != "/v1/models":
            self.send_error(404)
            return
        b = json.dumps({"object": "list", "data": [{"id": "fake-model", "context_length": 32768}, {"id": "other"}]}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def do_POST(self):
        n = int(self.headers.get("Content-Length", "0"))
        body = json.loads(self.rfile.read(n) or b"{}")
        seen.append(("POST", self.path, self.headers.get("Authorization"), body))
        if body.get("stream"):
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            for piece in ["hello", " from", " home"]:
                ev = "data: " + json.dumps({"choices": [{"delta": {"content": piece}, "index": 0}]}) + "\n\n"
                b = ev.encode()
                self.wfile.write(f"{len(b):x}\r\n".encode() + b + b"\r\n")
                self.wfile.flush()
                time.sleep(0.1)
            b = b"data: [DONE]\n\n"
            self.wfile.write(f"{len(b):x}\r\n".encode() + b + b"\r\n0\r\n\r\n")
        else:
            b = json.dumps({"choices": [{"message": {"role": "assistant", "content": "plain " + body.get("model", "")}}]}).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(b)))
            self.end_headers()
            self.wfile.write(b)


fake = http.server.ThreadingHTTPServer(("127.0.0.1", FAKE_PORT), Fake)
threading.Thread(target=fake.serve_forever, daemon=True).start()


# ---- the bia's web MCP ----
class Mcp:
    def __init__(self, cmd, env):
        self.p = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env, text=True, bufsize=1)
        self.notes, self.results, self.rid, self.seen = [], {}, 0, 0
        threading.Thread(target=self._read, daemon=True).start()
        self.rpc("initialize")

    def _read(self):
        for line in self.p.stdout:
            try:
                v = json.loads(line)
            except ValueError:
                continue
            if v.get("method") == "notifications/message" and isinstance(v["params"]["data"], dict):
                self.notes.append(v["params"]["data"])
            elif "id" in v:
                self.results[v["id"]] = v

    def rpc(self, method, params=None, wait=60):
        self.rid += 1
        i = self.rid
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params or {}}) + "\n")
        self.p.stdin.flush()
        end = time.time() + wait
        while time.time() < end:
            if i in self.results:
                return self.results.pop(i)
            time.sleep(0.02)
        raise SystemExit(f"no reply to {method}")

    def tool(self, tool_name, **a):
        r = self.rpc("tools/call", {"name": tool_name, "arguments": a})["result"]
        return r["content"][0]["text"], r.get("isError", False)

    def inbound(self, needle, secs=20):
        end = time.time() + secs
        while time.time() < end:
            while self.seen < len(self.notes):
                n = self.notes[self.seen]
                self.seen += 1
                if n.get("t") == "inbound" and needle in n.get("message", ""):
                    return n
            time.sleep(0.05)
        return None


web_env = dict(os.environ, BIA_FILES=files, BIA_WEB_PORT=str(WEB_PORT), BIA_WEB_HTTP_PORT="0", BIA_BLLM_PORT=str(BLLM_PORT))
web = Mcp([web_exe], web_env)
for _ in range(200):
    if os.path.exists(f"{files}/state/web.json"):
        break
    time.sleep(0.05)
benv = dict(os.environ, BIA_BRIDGE_HOME=home)


def proxy(method, path, body=None, timeout=30):
    c = http.client.HTTPConnection("127.0.0.1", BLLM_PORT, timeout=timeout)
    c.request(method, path, body=json.dumps(body) if body is not None else None, headers={"Content-Type": "application/json", "Authorization": "Bearer bllm"})
    r = c.getresponse()
    return r.status, r.read()


def wait_models(secs=30):
    end = time.time() + secs
    while time.time() < end:
        st, b = proxy("GET", "/v1/models")
        if st == 200 and json.loads(b)["data"]:
            return json.loads(b)
        time.sleep(0.3)
    return None


def wait_down(secs=30):
    end = time.time() + secs
    while time.time() < end:
        st, b = proxy("GET", "/v1/models")
        if st == 503:
            return b.decode()
        time.sleep(0.3)
    return ""


# ---- nobody there yet ----
st, b = proxy("GET", "/v1/models")
check(st == 503 and b"no home computer" in b, f"no brain yet: 503 at once ({st} {b[:80]})")

# ---- pairing ----
txt, err = web.tool("bllm_pair", name="Studio PC")
check(not err and "brain-studio-pc" in txt, f"pair code made: {txt[:90]}")
code = txt.split("--code ")[1].split()[0]
ca = txt.split("--ca-sha256 ")[1].split()[0]
check(len(code) == 24 and len(ca) == 64, "command carries the code and the CA fingerprint")
st_txt, _ = web.tool("bllm_status")
check("pairing code waiting for brain-studio-pc" in st_txt, f"status shows the waiting code: {st_txt[:120]}")

# a wrong CA fingerprint: setup refuses before anything is sent
r = subprocess.run([bridge, "brain", URL, "--code", code, "--ca-sha256", "0" * 64, "--no-run"], env=benv, capture_output=True, text=True, timeout=60)
check(r.returncode != 0 and "fingerprint" in (r.stderr + r.stdout), f"wrong CA pin refused: {(r.stderr + r.stdout).strip()[:120]}")

home_p = subprocess.Popen(
    [bridge, "brain", URL, "--code", code, "--ca-sha256", ca, "--to", f"http://127.0.0.1:{FAKE_PORT}", "--upstream-key", "sk-local", "--as", "mybia"],
    env=benv, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
)
models = wait_models()
check(models is not None and [m["id"] for m in models["data"]] == ["fake-model", "other"], f"models through the link: {models}")
check(models is not None and models["data"][0]["context_length"] == 32768, "context window travels along")
n = web.inbound("[bllm] brain-studio-pc paired and connected")
check(n is not None and "system_model_use(provider=\"bllm\", ctx=32768)" in n["message"], f"agent told, with the context to use: {n and n['message'][:160]}")
conf = json.load(open(f"{home}/brain/mybia/brain.json"))
check(conf.get("identity") == "brain-studio-pc" and "code" not in conf, "home side saved its identity and dropped the code")
check(os.path.exists(f"{home}/brain/mybia/cert.pem"), "home side keeps its certificate")
if os.name == "posix":
    check(oct(os.stat(f"{home}/brain/mybia/key.pem").st_mode & 0o777) == "0o600", "key private")
st_txt, _ = web.tool("bllm_status")
check("connected: brain-studio-pc" in st_txt and "fake-model (32K context)" in st_txt and "paired computers: brain-studio-pc" in st_txt, f"status: {st_txt[:200]}")

# ---- streaming completion ----
c = http.client.HTTPConnection("127.0.0.1", BLLM_PORT, timeout=60)
c.request("POST", "/v1/chat/completions", body=json.dumps({"model": "fake-model", "stream": True, "messages": [{"role": "user", "content": "hi"}]}), headers={"Content-Type": "application/json"})
r = c.getresponse()
t0, pieces, first = time.time(), [], None
for line in r:
    line = line.decode().strip()
    if line.startswith("data: ") and line != "data: [DONE]":
        if first is None:
            first = time.time() - t0
        pieces.append(json.loads(line[6:])["choices"][0]["delta"]["content"])
total = time.time() - t0
check(r.status == 200 and r.getheader("Content-Type") == "text/event-stream", f"stream answered: {r.status} {r.getheader('Content-Type')}")
check("".join(pieces) == "hello from home", f"stream content: {pieces}")
check(first is not None and first < total - 0.1, f"pieces arrive as they come (first {first and round(first, 2)} s of {round(total, 2)} s)")
post = [s for s in seen if s[0] == "POST"]
check(post and post[-1][2] == "Bearer sk-local", f"upstream key sent to the local server, not bia's: {post and post[-1][2]}")

# ---- model filled in, plain answer ----
st, b = proxy("POST", "/v1/chat/completions", {"model": "default", "messages": [{"role": "user", "content": "hi"}]})
check(st == 200 and json.loads(b)["choices"][0]["message"]["content"] == "plain fake-model", f"no model named → the first one: {b[:100]}")
st, b = proxy("POST", "/v1/embeddings", {"input": "x"})
check(st == 404, "only chat completions and models are served")

# ---- the brain key is for /ws/brain only ----
try:
    import cryptography  # noqa: F401  (webbus signs with it; not in every build image)
    have_crypto = True
except ImportError:
    have_crypto = False
    print("skip brain key gates: python3 cryptography missing")
if have_crypto:
    cred = webbus.Cred(f"{home}/brain/mybia/cert.pem", f"{home}/brain/mybia/key.pem", port=WEB_PORT)
    st, _ = cred.signin()
    check(st in (401, 403), f"brain key cannot sign in to the web app ({st})")
    w = webbus.Ws(WEB_PORT)
    w.send_json({"t": "hello", "proto": webbus.PROTO, "name": "x"})
    op, ch = w.recv()
    ch = json.loads(ch)
    w.send_json(cred.auth(ch["nonce"], cred._ca()))
    op, bye = w.recv()
    check(json.loads(bye).get("t") == "bye", f"brain key refused on the web bus: {bye[:80]}")
    w.close()

# ---- home computer goes away: at once an error, not a timeout ----
home_p.terminate()
home_p.wait(10)
msg = wait_down()
check("brain-studio-pc left at" in msg, f"down → 503 with who and when: {msg[:120]}")
t0 = time.time()
st, b = proxy("POST", "/v1/chat/completions", {"messages": []})
check(st == 503 and time.time() - t0 < 2, "a request while it is away fails at once (the brain fallback takes over)")

# ---- back without the code ----
home_p = subprocess.Popen([bridge, "brain", "run"], env=benv, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
check(wait_models() is not None, "reconnects with its key, no code needed")

# ---- a used code is refused ----
os.makedirs(f"{root}/bridge2")
r = subprocess.Popen([bridge, "brain", URL, "--code", code, "--ca-sha256", ca, "--to", f"http://127.0.0.1:{FAKE_PORT}"],
                     env=dict(os.environ, BIA_BRIDGE_HOME=f"{root}/bridge2"), stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
try:
    out = r.communicate(timeout=30)[0]
except subprocess.TimeoutExpired:
    r.kill()
    out = r.communicate()[0]
check("refused the pairing code" in out, f"used code refused, and it stops trying: {out.strip()[-120:]}")
check(wait_models(5) is not None, "the paired computer stays connected")

# ---- unpair: revoke cuts the link ----
serial = st_txt.split("(certificate ")[1].split(")")[0]
txt, err = web.tool("pki_revoke", serial=serial)
check(not err, f"revoked: {txt[:80]}")
msg = wait_down(20)
check(msg != "", "revoke cut the link")
try:
    out = home_p.communicate(timeout=20)[0]
except subprocess.TimeoutExpired:
    home_p.kill()
    out = home_p.communicate()[0]
check("revoked" in out, f"home side learns it was unpaired and stops: {out.strip()[-120:]}")

web.p.terminate()
fake.shutdown()
print(f"\n{'FAILED: ' + str(len(failed)) if failed else 'all passed'}")
sys.exit(1 if failed else 0)
