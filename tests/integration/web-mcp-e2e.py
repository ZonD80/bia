"""End-to-end: bia-mcp-web over stdio + HTTPS, clients signing in with their certificate's key.

Starts the MCP like the agent does (JSON-RPC on stdin/stdout, BIA_FILES in a temp dir, HTTPS on 8443),
takes the root certificate like a first visitor, then drives the web bus protocol (webbus.py): both
directions of the one web chat, resent actions applied once, files both ways inside the socket, store
and forward with catch-up from rx, several live sessions per identity (in sync), bans, the identity rules (never
bia, identity required), the removed HTTP chat API and root's console mirror.

  docker run --rm --platform linux/arm64 -v $PWD:/work -v bia-cache-arm64:/cache -w /work \
    -e CARGO_TARGET_DIR=/cache/target-arm64-test bia-build:arm64 bash -lc \
    'cargo build -q -p bia-mcp-web && python3 -I tests/integration/web-mcp-e2e.py /cache/target-arm64-test/debug/bia-mcp-web'
"""
import json, os, ssl, subprocess, sys, tempfile, threading, time, http.client, base64, hashlib
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from webbus import Session, Cred, noverify, request

exe, files = sys.argv[1], tempfile.mkdtemp(prefix="bia-web-e2e-")
# files belong to user bia while the MCP runs as root: what it writes there must stay readable for bia's backups
BIA_UID = 1000 if os.geteuid() == 0 else os.geteuid()
if os.geteuid() == 0:
    os.chown(files, BIA_UID, BIA_UID)
env = dict(os.environ, BIA_FILES=files, BIA_WEB_PORT="8443", BIA_WEB_HTTP_PORT="0", BIA_SHARE_REMIND_SECS="20")
p = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, text=True, bufsize=1)
notes, results, rid = [], {}, [0]
def reader():
    for line in p.stdout:
        v = json.loads(line)
        if v.get("method") == "notifications/message":
            notes.append(v["params"]["data"])
        elif "id" in v:
            results[v["id"]] = v
threading.Thread(target=reader, daemon=True).start()
def rpc(method, params=None):
    rid[0] += 1; i = rid[0]
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params or {}}) + "\n"); p.stdin.flush()
    for _ in range(300):
        if i in results: return results.pop(i)
        time.sleep(0.02)
    raise SystemExit(f"no reply to {method}")
def tool(name, **args):
    r = rpc("tools/call", {"name": name, "arguments": args})["result"]
    return r["content"][0]["text"], r.get("isError", False)
def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what); 
    if not cond: check.failed = True
check.failed = False

rpc("initialize")
names = [t["name"] for t in rpc("tools/list")["result"]["tools"]]
check({"send", "react", "history", "call_start", "pki_issue", "status"} <= set(names), f"tools listed ({len(names)})")
for _ in range(100):
    if os.path.exists(f"{files}/state/web.json"): break
    time.sleep(0.05)
st = json.load(open(f"{files}/state/web.json"))
check(st.get("port") == 8443, f"web.json published, port {st.get('port')}")
txt, err = tool("status")
check(not err and "CA fingerprint" in txt, "web_status")

# first visit: CA + root certificate (bootstrap)
def req(method, path, body=None, ctx=None, headers=None):
    return request(8443, method, path, body, cred=ctx, headers=headers)
s, ca = req("GET", "/v1/pki/ca"); check(s == 200 and b"BEGIN CERTIFICATE" in ca, "CA download")
s, b = req("POST", "/v1/pki/bootstrap/root", {"code": "wrong-code"}); check(s == 403, f"setting root up needs the code from bia's screen ({s})")
for _ in range(40):
    if os.path.exists(f"{files}/state/pki/setup-code"): break
    time.sleep(0.05)
code = open(f"{files}/state/pki/setup-code").read().strip()
s, b = req("POST", "/v1/pki/bootstrap/root", {"code": code}); check(s == 200 and len(b) > 500, "root PKCS#12 issued with the code")
check(not os.path.exists(f"{files}/state/pki/setup-code"), "and the code is gone")
d = tempfile.mkdtemp()
open(f"{d}/root.p12", "wb").write(b); open(f"{d}/ca.pem", "wb").write(ca)
subprocess.run(["openssl", "pkcs12", "-in", f"{d}/root.p12", "-passin", "pass:12345678", "-nodes", "-out", f"{d}/root.pem"], check=True, capture_output=True)
ctx = Cred(f"{d}/root.pem")
s, b = ctx.signin(); check(s == 200 and json.loads(b)["identity"] == "root" and ctx.cookie, f"root signs in with its key ({s} {b[:80]!r})")
s, b = req("GET", "/v1/whoami", ctx=ctx); check(s == 200 and json.loads(b)["identity"] == "root", "the session cookie is root")
s, b = req("GET", "/v1/whoami"); check(s == 401, f"no cookie, no identity ({s})")
s, b = req("POST", "/v1/push/subscribe", {}, headers={"Cookie": f"bia_s={ctx.cookie}", "Origin": "https://evil.example"})
check(s == 401 and b"origin" in b, f"the cookie from another site's page is refused ({s} {b[:60]!r})")
# a signature is good once, for its own nonce
c = http.client.HTTPSConnection("127.0.0.1", 8443, context=noverify(), timeout=10); c.request("GET", "/v1/auth/challenge"); ch = json.loads(c.getresponse().read())
a1 = json.dumps(ctx.auth(ch["nonce"], ch["ca_sha256"]))
for want in (200, 401):
    c = http.client.HTTPSConnection("127.0.0.1", 8443, context=noverify(), timeout=10)
    c.request("POST", "/v1/auth/signin", body=a1, headers={"Origin": ctx.origin()}); check(c.getresponse().status == want, f"a sign-in replayed is refused (want {want})")
s, _ = ctx.signin()
s, b = req("GET", "/md.js"); check(s == 200 and b"const BiaMd" in b, f"markdown renderer served before sign-in ({s})")

def inbound(pred, secs=10):
    end = time.time() + secs
    while time.time() < end:
        for n in list(notes):
            if isinstance(n, dict) and n.get("t") == "inbound" and pred(n):
                notes.remove(n)
                return n
        time.sleep(0.05)
    return None

# the web bus: hello, then a person writes -> the agent gets an inbound on channel web
s1 = Session(8443, ctx, rx=None, instance="tab-1")
check(s1.hello is not None and s1.hello.get("proto") == 3 and s1.hello["me"]["identity"] == "root" and s1.hello["me"]["root"] is True, f"hello (protocol 3, signed in): {s1.hello}")
n = inbound(lambda n: n["identity"] == "system" and n["message"].startswith("[web open] root connected"))
check(n is not None, "the model hears root connected")
a = s1.act("send", id="w-hello-1", text="hello bia", cid="c-1")
check(a and a["ok"] and a["r"]["id"] == "w-hello-1", f"send acked with the client's id: {a}")
ib = inbound(lambda n: n["identity"] == "root")
check(ib is not None and ib["channel"] == "web" and ib["message"] == "hello bia" and ib["id"] == "w-hello-1", f"inbound to agent: {ib}")
check(s1.act("send", id="w-hello-1", text="hello bia", cid="c-1")["r"].get("dup") is True, "the same action again is applied once (cid)")
s1.act("send", id="w-hello-1", text="hello bia", cid="c-1b")
check(inbound(lambda n: n["identity"] == "root", 1.5) is None, "the same message id again reaches the model once")
f = s1.msg("hello bia")
check(f is not None and f["seq"] > 0 and f["m"]["from"] == "root", "the client sees its own message with a revision")

# the agent answers with web_send; it arrives as an m frame
txt, err = tool("send", identity="root", channel="web", text="hi root")
check(not err and "sent to root@web" in txt and "waits" not in txt, f"web_send: {txt}")
f = s1.msg("hi root")
check(f is not None and f["m"]["from"] == "bia", "reply arrives live")
check(os.path.exists(f"{files}/state/web/root/main.json") and not os.path.exists(f"{files}/state/web/bia"), "stored in web/root, nothing in web/bia")
txt, err = tool("send", identity="bia", channel="web", text="x"); check(err and "this machine itself" in txt, "identity bia refused")
txt, err = tool("send", channel="web", text="x"); check(err and "identity is required" in txt, "identity required")
txt, err = tool("read", identity="root", channel="web", message_id="w-hello-1"); check(not err, "read mark")
f = s1.wait(lambda f: f.get("t") == "m" and f["m"]["id"] == "w-hello-1" and f["m"].get("read"))
check(f is not None, "the read mark reaches the client")

# a file from the client: listed in send, pulled by the server over the socket
data = os.urandom(300_000) + b"end"
a = s1.act("send", id="w-file-1", text="a file", files=[s1.offer(data, "../../etc/notes.bin")])
check(a and a["ok"], f"send with a file: {a}")
ib = inbound(lambda n: n["identity"] == "root" and "a file" in n["message"], 20)
got = ib and [l[2:].split(" (")[0] for l in ib["message"].splitlines() if l.startswith("- ")]
check(bool(got) and open(f"{files}/{got[0]}", "rb").read() == data and got[0].startswith("inbox/web/root/notes.bin"), f"file pulled into the inbox, intact: {got}")
f = s1.wait(lambda f: f.get("t") == "m" and f["m"]["id"] == "w-file-1" and f["m"]["files"][0].get("path"))
check(f is not None and not f["m"]["files"][0].get("pending"), "the message shows the file arrived")

# a file from bia: listed by fid, pulled by the client
src = f"{files}/out.pdf"; blob = os.urandom(200_000); open(src, "wb").write(blob)
txt, err = tool("send", identity="root", channel="web", text="here it is", files=[src])
f = s1.msg("here it is")
att = f and f["m"]["files"][0]
check(att is not None and att["fid"] == hashlib.sha256(blob).hexdigest() and att["size"] == len(blob), f"bia's file listed with its sha256: {att}")
check(att is not None and s1.pull(att["fid"], att["size"]) == blob, "pulled by the client over the socket, intact")

# history and search over the socket
a = s1.act("hist", limit=3)
check(a and a["ok"] and [m["text"] for m in a["r"]["messages"]][-1] == "here it is" and a["r"]["more_before"], f"hist: {a and [m['text'] for m in a['r']['messages']]}")
a = s1.act("search", q="hello")
check(a and a["ok"] and any(r["m"]["id"] == "w-hello-1" for r in a["r"]["results"]), "search")

# store and forward: what bia does while the client is away arrives on reconnect
rx = max(f2["seq"] for f2 in s1.frames if f2.get("seq"))
s1.close()
time.sleep(0.5)
txt, err = tool("send", identity="root", channel="web", text="while you were away")
check(not err and "waits there" in txt, f"send while away: {txt}")
mid = txt.split("message id ")[1].split(")")[0]
tool("edit", identity="root", channel="web", message_id=mid, text="while you were away (edited)")
tool("delete_messages", identity="root", channel="web", message_ids=["w-file-1"])
s2 = Session(8443, ctx, rx=rx, instance="tab-1")
f = s2.msg("while you were away (edited)")
check(f is not None, "catch-up brings what was said while away, edited")
f = s2.wait(lambda f: f.get("t") == "gone" and "w-file-1" in f["ids"])
check(f is not None, "catch-up brings the deletion")

# several sessions per identity: a second tab joins, both get every change
s3 = Session(8443, ctx, rx=None, instance="tab-2")
check(s3.hello is not None and s3.hello.get("sessions") == 2, f"a second session is taken, its hello says 2 are open: {s3.hello and s3.hello.get('sessions')} bye {s3.bye}")
f = s2.wait(lambda f: f.get("t") == "sessions")
check(f is not None and f["n"] == 2, f"the first session learns there are 2 now: {f}")
a = s2.act("send", text="still here")
check(a and a["ok"], "the first session keeps working")
check(s3.msg("still here") is not None, "what the first tab sends shows in the second")
a = s3.act("send", text="from the second tab")
check(a and a["ok"] and s2.msg("from the second tab") is not None, "and the other way round")
tool("send", identity="root", channel="web", text="to both tabs")
check(s2.msg("to both tabs") is not None and s3.msg("to both tabs") is not None, "bia's message reaches both")
# a file is pulled from the tab that sent it, though another tab is newer
d1 = os.urandom(70_000) + b"one"
a = s2.act("send", id="w-two-1", text="file from the older tab", files=[s2.offer(d1, "older.bin")])
ib = inbound(lambda n: n["identity"] == "root" and "file from the older tab" in n["message"], 20)
got = ib and [l[2:].split(" (")[0] for l in ib["message"].splitlines() if l.startswith("- ")]
check(bool(got) and open(f"{files}/{got[0]}", "rb").read() == d1, f"pulled from the tab that sent it: {got}")
# the sending tab no longer has it but the other one does (same browser): asked there
d2 = os.urandom(50_000) + b"two"
fid2 = hashlib.sha256(d2).hexdigest()
s3.offers[fid2] = d2
a = s2.act("send", id="w-two-2", text="file only the other tab has", files=[{"fid": fid2, "name": "other.bin", "size": len(d2)}])
ib = inbound(lambda n: n["identity"] == "root" and "file only the other tab has" in n["message"], 20)
got = ib and [l[2:].split(" (")[0] for l in ib["message"].splitlines() if l.startswith("- ")]
check(bool(got) and open(f"{files}/{got[0]}", "rb").read() == d2, f"a refusal moves the pull to the other tab: {got}")
s3.close()
f = s2.wait(lambda f: f.get("t") == "sessions" and f["n"] == 1)
check(f is not None, "when the second tab closes, the first learns it is alone again")
# a reload of the same tab replaces its own stale session
s4 = Session(8443, ctx, rx=None, instance="tab-1")
check(s4.hello is not None, "a reload (same instance) takes over")
check(s2.wait(lambda f: False, 3) is None and s2.bye == "duplicate", f"the old one is told: {s2.bye}")

# the HTTP chat API and the old peer link are gone
s, b = req("POST", "/v1/chats/action", {"t": "send", "text": "x"}, ctx=ctx)
check(s == 404, f"POST /v1/chats/action is gone ({s})")
c = http.client.HTTPSConnection("127.0.0.1", 8443, context=noverify(), timeout=10)
c.request("GET", "/ws/peer", headers={**ctx.headers(), "Upgrade": "websocket", "Connection": "Upgrade", "Sec-WebSocket-Key": base64.b64encode(os.urandom(16)).decode(), "Sec-WebSocket-Version": "13"})
r = c.getresponse(); check(r.status == 410, f"/ws/peer answers 410 ({r.status})")
for origin, want in ((ctx.origin(), 101), (None, 401), ("https://evil.example", 401)):
    c = http.client.HTTPSConnection("127.0.0.1", 8443, context=noverify(), timeout=10)
    k = base64.b64encode(os.urandom(16)).decode()
    h = {"Cookie": f"bia_s={ctx.cookie}", "Upgrade": "websocket", "Connection": "Upgrade", "Sec-WebSocket-Key": k, "Sec-WebSocket-Version": "13"}
    if origin: h["Origin"] = origin
    c.request("GET", "/ws/term", headers=h)
    r = c.getresponse(); check(r.status == want, f"/ws/term (root's console mirror) from origin {origin}: {r.status}")

# Web Push: worker + manifest before sign-in, VAPID key, subscriptions (no real push is sent)
for path, what in (("/sw.js", b"pushsubscriptionchange"), ("/manifest.webmanifest", b'"standalone"'), ("/icon-192.png", b"\x89PNG")):
    s, b = req("GET", path); check(s == 200 and what in b, f"{path} served before sign-in ({s})")
s, b = req("GET", "/v1/push/key", ctx=ctx)
key = base64.urlsafe_b64decode(json.loads(b)["key"] + "==") if s == 200 else b""
check(len(key) == 65 and key[0] == 4, f"VAPID key is an uncompressed P-256 point ({s}, {len(key)} bytes)")
for key in ("ca.key", "server.key"):
    st_p = os.stat(f"{files}/state/pki/{key}")
    check(oct(st_p.st_mode & 0o777) == "0o600" and st_p.st_uid == BIA_UID, f"pki/{key} is 0600 and belongs to the files owner ({oct(st_p.st_mode & 0o777)}, uid {st_p.st_uid})")
st_k = os.stat(f"{files}/state/web/push/vapid.pk8")
check(oct(st_k.st_mode & 0o777) == "0o600" and st_k.st_uid == BIA_UID, f"VAPID private key is 0600 and belongs to the files owner ({oct(st_k.st_mode & 0o777)}, uid {st_k.st_uid})")
subprocess.run(["openssl", "ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", f"{d}/ua.pem"], check=True, capture_output=True)
der = subprocess.run(["openssl", "ec", "-in", f"{d}/ua.pem", "-pubout", "-outform", "DER"], check=True, capture_output=True).stdout
b64u = lambda x: base64.urlsafe_b64encode(x).rstrip(b"=").decode()
keys = {"p256dh": b64u(der[-65:]), "auth": b64u(os.urandom(16))}
ep = "https://fcm.googleapis.com/fcm/send/bia-e2e"
for bad in ("http://fcm.googleapis.com/x", "https://192.168.1.10/x", "https://localhost/x"):
    s, b = req("POST", "/v1/push/subscribe", {"endpoint": bad, "keys": keys}, ctx=ctx); check(s == 400, f"subscribe refuses {bad} ({s})")
s, b = req("POST", "/v1/push/subscribe", {"endpoint": ep, "keys": {"p256dh": keys["p256dh"], "auth": "short"}}, ctx=ctx); check(s == 400, f"subscribe refuses a bad auth secret ({s})")
s, b = req("POST", "/v1/push/subscribe", {"endpoint": ep, "keys": keys}, ctx=ctx); check(s == 200, f"subscribe ({s} {b[:80]!r})")
subs = json.load(open(f"{files}/state/web/push/subs.json"))
check([(x["identity"], x["endpoint"]) for x in subs] == [("root", ep)], f"subscription stored for root: {subs}")
st_s = os.stat(f"{files}/state/web/push/subs.json")
check(oct(st_s.st_mode & 0o777) == "0o600" and st_s.st_uid == BIA_UID, f"subs.json is 0600 and belongs to the files owner ({oct(st_s.st_mode & 0o777)}, uid {st_s.st_uid})")
s, b = req("POST", "/v1/push/subscribe", {"endpoint": ep, "keys": keys}); check(s == 401, f"subscribe needs a signed-in browser ({s})")
def req_ua(method, path, body, ua):
    return req(method, path, body, ctx=ctx, headers={"User-Agent": ua})
ep2 = "https://web.push.apple.com/bia-e2e"
s, b = req_ua("POST", "/v1/push/subscribe", {"endpoint": ep2, "keys": keys, "expirationTime": 1000}, "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 Version/18.0 Mobile/15E148 Safari/604.1")
id2 = json.loads(b).get("id", "") if s == 200 else ""
check(s == 200 and len(id2) == 12, f"second browser subscribed ({s} {b!r})")
s, b = req("GET", "/v1/push/subs", ctx=ctx); rows = json.loads(b)["subs"] if s == 200 else []
row2 = next((r for r in rows if r["id"] == id2), {})
check(len(rows) == 2 and row2.get("device") == "Safari on iPhone" and row2.get("service") == "Apple" and row2.get("expired"), f"both browsers listed, iPhone one expired: {rows}")
s, b = req("POST", "/v1/push/remove", {"ids": [id2]}, ctx=ctx)
check(s == 200 and json.loads(b)["removed"] == 1, f"remove a browser by id ({s} {b!r})")
s, b = req("GET", "/v1/push/subs", ctx=ctx); check([r["service"] for r in json.loads(b)["subs"]] == ["Google (FCM)"], f"one browser left: {b[:200]!r}")
s, b = req("POST", "/v1/push/unsubscribe", {"endpoint": ep}, ctx=ctx)
check(s == 200 and json.loads(b)["removed"] and json.load(open(f"{files}/state/web/push/subs.json")) == [], f"unsubscribe ({s} {b!r})")

# root options go by trust: another identity with trust root gets them, a normal one does not
def ctx_for(identity, trust):
    s, b = req("POST", "/v1/pki/issue", {"identity": identity, "role": "user", "trust": trust}, ctx=ctx)
    path = json.loads(b)["path"]
    s, p12 = req("GET", path)
    open(f"{d}/{identity}.p12", "wb").write(p12)
    subprocess.run(["openssl", "pkcs12", "-in", f"{d}/{identity}.p12", "-passin", "pass:12345678", "-nodes", "-out", f"{d}/{identity}.pem"], check=True, capture_output=True)
    return Cred(f"{d}/{identity}.pem")
alice, bob = ctx_for("alice", "root"), ctx_for("bob", "normal")
s, b = req("GET", "/v1/whoami", ctx=alice); check(s == 200 and json.loads(b).get("root") is True, f"alice (trust root) is root in the web app: {b[:120]!r}")
s, b = req("GET", "/v1/whoami", ctx=bob); check(s == 200 and json.loads(b).get("root") is False, f"bob (trust normal) is not: {b[:120]!r}")

# share sessions: a temporary page and direct links, no key needed; bia hears what happens there
import re
def share(**a):
    t, e = tool("share_open", **a)
    page, direct = re.search(r"https://[^)]*?(/s/\w+)", t), re.findall(r"https://[^)]*?(/f/[^)]+)", t)
    return t, e, page and page.group(1), direct
def told(want, secs=12):
    end = time.time() + secs
    while time.time() < end:
        n = next((n for n in notes if isinstance(n, dict) and n.get("identity") == "system" and "[share]" in n.get("message", "") and want in n["message"]), None)
        if n: return n["message"]
        time.sleep(0.1)
open(f"{files}/shared.txt", "w").write("for anyone")
t, err, page, direct = share(files=["shared.txt"], title="Hand-over", signed_in_only=False)
check(not err and page and len(direct) == 1, f"share_open gives a page and a direct link: {t[:300]}")
check(page and page.split("/")[2] not in direct[0], "the direct link does not give the page away")
s, b = req("GET", page); check(s == 200 and b"/keys.js" in b and b"{{" not in b, f"the page opens without a key ({s})")
check(told("opened the page", 4) is None, "loading the page alone (a link preview) is no visit")
s, b = req("GET", page + "/list"); v = json.loads(b)
check(s == 200 and v["title"] == "Hand-over" and v["files"][0]["size"] == 10 and not v["uploads"] and v["you"] is None, f"its list ({s} {b[:200]!r})")
check(told("opened the page") is not None, "bia hears that someone came")
s, b = req("GET", direct[0]); check(s == 200 and b == b"for anyone", f"the direct link downloads the file ({s})")
m = told("downloaded"); check(m is not None and '"shared.txt" (10 B)' in m, f"bia hears of the download: {m}")
s, b = req("POST", page + "/up?name=x.txt", b"x"); check(s == 403, f"uploads are off unless bia allows them ({s})")
s, b = req("GET", "/v1/whoami"); check(s == 401, f"and nothing else opened up ({s})")
t, err, up, _ = share(uploads=True, max_mb=1, signed_in_only=False)
s, b = req("POST", up + "/up?name=..%2F..%2Fph%C3%B8to.jpg", b"\x00" * 300000, ctx=bob); check(s == 200, f"an upload ({s} {b!r})")
m = told("bob uploaded"); check(m is not None and "files/inbox/shares/2/phøto.jpg" in m, f"bia hears who uploaded what: {m}")
f2 = f"{files}/inbox/shares/2/phøto.jpg"
check(os.path.getsize(f2) == 300000 and os.stat(f2).st_uid == BIA_UID, "it is there, whole, and belongs to the files owner")
s, b = req("GET", up + "/list", ctx=bob); check([x["name"] for x in json.loads(b)["sent"]] == ["phøto.jpg"], f"bob sees his upload ({b[:300]!r})")
s, b = req("GET", up + "/list"); check(json.loads(b)["sent"] == [], "others do not")
s, b = req("POST", up + "/up?name=big", b"\x00" * 900000); check(s == 413, f"over the limit is refused ({s})")
t, err, only, d3 = share(files=["shared.txt"], signed_in_only=True)
s, _ = req("GET", d3[0]); s2, b = req("GET", d3[0], ctx=bob); check(s == 401 and s2 == 200, f"signed_in_only needs a key ({s}, {s2})")
t, err = tool("share_open", uploads=True); check(err and "signed_in_only=false" in t, f"a new session must say who it is for: {t}")
t, err, same, _ = share(session=3, signed_in_only=False); s, _ = req("GET", d3[0]); check(same == only and s == 200, f"opened to anyone while it runs, same links ({s})")
share(session=3, signed_in_only=True); s, _ = req("GET", d3[0]); check(s == 401, f"and closed to strangers again ({s})")
_, err, _, _ = share(files=["state/web.json"], signed_in_only=False); check(err, "files/state is never shared")
m = told("still open"); check(m is not None and "session 1" in m, f"open sessions are reminded of: {m}")
t, err = tool("share_list"); check(not err and "session 2" in t and "someone without a key" in t, f"share_list: {t}")
t, err = tool("share_close", session=1); s, _ = req("GET", direct[0]); s2, _ = req("GET", page + "/list")
check(not err and (s, s2) == (410, 410), f"closed: its links are dead ({s}, {s2})")
t, err, again, _ = share(session=1); s, _ = req("GET", direct[0]); check(again == page and s == 200, f"opened again with the same links ({s})")
t, err = tool("share_close", all=True); check(not err and t.count("closed") == 3, f"close all: {t}")
st_s = os.stat(f"{files}/state/web/shares.json"); check(oct(st_s.st_mode & 0o777) == "0o600" and st_s.st_uid == BIA_UID, "the links are kept in a private file")
s, b = req("POST", "/v1/hitl/ab12cd34/finish", {"ok": True, "note": "x"}, ctx=bob); check(s == 403, f"a contact cannot answer root's tasks ({s})")
for path in ("/v1/status", "/v1/pki/certs", "/v1/pki/requests", "/v1/hitl"):
    sa, _ = req("GET", path, ctx=alice); sb, _ = req("GET", path, ctx=bob)
    check(sa == 200 and sb == 403, f"{path}: alice {sa}, bob {sb}")
for who, c, want in (("alice", alice, 101), ("bob", bob, 403)):
    cn = http.client.HTTPSConnection("127.0.0.1", 8443, context=noverify(), timeout=10)
    cn.request("GET", "/ws/shell", headers={**c.headers(), "Upgrade": "websocket", "Connection": "Upgrade", "Sec-WebSocket-Key": base64.b64encode(os.urandom(16)).decode(), "Sec-WebSocket-Version": "13"})
    r = cn.getresponse(); check(r.status == want, f"/ws/shell for {who}: {r.status}")
    cn.close()

# a ban refuses an identity's sessions until lifted
sb = Session(8443, bob, rx=None)
check(sb.hello is not None and sb.hello["me"]["identity"] == "bob", "bob has a session of his own")
txt, err = tool("peer_ban", peer="bob")
check(not err and "banned bob" in txt, f"ban: {txt}")
check(sb.wait(lambda f: False, 3) is None and sb.bye == "banned", f"bob's session is closed: {sb.bye}")
sb2 = Session(8443, bob, rx=None)
check(sb2.bye == "banned", f"bob is refused while banned: {sb2.bye}")
txt, err = tool("peer_unban", peer="bob")
check(not err and "unbanned bob" in txt, f"unban: {txt}")
sb3 = Session(8443, bob, rx=None)
check(sb3.hello is not None, "bob is back after the unban")
a = sb3.act("send", text="hi, bob here")
ib = inbound(lambda n: n["identity"] == "bob")
check(ib is not None and ib["message"] == "hi, bob here", f"bob's message reaches the model: {ib}")
check(os.path.exists(f"{files}/state/web/bob/main.json") and "hi, bob here" not in open(f"{files}/state/web/root/main.json").read(), "each identity has its own chat")

# root names this bia: open web apps hear it at once (their tab title follows), new ones in hello
check(sb3.hello.get("called") == "", f"an unnamed bia says so in hello: {sb3.hello.get('called')!r}")
json.dump({"name": "Fred", "gender": "male"}, open(f"{files}/state/self.json", "w"))
f = sb3.wait(lambda f: f.get("t") == "self", 8)
check(f is not None and f.get("called") == "Fred", f"the open session hears the new name: {f}")
json.dump({"name": "Milo"}, open(f"{files}/state/self.json", "w"))
f = sb3.wait(lambda f: f.get("t") == "self" and f.get("called") == "Milo", 8)
check(f is not None, f"and a rename: {f}")
sa = Session(8443, alice, rx=None)
check(sa.hello is not None and sa.hello.get("called") == "Milo", f"a new session gets the name in hello: {sa.hello and sa.hello.get('called')!r}")

# revoking a certificate closes everything open with it, at once: its chat session and its shell
import socket as _sock
sh = noverify().wrap_socket(_sock.create_connection(("127.0.0.1", 8443), timeout=10), server_hostname="127.0.0.1")
hdrs = "".join(f"{k}: {v}\r\n" for k, v in alice.headers().items())
sh.sendall(f"GET /ws/shell?rows=20&cols=80 HTTP/1.1\r\nHost: 127.0.0.1:8443\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {base64.b64encode(os.urandom(16)).decode()}\r\nSec-WebSocket-Version: 13\r\n{hdrs}\r\n".encode())
head = sh.recv(4096)
check(b" 101 " in head.split(b"\r\n")[0], f"alice opens root's shell ({head[:30]!r})")
s_, b_ = req("GET", "/v1/whoami", ctx=alice)
alice_serial = json.loads(b_)["serial"]
t0 = time.time()
txt, err = tool("pki_revoke", serial=alice_serial)
check(not err and "closed 2 open connection" in txt, f"revoke closes her connections: {txt[:120]}")
check(sa.wait(lambda f: False, 3) is None and sa.bye == "revoked", f"her chat session is told and closed: {sa.bye}")
sh.settimeout(3)
gone = False
try:
    while True:
        d = sh.recv(65536)
        if not d:
            gone = True
            break
except (OSError, _sock.timeout) as e:
    gone = not isinstance(e, _sock.timeout)
check(gone and time.time() - t0 < 5, f"her shell is cut at once ({time.time() - t0:.1f} s)")
s_, _ = req("GET", "/v1/whoami", ctx=alice)
check(s_ == 401, f"and her cookie no longer works ({s_})")

# root has the web app moved to another port: whoever is connected is told where it went
import socket
with socket.socket() as sk:
    sk.bind(("0.0.0.0", 0)); new_port = sk.getsockname()[1]
txt, err = tool("port", port=80000); check(err, f"a port that cannot exist is refused: {txt}")
txt, err = tool("port", port=new_port)
check(not err and f":{new_port}/" in txt and "restart=true" in txt, f"web_port saved: {txt[:90]}")
check(sb3.bye is None and json.load(open(f"{files}/state/web.json"))["port"] == 8443, "nothing moves before the restart")
p.stdin.close(); p.wait(timeout=10)
check(sb3.wait(lambda f: False, 3) is None and sb3.bye_port == new_port, f"the session is told the new port as it closes: bye {sb3.bye} port {sb3.bye_port}")
p = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, text=True, bufsize=1)
threading.Thread(target=reader, daemon=True).start()
rpc("initialize")
for _ in range(100):
    if json.load(open(f"{files}/state/web.json")).get("port") == new_port: break
    time.sleep(0.05)
check(json.load(open(f"{files}/state/web.json")).get("port") == new_port, f"after the restart the web app answers on {new_port}")
sb4 = Session(new_port, bob, rx=None)
check(sb4.hello is not None and sb4.hello["me"]["identity"] == "bob", "bob is back on the new port")
txt, err = tool("port", port=new_port); check(not err and "already answers" in txt, f"the same port again changes nothing: {txt[:60]}")
p.stdin.close(); p.wait(timeout=10)
check(sb4.wait(lambda f: False, 3) is None and sb4.bye is not None and sb4.bye_port is None, f"an ordinary restart names no port: bye {sb4.bye} port {sb4.bye_port}")

# the release step's .biaconfig for root: the password goes into a file, never into the answer
p = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env, text=True, bufsize=1)
threading.Thread(target=reader, daemon=True).start()
rpc("initialize")
txt, err = tool("pki_biaconfig", identity="hank", address="127.0.0.1:8443", hide_password=True)
cfg = txt.split(",")[0]
pwf = txt.split("Its password is in ")[1].split(" ")[0] if "Its password is in " in txt else ""
pw = open(pwf).read().strip() if pwf and os.path.exists(pwf) else ""
check(not err and pw and pw not in txt and "TWO separate messages" in txt, f"hide_password keeps the password out of the answer: {txt[:120]}")
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.kdf.pbkdf2 import PBKDF2HMAC
from cryptography.hazmat.primitives import hashes as _hh
env_ = json.load(open(cfg))
k = PBKDF2HMAC(algorithm=_hh.SHA256(), length=32, salt=base64.b64decode(env_["salt"]), iterations=env_["iter"]).derive(pw.encode())
inner = json.loads(AESGCM(k).decrypt(base64.b64decode(env_["nonce"]), base64.b64decode(env_["data"]), b"biaconfig"))
check(inner["bia"]["addresses"][0] == "127.0.0.1:8443", "and the file opens with the password from the file")
p.stdin.close(); p.wait(timeout=10)

print("RESULT", "FAILED" if check.failed else "PASSED")
