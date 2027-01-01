"""End-to-end: the web app (web/app.js + web/link.js) in a real headless Chrome against a real
bia-mcp-web, driven over the DevTools protocol.

Chrome opens https://127.0.0.1:8443 (bia's own certificate, accepted with a flag). Checks: the
no-key page takes root's .p12 (password 12345678 tried by itself), the browser enrolls a
non-extractable key of its own and signs in; a new tab is in at once with it; the app connects with
protocol 3 and loads the chat, a message both ways, a file from the page (hashed in the page, pulled by bia) and a photo
from bia (pulled by the page, shown as a blob), a second tab open at the same time (both in sync,
both showing "open in 2 places", the note gone once one closes), a message written while bia is down that survives a reload and
reaches bia once it is back, and an open page whose root views work again after bia restarts.

  python3 -I tests/integration/web-app-e2e.py target/debug/bia-mcp-web [chrome]
"""
import base64, hashlib, json, os, shutil, signal, socket, ssl, struct, subprocess, sys, tempfile, threading, time, urllib.request
import http.client

exe = sys.argv[1]
chrome = sys.argv[2] if len(sys.argv) > 2 else next((c for c in (
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/usr/bin/chromium", "/usr/bin/google-chrome") if os.path.exists(c)), None)
if not chrome:
    print("SKIP: no Chrome or Chromium here")
    sys.exit(0)
root = tempfile.mkdtemp(prefix="bia-webapp-e2e-")
files = f"{root}/bia"
os.makedirs(f"{files}/state")
with open(f"{files}/state/self.json", "w") as f:
    json.dump({"name": "Milo"}, f)  # a named bia: the no-key page shows its name
CDP = 9462
failed = []


def check(cond, what):
    print(("ok   " if cond else "FAIL ") + what, flush=True)
    if not cond:
        failed.append(what)


# ---- the web MCP
class Mcp:
    def __init__(self):
        env = dict(os.environ, BIA_FILES=files, BIA_WEB_PORT="8443", BIA_WEB_HTTP_PORT="0")
        self.p = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env, text=True, bufsize=1)
        self.notes, self.results, self.rid = [], {}, 0
        threading.Thread(target=self._read, daemon=True).start()
        self.rpc("initialize")
        for _ in range(200):
            if os.path.exists(f"{files}/state/web.json"):
                break
            time.sleep(0.05)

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

    def rpc(self, method, params=None):
        self.rid += 1
        i = self.rid
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params or {}}) + "\n")
        self.p.stdin.flush()
        for _ in range(3000):
            if i in self.results:
                return self.results.pop(i)
            time.sleep(0.02)
        raise SystemExit(f"no reply to {method}")

    def tool(self, name, **a):
        r = self.rpc("tools/call", {"name": name, "arguments": a})["result"]
        return r["content"][0]["text"], r.get("isError", False)

    def inbound(self, pred, secs=20):
        end = time.time() + secs
        while time.time() < end:
            for n in list(self.notes):
                if n.get("t") == "inbound" and pred(n):
                    self.notes.remove(n)
                    return n
            time.sleep(0.05)
        return None

    def stop(self):
        self.p.send_signal(signal.SIGTERM)
        try:
            self.p.wait(10)
        except subprocess.TimeoutExpired:
            self.p.kill()


web = Mcp()
nov = ssl.create_default_context(); nov.check_hostname = False; nov.verify_mode = ssl.CERT_NONE
c = http.client.HTTPSConnection("127.0.0.1", 8443, context=nov, timeout=10)
for _ in range(40):
    if os.path.exists(f"{files}/state/pki/setup-code"): break
    time.sleep(0.05)
c.request("POST", "/v1/pki/bootstrap/root", body=json.dumps({"code": open(f"{files}/state/pki/setup-code").read().strip()}), headers={"Content-Type": "application/json"})
p12 = c.getresponse().read()
open(f"{root}/root.p12", "wb").write(p12)
subprocess.run(["openssl", "pkcs12", "-in", f"{root}/root.p12", "-passin", "pass:12345678", "-nodes", "-out", f"{root}/root.pem"], check=True, capture_output=True)
# ---- Chrome over the DevTools protocol
prof = f"{root}/chrome"
cr = subprocess.Popen([chrome, "--headless=new", f"--remote-debugging-port={CDP}", f"--user-data-dir={prof}", "--no-first-run",
                       "--no-default-browser-check", "--disable-gpu", "--ignore-certificate-errors", "about:blank"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
# a Chrome left over from an aborted run would keep the port (and its profile): never leave one
import atexit
atexit.register(lambda: cr.poll() is None and cr.kill())
for _ in range(100):
    try:
        ver = json.loads(urllib.request.urlopen(f"http://127.0.0.1:{CDP}/json/version").read())
        break
    except OSError:
        time.sleep(0.1)


class Cdp:
    """The browser endpoint: plain WebSocket, JSON commands, flat sessions."""

    def __init__(self, url):
        host, path = url.split("://", 1)[1].split("/", 1)
        h, port = host.split(":")
        self.s = socket.create_connection((h, int(port)))
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall(f"GET /{path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        buf = b""
        while b"\r\n\r\n" not in buf:
            buf += self.s.recv(1)
        self.id, self.res, self.lock = 0, {}, threading.Lock()
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        def rd(n):
            b = b""
            while len(b) < n:
                c = self.s.recv(n - len(b))
                if not c:
                    raise EOFError
                b += c
            return b
        try:
            while True:
                h = rd(2)
                n = h[1] & 0x7F
                if n == 126:
                    n = struct.unpack(">H", rd(2))[0]
                elif n == 127:
                    n = struct.unpack(">Q", rd(8))[0]
                v = json.loads(rd(n))
                if "id" in v:
                    self.res[v["id"]] = v
        except (EOFError, OSError):
            pass

    def call(self, method, params=None, session=None, wait=60):
        with self.lock:
            self.id += 1
            i = self.id
            msg = {"id": i, "method": method, "params": params or {}}
            if session:
                msg["sessionId"] = session
            p = json.dumps(msg).encode()
            mask = os.urandom(4)
            n = len(p)
            hd = bytes([0x81]) + (bytes([0x80 | n]) if n < 126 else bytes([0x80 | 126]) + struct.pack(">H", n) if n < 65536 else bytes([0x80 | 127]) + struct.pack(">Q", n))
            self.s.sendall(hd + mask + bytes(b ^ mask[k % 4] for k, b in enumerate(p)))
        end = time.time() + wait
        while time.time() < end:
            if i in self.res:
                r = self.res.pop(i)
                if "error" in r:
                    raise RuntimeError(r["error"])
                return r["result"]
            time.sleep(0.01)
        raise TimeoutError(method)


cdp = Cdp(ver["webSocketDebuggerUrl"])
APP = "https://127.0.0.1:8443/"


class Tab:
    def __init__(self):
        self.target = cdp.call("Target.createTarget", {"url": APP})["targetId"]
        self.sess = cdp.call("Target.attachToTarget", {"targetId": self.target, "flatten": True})["sessionId"]

    def js(self, expr, wait=60):
        r = cdp.call("Runtime.evaluate", {"expression": expr, "awaitPromise": True, "returnByValue": True}, self.sess, wait)
        if "exceptionDetails" in r:
            return {"error": r["exceptionDetails"].get("exception", {}).get("description", str(r["exceptionDetails"]))}
        return r["result"].get("value")

    def until(self, expr, secs=20):
        end = time.time() + secs
        while time.time() < end:
            try:
                v = self.js(expr, 3)
                if v and not (isinstance(v, dict) and "error" in v):
                    return v
            except (RuntimeError, TimeoutError):
                pass
            time.sleep(0.2)
        return None

    def reload(self):
        cdp.call("Page.reload", {}, self.sess)

    def close(self):
        # like a person closing the tab: the page's pagehide runs (Target.closeTarget would
        # kill the renderer without it)
        try:
            cdp.call("Page.close", {}, self.sess, 10)
        except (RuntimeError, TimeoutError):
            cdp.call("Target.closeTarget", {"targetId": self.target})


LOADED = "typeof S !== 'undefined' && S.wsOk && S.cache.get('main') && !S.cache.get('main').loading"

# ---- no key yet: the no-key page takes root's .p12; the browser enrolls a key of its own
t1 = Tab()
check(t1.until("!document.getElementById('boot').hidden && !!document.querySelector('#boot input[type=file]')", 20) is not None, "a browser without a key gets the no-key page")
check(t1.until("document.querySelector('#boot h1') && document.querySelector('#boot h1').textContent === 'Milo'", 10) is not None,
      "the no-key page shows the bia's name instead of plain bia")
doc = cdp.call("DOM.getDocument", {}, t1.sess)
node = cdp.call("DOM.querySelector", {"nodeId": doc["root"]["nodeId"], "selector": "#boot input[type=file]"}, t1.sess)["nodeId"]
cdp.call("DOM.setFileInputFiles", {"nodeId": node, "files": [f"{root}/root.p12"]}, t1.sess)
check(t1.until(LOADED, 40) is not None, "root's .p12 opens by itself (12345678) and the app connects (protocol 3)")
rec = t1.js("BiaKeys.current().then(r => r && {identity: r.identity, serial: r.serial, extractable: r.key.extractable, alg: r.key.algorithm.name})")
boot_serial = subprocess.run(["openssl", "x509", "-noout", "-serial"], input=open(f"{root}/root.pem", "rb").read(), capture_output=True).stdout.decode().split("=")[-1].strip().lower()
check(rec and rec["identity"] == "root" and rec["extractable"] is False and rec["alg"] == "ECDSA", f"the browser keeps a non-extractable key of its own: {rec}")
check(rec and rec["serial"] and not boot_serial.endswith(rec["serial"].lower()) and rec["serial"].lower() not in boot_serial, f"with its own certificate, not the imported one ({rec and rec['serial']} vs {boot_serial})")
check(t1.js("document.cookie.includes('bia_s')") is False, "the session cookie is out of the page's reach (HttpOnly)")
n = web.inbound(lambda n: n["identity"] == "system" and n["message"].startswith("[web key] root's browser"), 10)
check(n is not None and rec and rec["serial"][:8] in n["message"] and "HeadlessChrome" in n["message"] or (n is not None and "Chrome" in n["message"]),
      f"the model hears that root's browser made a key of its own: {n and n['message'][:160]}")
root_browser = rec["serial"] if rec else ""
listed, _ = web.tool("pki_list")
row = next((l for l in listed.splitlines() if rec and l.startswith(rec["serial"])), "")
check("[browser key from" in row and "127.0.0.1" in row, f"pki_list shows where it came from: {row}")
if os.environ.get("DEBUG"):
    print(t1.js("JSON.stringify({wsOk: S.wsOk, cur: S.cur, route: S.route, st: S.linkState, cache: [...S.cache.keys()], c: S.cache.get('main') && {loading: S.cache.get('main').loading, n: S.cache.get('main').list.length}, w: innerWidth, hash: location.hash, err: window.__err})"))
check(web.inbound(lambda n: n["identity"] == "system" and n["message"].startswith("[web open] root connected")) is not None, "bia hears root connected")
check(t1.js("S.link.hello.proto") == 3 and t1.js("document.querySelectorAll('#chatList .citem').length") == 1, "one chat in the list")
t1.js("go('chat/main')")
check(t1.until("!!document.querySelector('#msgsIn') && S.cur === 'main'", 10) is not None, "the chat opens")

# ---- a message both ways
t1.js("void sendMessage({text: 'hello from the app', files: []})")
n = web.inbound(lambda n: n["identity"] == "root" and n["message"] == "hello from the app")
check(n is not None and n["id"].startswith("w"), f"the page's message reaches bia with the page's id: {n}")
check(t1.until("[...document.querySelectorAll('#msgsIn .mrow.out')].some(r => r.textContent.includes('hello from the app')) && !(S.pending.get('main') || []).length", 10) is not None,
      "its bubble becomes the stored message")
web.tool("send", identity="root", channel="web", text="hi app")
check(t1.until("document.querySelector('#msgsIn').textContent.includes('hi app')", 10) is not None, "bia's answer shows up live")

# ---- a file from the page: hashed there, pulled by bia over the socket
size = 300_000
data = bytes((i * 7) % 251 for i in range(size))
t1.js(f"(() => {{ const u = new Uint8Array({size}); for (let i = 0; i < u.length; i++) u[i] = (i * 7) % 251; void sendMessage({{text: 'with a file', files: [new File([u], 'page.bin')]}}); }})()")
n = web.inbound(lambda n: n["identity"] == "root" and "with a file" in n["message"], 30)
got = n and [l[2:].split(" (")[0] for l in n["message"].splitlines() if l.startswith("- ")]
check(bool(got) and open(f"{files}/{got[0]}", "rb").read() == data, f"bia got the page's file intact: {got}")

# ---- a photo from bia: pulled by the page, shown from a blob
png = base64.b64decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP8z8DAwMDAxMDAwMDAAAANBAEB3rFzxQAAAABJRU5ErkJggg==")
open(f"{files}/dot.png", "wb").write(png)
web.tool("send", identity="root", channel="web", text="a photo", files=[f"{files}/dot.png"])
src = t1.until("(() => { const i = [...document.querySelectorAll('#msgsIn .media img')].pop(); return i && i.complete && i.naturalWidth > 0 && i.src; })()", 20)
check(bool(src) and src.startswith("blob:"), f"the photo is shown from what the page pulled: {src}")
pulled = t1.js("(async () => { const i = [...document.querySelectorAll('#msgsIn .media img')].pop(); return (await (await fetch(i.src)).arrayBuffer()).byteLength; })()")
check(pulled == len(png), f"…intact ({pulled} bytes)")

# ---- a markdown file from bia opens formatted in the viewer, its source one click away
open(f"{files}/notes.md", "w").write("# Manifest\n\n## Rules\n\nOne **referee** decides: `submit()`.\n\n- first\n  - nested\n- second\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```sh\nmake test\n```\n\n<script>window.__mdx = 1</script><img src=x onerror=\"window.__mdx = 2\">\n\n[bad](javascript:window.__mdx=3) and https://ownbia.com\n")
web.tool("send", identity="root", channel="web", text="the notes", files=[f"{files}/notes.md"])
t1.until("(() => { const d = [...document.querySelectorAll('#msgsIn .doc')].pop(); return d && d.textContent.includes('notes.md'); })()", 20)
t1.js("[...document.querySelectorAll('#msgsIn .doc')].pop().click()")
got = t1.until("""(() => { const d = document.querySelector('.viewer .mdview'); return d && JSON.stringify({
  h1: d.querySelector('h1')?.textContent, h2: d.querySelector('h2')?.textContent, b: d.querySelector('strong')?.textContent,
  nested: d.querySelectorAll('ul ul li').length, th: d.querySelector('table th')?.textContent, pre: d.querySelector('pre code')?.textContent,
  html: !d.querySelector('script, img'), shown: d.textContent.includes('<script>'), bad: d.querySelector('a[href^="javascript"]') !== null,
  link: d.querySelector('a[href="https://ownbia.com"]')?.target, lib: !!window.markdownit}); })()""", 20)
time.sleep(0.5)
check(got and json.loads(got) == {"h1": "Manifest", "h2": "Rules", "b": "referee", "nested": 1, "th": "a", "pre": "make test\n",
                                  "html": True, "shown": True, "bad": False, "link": "_blank", "lib": True}, f"a markdown file shows as a document (markdown-it): {got}")
check(t1.js("window.__mdx === undefined") is True, "…and HTML or javascript: links in it do not run")
t1.js("document.querySelector('.viewer .vmdflip').click()")
raw = t1.js("(() => { const p = document.querySelector('.viewer pre.editor'); return p && p.textContent; })()")
check(bool(raw) and raw.startswith("# Manifest") and t1.js("!document.querySelector('.viewer .mdview')") is True, "…and its source one click away")
t1.js("document.querySelector('.viewer .vmdflip').click()")
check(t1.js("!!document.querySelector('.viewer .mdview') && document.querySelectorAll('.viewer .vmdflip').length === 1") is True, "…and back to formatted")
t1.js("document.querySelector('.viewer .vtop [title=Close]').click()")
open(f"{files}/plain.txt", "w").write("# not markdown\n")
web.tool("send", identity="root", channel="web", text="plain", files=[f"{files}/plain.txt"])
t1.until("(() => { const d = [...document.querySelectorAll('#msgsIn .doc')].pop(); return d && d.textContent.includes('plain.txt'); })()", 20)
t1.js("[...document.querySelectorAll('#msgsIn .doc')].pop().click()")
raw = t1.until("(() => { const p = document.querySelector('.viewer pre.editor'); return p && p.textContent !== 'Loading…' && p.textContent; })()", 20)
check(raw == "# not markdown\n" and t1.js("!document.querySelector('.viewer .mdview') && !document.querySelector('.viewer .vmdflip')") is True, f"a .txt file stays plain text: {raw!r}")
t1.js("document.querySelector('.viewer .vtop [title=Close]').click()")

# ---- settings: the agent CA can be downloaded, in both forms, with its fingerprint shown
t1.js("go('settings')")
c = http.client.HTTPSConnection("127.0.0.1", 8443, context=ssl._create_unverified_context())
c.request("GET", "/.well-known/bia.json")
ca_sha = json.loads(c.getresponse().read())["ca_sha256"]
shown = t1.until("(() => { const e = document.querySelector('#caSha'); return e && e.textContent; })()", 15)
check(bool(shown) and shown.replace(":", "").lower() == ca_sha, f"settings show the CA fingerprint: {shown}")
check(t1.js("!!document.querySelector('#caPem') && !!document.querySelector('#caDer')") is True, "…with buttons for bia-ca.crt and the .cer")
t1.js("window.__dl = []; window.__click = HTMLAnchorElement.prototype.click; HTMLAnchorElement.prototype.click = function () { window.__dl.push([this.getAttribute('href'), this.download]); }")
t1.js("document.querySelector('#caPem').click(); document.querySelector('#caDer').click()")
dl = json.loads(t1.js("JSON.stringify(window.__dl)"))
t1.js("HTMLAnchorElement.prototype.click = window.__click")
check(dl == [["/v1/pki/ca", "bia-ca.crt"], ["/v1/pki/ca?format=der", "bia-ca.cer"]], f"the buttons download both files: {dl}")
got = t1.js("""(async () => {
  const hex = async b => [...new Uint8Array(await crypto.subtle.digest('SHA-256', b))].map(x => x.toString(16).padStart(2, '0')).join('');
  const der = await (await fetch('/v1/pki/ca?format=der')).arrayBuffer();
  const pem = await (await fetch('/v1/pki/ca')).text();
  const b = Uint8Array.from(atob(pem.replace(/-----[^-]+-----/g, '').replace(/\\s+/g, '')), c => c.charCodeAt(0));
  return [await hex(der), await hex(b.buffer)];
})()""")
check(got == [ca_sha, ca_sha], "both downloads are the CA with that fingerprint")

# ---- bia's own icon: web_icon changes tab, chat picture and manifest in the open page; default restores
def solid_png(side, rgb):
    import zlib
    row = b"\x00" + bytes(rgb) * side
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", side, side, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(row * side)) + chunk(b"IEND", b"")
PAGE_ICON = "JSON.stringify({rev: ICON_REV, tab: document.querySelector('link[rel=icon]').getAttribute('href'), man: document.querySelector('link[rel=manifest]').getAttribute('href'), imgs: [...document.querySelectorAll('img.bia-icon')].map(i => i.getAttribute('src').slice(0, 30))})"
t1.js("go('chat/main')")
check(json.loads(t1.js(PAGE_ICON))["rev"] == "", "the page starts with the built-in icon")
open(f"{files}/face.png", "wb").write(solid_png(600, (20, 160, 90)))
said = web.tool("icon", path="face.png")
check("new icon" in said[0] and not said[1], f"web_icon takes a picture: {said[0][:80]}")
rev = t1.until("ICON_REV", 10)
st = json.loads(t1.js(PAGE_ICON))
check(bool(rev) and st["tab"] == f"/icon-192.png?v={rev}" and st["man"].endswith(f"?v={rev}"), f"the open page follows at once: {st}")
check(len(st["imgs"]) >= 1 and all(i == f"/icon-192.png?v={rev}" for i in st["imgs"]), "…bia's picture in the chat too")
sizes = t1.js("""(async () => {
  const m = await (await fetch('/manifest.webmanifest')).json();
  const dim = async u => { const b = await createImageBitmap(await (await fetch(u)).blob()); return b.width + 'x' + b.height; };
  const px = async u => { const b = await createImageBitmap(await (await fetch(u)).blob()); const c = new OffscreenCanvas(1, 1).getContext('2d'); c.drawImage(b, -5, -5); return [...c.getImageData(0, 0, 1, 1).data].join(','); };
  return JSON.stringify({icons: m.icons.map(i => i.src + ' ' + i.sizes), d: [await dim(m.icons[0].src), await dim(m.icons[1].src), await dim('/apple-touch-icon.png')], px: await px('/icon-512.png'), fav: await px('/favicon.ico'), index: (await (await fetch('/')).text()).includes('/icon-192.png?v=')});
})()""")
sz = json.loads(sizes)
check(sz["icons"] == [f"/icon-192.png?v={rev} 192x192", f"/icon-512.png?v={rev} 512x512"] and sz["d"] == ["192x192", "512x512", "180x180"], f"the manifest and the icon addresses serve it in every size: {sz}")
check(sz["px"] == "20,160,90,255" and sz["fav"] == "20,160,90,255" and sz["index"], "…the very picture, and a freshly loaded page starts with it")
bad = web.tool("icon", path="nothing-here.png")
check(bad[1] and t1.js("ICON_REV") == rev, f"a missing file is refused and the icon stays: {bad[0][:60]}")
check("built-in" in web.tool("icon", path="default")[0], "web_icon(default) goes back")
check(t1.until("ICON_REV === ''", 10) is not None and json.loads(t1.js(PAGE_ICON))["tab"] == "/icon.svg", "…and the page follows")
m = json.loads(t1.js("(async () => JSON.stringify((await (await fetch('/manifest.webmanifest')).json()).icons.map(i => i.sizes)))()"))
check(m == ["192x192", "512x512", "any"], f"the built-in manifest has a 512 icon for installing: {m}")

# ---- installing on a phone: a banner and steps in a phone's browser, the browser's own dialog when it has one
UA_ANDROID = "Mozilla/5.0 (Linux; Android 16; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Mobile Safari/537.36"
UA_IOS = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1"
ua = lambda u: t1.js("Object.defineProperty(navigator, 'userAgent', {get: () => %s, configurable: true}); renderInstallAsk(); renderSettings(); 1" % json.dumps(u))
def shot(name):
    # SHOTS=<folder>: phone-size pictures of the install banner and steps, to look at
    d = os.environ.get("SHOTS")
    if not d:
        return
    cdp.call("Emulation.setDeviceMetricsOverride", {"width": 390, "height": 844, "deviceScaleFactor": 2, "mobile": True}, t1.sess)
    time.sleep(0.7)
    open(f"{d}/{name}.png", "wb").write(base64.b64decode(cdp.call("Page.captureScreenshot", {"format": "png"}, t1.sess)["data"]))
    cdp.call("Emulation.clearDeviceMetricsOverride", {}, t1.sess)
    time.sleep(0.3)
# the offer is an entry under Recommendations in the sidebar (it replaced a banner people closed unread)
ASK = "(() => { const e = [...document.querySelectorAll('#recoList .reco')].find(x => x.textContent.includes('as an app')); return JSON.stringify({shown: !!e && !document.querySelector('#recoList').hidden, text: e ? e.textContent : ''}); })()"
t1.js("go('settings')")
# Chrome itself may already have offered its dialog here (the manifest is installable): then a
# computer gets the entry and the Install card in Settings; without it, nothing
offered = t1.js("!!INSTALL.ev")
print(f"     (this Chrome offered its own install dialog: {offered})")
check(json.loads(t1.js(ASK))["shown"] is offered and t1.js("!!document.querySelector('#installCard')") is offered, "a computer's browser is offered installing only with the browser's dialog")
t1.js("INSTALL.ev = null; renderInstallAsk(); renderSettings(); 1")
check(json.loads(t1.js(ASK))["shown"] is False and t1.js("!!document.querySelector('#installCard')") is False, "…and nothing without it")
ua(UA_ANDROID)
a = json.loads(t1.js(ASK))
check(a["shown"] and "Install Milo as an app" in a["text"] and "notifications that arrive" in a["text"], f"Android's browser gets the entry: {a}")
check("Recommendations" in t1.js("document.querySelector('#recoList').textContent"), "…under Recommendations")
shot("android-settings")
t1.js("go('')"); shot("android-reco"); t1.js("go('settings')")
card = t1.js("document.querySelector('#installCard').textContent")
check("Add to Home screen" in card and "CA" in card, "…and Settings explain the menu way and the CA")
t1.js("""window.__asked = 0; (() => { const e = new Event('beforeinstallprompt'); e.prompt = () => { window.__asked++; }; e.userChoice = Promise.resolve({outcome: 'accepted'}); window.dispatchEvent(e); })()""")
check(t1.js("!!document.querySelector('#installCard button')") is True, "the browser offers its dialog: Settings get an Install button")
t1.js("[...document.querySelectorAll('#recoList .reco')].find(x => x.textContent.includes('as an app')).click()")
check(t1.until("window.__asked === 1 && !JSON.parse(%s).shown && !document.querySelector('#installCard')" % ASK, 10) is not None, "one tap opens the browser's own dialog; installed, the entry is gone")
t1.js("INSTALL.done = false; 1")
ua(UA_IOS)
a = json.loads(t1.js(ASK))
card = t1.js("document.querySelector('#installCard').textContent")
check(a["shown"] and "Add to Home Screen" in card and "Share" in card, f"an iPhone's browser gets the entry and the Home Screen steps: {a}")
t1.js("[...document.querySelectorAll('#recoList .reco')].find(x => x.textContent.includes('as an app')).click()")
check(t1.until("(() => { const m = document.querySelector('.modal'); return m && m.textContent.includes('Add to Home Screen'); })()", 5) is not None, "…a tap on it shows them")
shot("ios-steps")
t1.js("document.querySelector('.modal').close(0); window.BiaApp = {}; renderInstallAsk(); renderSettings(); 1")
check(json.loads(t1.js(ASK))["shown"] is False and t1.js("!!document.querySelector('#installCard')") is False, "inside the bia deploy app nothing is offered")
t1.js("delete window.BiaApp; renderInstallAsk(); 1")
t1.js("S.prefs.recoHidden = ['install']; savePrefs(); renderReco(); 1")
check(json.loads(t1.js(ASK))["shown"] is False, "hidden from its menu, the entry stays hidden")
t1.js("S.prefs.recoHidden = []; savePrefs(); renderReco(); 1")
# notifications: an entry while the browser has not been asked yet
t1.js("Object.defineProperty(Notification, 'permission', {get: () => 'default', configurable: true}); renderReco(); 1")
check("Turn on notifications" in t1.js("document.querySelector('#recoList').textContent"), "notifications not decided yet: an entry")
t1.js("Object.defineProperty(Notification, 'permission', {get: () => 'denied', configurable: true}); renderReco(); 1")
check("Turn on notifications" not in t1.js("document.querySelector('#recoList').textContent"), "…gone once the browser's prompt was refused")
t1.js("delete Notification.permission; renderReco(); 1")
ua("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36")
# ---- the connected phone: the QR popup, the linked phone's page, unlinking
t1.js("go('phone')")
check(t1.until("!!document.querySelector('#phoneNow .btn')", 10) is not None, "no phone yet: the page offers to connect one"); shot("phone-none")
t1.js("document.querySelector('#phoneNow .btn').click()")
check(t1.until("(() => { const i = document.querySelector('.qrimg'); return i && i.naturalWidth > 300; })()", 10) is not None and os.path.exists(f"{files}/phone/qr.png"), "Show the QR code pops it up"); shot("phone-qr")
t1.js("[...document.querySelectorAll('.modal .mfoot .btn')].pop().click()")
t1.js("[...document.querySelectorAll('#phoneNow .btn')].pop().click()")
check(t1.until("!S.phone.pairing_until", 10) is not None and not os.path.exists(f"{files}/phone/qr.png"), "Cancel drops the code")
os.makedirs(f"{files}/state/web", exist_ok=True)
json.dump({"identity": "phone-mi-a2", "serial": "00ff", "name": "Xiaomi Mi A2", "paired_at": int(time.time()) - 9000, "last_seen": int(time.time()) - 600, "away_told": True,
           "status": {"android": "9", "app": "2.12.0", "battery": 41, "charging": False, "lock": False, "root": True, "wifi": {"ssid": "<b>Home</b>", "level": 3, "ip": "192.168.1.183"},
                      "mobile": {"sim": "ready", "sim_operator": "elisa", "sim_country": "ee", "network": "Movistar", "roaming": True, "number": "+37250000000", "level": 4, "data": False}}},
          open(f"{files}/state/web/phone.json", "w"))
check(t1.until("document.querySelector('#phoneNow').textContent.includes('Movistar')", 10) is not None, "the linked phone shows with its SIM and Wi-Fi")
check(t1.js("document.querySelector('#phoneNow').textContent.includes('<b>Home</b>') && !document.querySelector('#phoneNow b')") is True, "a network's name is text, not HTML")
check(t1.js("document.querySelector('#toolList').textContent.includes('Xiaomi Mi A2')") is True, "and in the sidebar"); shot("phone-linked")
os.makedirs(f"{files}/phone", exist_ok=True)
with open(f"{files}/phone/history.jsonl", "w") as f:
    for c, d, t in (("+34600111222", "in", "Hola, <i>are</i> you there?"), ("MyBank", "in", "Your code is 123456"), ("+34600111222", "out", "Yes, tell me")):
        f.write(json.dumps({"chat": c, "dir": d, "id": "x", "text": t, "at": int(time.time()) - 60}) + "\n")
t1.js("go('phonesms')")
check(t1.until("[...document.querySelectorAll('#phoneSms .ctitle')].map(e => e.textContent).join() === '+34600111222,MyBank'", 10) is not None, "bia's SMS, the newest conversation first"); shot("phone-sms")
t1.js("document.querySelector('#phoneSms .citem').click()")
check(t1.until("document.querySelectorAll('#phoneSms .card').length === 2 && document.querySelector('#phoneSms').textContent.includes('<i>are</i>') && !document.querySelector('#phoneSms i')", 10) is not None, "a conversation opens, its text is text"); shot("phone-sms-chat")
t1.js("go('phonewifi')")
check(t1.until("document.querySelector('#phoneWifi').textContent.includes('is not connected now')", 15) is not None, "the Wi-Fi page of a phone that is away says so"); shot("phone-wifi-away")
t1.js("go('phone')")
t1.until("!!document.querySelector('#phoneNow .btn.danger')", 10)
t1.js("document.querySelector('#phoneNow .btn.danger').click()")
t1.until("!!document.querySelector('.modal .btn.danger')", 5)
t1.js("document.querySelector('.modal .btn.danger').click()")
check(t1.until("!S.phone.linked", 10) is not None and not os.path.exists(f"{files}/state/web/phone.json"), "Unlink, asked once more, forgets it")

t1.js("go('chat/main')")

# ---- several tabs at once: both connected, in sync, and told how many are open
t2 = Tab()
check(t2.until(LOADED, 30) is not None, "a second tab connects at once while the first is open")
check(t1.until("S.sessions === 2", 15) is not None and t2.js("S.sessions") == 2, "both tabs know 2 are open")
note = "document.querySelector('#sessionsNote')"
check(t1.js(f"!{note}.hidden && {note}.textContent.includes('2 places')") is True, "the first tab shows 'Open in 2 places'")
check(t2.js(f"!{note}.hidden") is True, "so does the second")
t1.js("void sendMessage({text: 'typed in the first tab', files: []})")
check(t2.until("[...(S.cache.get('main').byId || new Map()).values()].some(m => m.text === 'typed in the first tab')", 15) is not None, "a message from the first tab shows in the second")
web.tool("send", identity="root", channel="web", text="bia to both tabs")
for t, n in ((t1, "first"), (t2, "second")):
    check(t.until("[...(S.cache.get('main').byId || new Map()).values()].some(m => m.text === 'bia to both tabs')", 15) is not None, f"bia's message reaches the {n} tab")
t1.close()
check(t2.until(f"S.sessions === 1 && {note}.hidden", 30) is not None, "once the first tab is closed, the second is alone again and the note goes")

# ---- written while bia is down, the tab closed: the next tab sends it once bia is back
web.stop()
check(t2.until("!S.wsOk", 20) is not None, "the page notices bia is gone")
t2.js("void sendMessage({text: 'written offline', files: []})")
check(t2.until("(S.pending.get('main') || []).some(p => p.text === 'written offline') && S.link.out.size === 1", 10) is not None, "it waits in the outbox")
time.sleep(1)
t2.close()
web = Mcp()
t3 = Tab()
n = web.inbound(lambda n: n["identity"] == "root" and n["message"] == "written offline", 60)
check(n is not None, "a new tab finds it in IndexedDB and it reaches bia once bia is back")
check(web.inbound(lambda n: n["identity"] == "root" and n["message"] == "written offline", 3) is None, "…once")
check(t3.until(LOADED, 30) is not None and t3.until("!(S.pending.get('main') || []).length && S.link.out.size === 0", 10) is not None, "the new tab is online with nothing waiting")
web.tool("send", identity="root", channel="web", text="welcome back")
t3.js("go('chat/main')")
check(t3.until("document.querySelector('#msgsIn') && document.querySelector('#msgsIn').textContent.includes('welcome back')", 15) is not None, "and gets bia's messages live")

# ---- bia restarts under an open page (an update, a reboot): its sessions were in memory, so
# the page signs in again once the bus is back; the root views (console, status, tasks) work
# without a reload (they used to answer 401 for up to 25 minutes)
web.stop()
check(t3.until("!S.wsOk", 20) is not None, "the open page notices bia restarting")
web = Mcp()
check(t3.until("S.wsOk", 30) is not None, "the bus is back by itself")
ROOT_OK = "fetch('/v1/status', {credentials: 'same-origin', cache: 'no-store'}).then(r => r.status)"
got = None
for _ in range(30):
    got = t3.js(ROOT_OK)
    if got == 200:
        break
    time.sleep(0.5)
check(got == 200, f"root requests work again after the restart without a reload (status {got})")

# a named bia: its name in the chat list and the chat header, not plain "bia"
names = json.loads(t3.js("JSON.stringify({ list: (document.querySelector('#chatList') || {}).textContent || '', head: (document.querySelector('#chatHead') || {}).textContent || '' })"))
check(names["list"].startswith("Milo") and names["head"].startswith("Milo"), f"the chat list and header show the bia's name: {names}")

# day labels are sticky in one list: only the newest one scrolled past may show (they used to pile up on top)
DAYS = """(async () => {
  const box = document.querySelector('#msgsIn'), sc = document.querySelector('#msgs'), tail = document.querySelector('#tail');
  for (const d of ['Monday, November 16', 'Wednesday, November 18', 'Yesterday']) {
    box.insertBefore(h('div', { class: 'daysep test-day' }, d), tail);
    box.insertBefore(h('div', { class: 'test-day', style: 'height:900px' }), tail);
  }
  sc.scrollTop = sc.scrollHeight;
  onMsgsScroll();
  await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
  const seen = [...box.querySelectorAll('.daysep.test-day')].filter(e => getComputedStyle(e).visibility !== 'hidden').map(e => e.textContent);
  sc.scrollTop = sc.scrollHeight - 900 - sc.clientHeight - 300;  // back up into "Wednesday"
  onMsgsScroll();
  await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
  const up = [...box.querySelectorAll('.daysep.test-day')].filter(e => getComputedStyle(e).visibility !== 'hidden' && e.getBoundingClientRect().top < sc.getBoundingClientRect().top + 40).map(e => e.textContent);
  box.querySelectorAll('.test-day').forEach(e => e.remove());
  return JSON.stringify({ seen, up });
})()"""
d = json.loads(t3.js(DAYS))
check(d["seen"] == ["Yesterday"], f"stuck day labels don't pile up: only the newest shows {d['seen']}")
check(d["up"] == ["Wednesday, November 18"], f"scrolling back shows the earlier day again {d['up']}")

# ---- bia cloud's first access: the .biaconfig in the link, the password typed in the page
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from webbus import Cred, request
st, b = request(8443, "POST", "/v1/pki/biaconfig", {"identity": "erin", "address": "127.0.0.1:8443", "name": "Cloud bia"}, cred=Cred(f"{root}/root.pem"))
made = json.loads(b) if st == 200 else {}
check(st == 200 and made.get("password"), f"root makes a .biaconfig for erin ({st})")
blob = base64.urlsafe_b64encode(base64.b64decode(made.get("file", ""))).rstrip(b"=").decode()
ctx = cdp.call("Target.createBrowserContext")["browserContextId"]  # empty storage, like another browser
t4 = Tab.__new__(Tab)
t4.target = cdp.call("Target.createTarget", {"url": APP + "#biaconfig=" + blob, "browserContextId": ctx})["targetId"]
t4.sess = cdp.call("Target.attachToTarget", {"targetId": t4.target, "flatten": True})["sessionId"]
check(t4.until("!!document.querySelector('.pwbig-in')", 20) is not None, "the link opens the page, which asks for the password")
check(t4.js("location.hash") == "", "the file is gone from the address bar at once")
t4.js("document.querySelector('.pwbig-in').value = 'not it'; document.querySelector('.pwbig-go').click(); 1")
check(t4.until("document.querySelector('.pwbig-label') && document.querySelector('.pwbig-label').textContent.includes('does not open')", 20) is not None, "a wrong password is told")
t4.js(f"document.querySelector('.pwbig-in').value = {json.dumps(made.get('password', ''))}; document.querySelector('.pwbig-go').click(); 1")
check(t4.until(LOADED, 40) is not None and t4.js("S.me.identity") == "erin", "the right one signs erin in")
rec = t4.js("BiaKeys.current().then(r => r && {identity: r.identity, extractable: r.key.extractable})")
check(rec == {"identity": "erin", "extractable": False}, f"with a key of this browser's own: {rec}")
t4.close()

# ---- a bia deploy app opens the browser with the .p12 in the link (here frank's, bia's default password)
st, b = request(8443, "POST", "/v1/pki/issue", {"identity": "frank", "role": "user", "trust": "normal"}, cred=Cred(f"{root}/root.pem"))
st2, frank_p12 = request(8443, "GET", json.loads(b)["path"]) if st == 200 else (st, b"")
check(st2 == 200 and len(frank_p12) > 500, f"a .p12 for frank ({st}/{st2})")
ctx2 = cdp.call("Target.createBrowserContext")["browserContextId"]
t5 = Tab.__new__(Tab)
link = APP + "#p12=" + base64.urlsafe_b64encode(frank_p12).rstrip(b"=").decode() + "&settings"
t5.target = cdp.call("Target.createTarget", {"url": link, "browserContextId": ctx2})["targetId"]
t5.sess = cdp.call("Target.attachToTarget", {"targetId": t5.target, "flatten": True})["sessionId"]
check(t5.until(LOADED, 40) is not None and t5.js("S.me.identity") == "frank", "a #p12= link signs frank in by itself (12345678)")
check(t5.js("location.hash") == "#settings", f"the key leaves the address, the page part stays: {t5.js('location.hash')!r}")
t5.close()

# ---- a link bia sent with a one-time key (system_app_link): a new browser signs up with it
tok = os.urandom(16).hex()
os.makedirs(f"{files}/state/applink", exist_ok=True)
json.dump({"identity": "gina", "trust": "normal", "created": int(time.time())}, open(f"{files}/state/applink/{tok}.json", "w"))
ctx3 = cdp.call("Target.createBrowserContext")["browserContextId"]
def fresh(url):
    t = Tab.__new__(Tab)
    t.target = cdp.call("Target.createTarget", {"url": url, "browserContextId": ctx3})["targetId"]
    t.sess = cdp.call("Target.attachToTarget", {"targetId": t.target, "flatten": True})["sessionId"]
    return t
t6 = fresh(APP + "#enroll=" + tok)
check(t6.until(LOADED, 40) is not None and t6.js("S.me.identity") == "gina", "a link with a key signs a new browser up as the person it was sent to")
check(t6.js("location.hash") == "" and not os.path.exists(f"{files}/state/applink/{tok}.json"), "the token leaves the address and works only once")
rec = t6.js("BiaKeys.current().then(r => r && {identity: r.identity, extractable: r.key.extractable})")
check(rec == {"identity": "gina", "extractable": False}, f"with a key made in the browser: {rec}")
t6.close()
ctx4 = cdp.call("Target.createBrowserContext")["browserContextId"]
ctx3 = ctx4
t7 = fresh(APP + "#enroll=" + tok)
check(t7.until("!document.getElementById('boot').hidden && document.body.innerText.includes('already used or has lapsed')", 20) is not None, "the same link in another browser says it was used")
t7.close()

# ---- bia cloud's "Open bia": root (the cloud's spare key) mints a one-time root link
st, _ = request(8443, "POST", "/v1/pki/link", {})
check(st in (401, 403), f"nobody signed in gets no root link ({st})")
st, b = request(8443, "POST", "/v1/pki/link", {"path": "/"}, cred=Cred(f"{root}/root.pem"))
rl = json.loads(b) if st == 200 else {}
check(st == 200 and "#enroll=" in rl.get("url", "") and rl.get("expires_in") == 600, f"root mints a one-time link: {st} {rl}")
ctx3 = cdp.call("Target.createBrowserContext")["browserContextId"]
t9 = fresh(APP + "#enroll=" + rl.get("token", ""))
check(t9.until(LOADED, 40) is not None and t9.js("S.me.identity") == "root", "the link signs a new browser in as root")

# ---- a note for root (the spare key's password) pops up like a login QR, never to the model
note = {"title": "Spare key", "text": "Keep this password safe.", "secret": "qwer-tyui-opas-dfgh",
        "button": "I saved it in a safe place", "notice": "Ask root to keep it safe."}
st, b = request(8443, "POST", "/v1/notes", note, cred=Cred(f"{root}/root.pem"))
nid = json.loads(b).get("id", "") if st == 200 else ""
check(st == 200 and len(nid) == 16, f"root leaves a note: {st} {b[:80]!r}")
ib = web.inbound(lambda n: "[root note]" in json.dumps(n), 10)
check(ib is not None and "qwer" not in json.dumps(ib) and "Ask root to keep it safe." in json.dumps(ib), "the model hears a note waits, without its secret")
shown = t9.until("[...document.querySelectorAll('.notesecret code')].map(e => e.textContent).join() || null", 15)
check(shown == "qwer-tyui-opas-dfgh", f"the page pops the note up with its secret: {shown!r}")
t9.js("[...document.querySelectorAll('.modal .mfoot .btn')].find(b => b.textContent.includes('safe place')).click(); 1")
gone = t9.until("document.querySelector('.notesecret') ? null : true", 10)
check(gone and not os.listdir(f"{files}/state/web/notes"), "its button closes it, and bia deletes it")
t9.close()

# ---- human tasks live in the app (#task/<id>): a new browser signs up and lands on the task; tasks are
# for root trust only, a contact lands in the chat
os.makedirs(f"{files}/state/hitl", exist_ok=True)
def put_task(tid, **kw):
    json.dump({"id": tid, "title": "Test task", "message": "line one\nline two", "status": "pending", "created": int(time.time()), **kw}, open(f"{files}/state/hitl/{tid}.json", "w"))
def result(tid):
    for _ in range(50):
        try: return json.load(open(f"{files}/state/hitl/{tid}.result"))
        except (OSError, ValueError): time.sleep(0.1)
put_task("ab12cd34")
put_task("cd34ab12", kind="chatgpt", stage="model", email="a@example.com", model="m-2", models=[{"id": "m-1"}, {"id": "m-2", "name": "Two", "ctx": 128000}])
def grant(who, trust):
    t = os.urandom(16).hex()
    json.dump({"identity": who, "trust": trust, "created": int(time.time())}, open(f"{files}/state/applink/{t}.json", "w"))
    return t
for who, trust, want in (("gina", "normal", "/#chat/main"), ("rita", "root", "/#task/ab12cd34")):
    ctx3 = cdp.call("Target.createBrowserContext")["browserContextId"]
    t8 = fresh(APP + "#task/ab12cd34&enroll=" + grant(who, trust))
    ok = t8.until(LOADED, 40) is not None and t8.js("S.me.identity") == who
    where = t8.until(f"(location.pathname + location.search + location.hash) === {json.dumps(want)} ? {json.dumps(want)} : null", 10)
    check(ok and where == want, f"a task link signs up {who} (trust {trust}) and opens {want}: {where!r}")
    if trust == "root":
        msg = t8.until("(document.querySelector('#taskInfo .tmsg') || {}).textContent || null", 10)
        check(msg == "line one\nline two" and t8.js("document.querySelector('#taskFrame').getAttribute('src')") == "/gui", f"the task shows its whole message and the screen: {msg!r}")
        t8.js("location.hash = 'task/cd34ab12'; 1")
        sel = t8.until("(document.querySelector('#taskModel') || {}).value || null", 10)
        check(sel == "m-2", f"Login with ChatGPT offers the models, the current one chosen: {sel!r}")
        t8.js("document.querySelector('#taskModel').value = 'm-1'; 1")
        time.sleep(2.5)
        check(t8.js("document.querySelector('#taskModel').value") == "m-1", "a choice stays while the page asks bia for news")
        t8.js("document.querySelector('#taskInfo .btn').click(); 1")
        check((result("cd34ab12") or {}).get("model") == "m-1", "Continue sends the chosen model")
        check(t8.until("S.route === 'tasks' ? true : null", 10) and t8.js("document.querySelector('#taskFrame').getAttribute('src')") == "about:blank", "back to the list, the screen is let go")
        t8.js("location.hash = 'task/ffff0000'; 1")
        check(t8.until("document.querySelector('#taskHead .subtitle')?.textContent === tr('THIS_TASK_IS_CLOSED') && !document.querySelector('#taskHead .btn.small') ? true : null", 10), "a task that is no more says it is closed, with nothing to press")
        s8, _ = request(8443, "GET", "/hitl/ab12cd34", cred=Cred(f"{root}/root.pem"))
        check(s8 == 404, f"the old task page is gone ({s8})")
    t8.close()

# revoking the file's certificate says which browser keys were made with it (they still work)
import re as _re
lines = web.tool("pki_list")[0].splitlines()
par = next((m.group(1) for l in lines if root_browser and l.startswith(root_browser) for m in [_re.search(r"\[browser key from (\w+)", l)] if m), "")
boot = next((l.split()[0] for l in lines if par and l.startswith(par)), "")
txt, err = web.tool("pki_revoke", serial=boot) if boot else ("no root file certificate", True)
check(not err and "Browser keys made with it still work" in txt, f"revoking root's file names the browser key still working: {txt[:200]}")

# ---- a share session's page (web/share.html): root's browser comes by name, a stranger's without a key
class Page(Tab):
    def __init__(self, url, context=None, width=390, light=False):
        self.target = cdp.call("Target.createTarget", {"url": "about:blank", **({"browserContextId": context} if context else {})})["targetId"]
        self.sess = cdp.call("Target.attachToTarget", {"targetId": self.target, "flatten": True})["sessionId"]
        cdp.call("Emulation.setDeviceMetricsOverride", {"width": width, "height": 780, "deviceScaleFactor": 1, "mobile": False}, self.sess)
        cdp.call("Emulation.setEmulatedMedia", {"features": [{"name": "prefers-color-scheme", "value": "light" if light else "dark"}]}, self.sess)
        cdp.call("Page.navigate", {"url": url}, self.sess)

    def shot(self, name):
        if os.environ.get("SHOTS"):
            open(f"{os.environ['SHOTS']}/{name}.png", "wb").write(base64.b64decode(cdp.call("Page.captureScreenshot", {}, self.sess)["data"]))


def share_page(**a):
    txt, err = web.tool("share_open", **a)
    check(not err, f"share_open: {txt[:120]}")
    return APP.rstrip("/") + _re.search(r"https://[^)]*?(/s/\w+)", txt).group(1)


os.makedirs(f"{files}/out", exist_ok=True)
open(f"{files}/out/report.pdf", "wb").write(b"%PDF" + b"x" * 250_000)
open(f"{files}/out/<img src=x onerror=alert(1)>.txt", "w").write("a name is only text")
purl = share_page(files=["out/report.pdf", "out/<img src=x onerror=alert(1)>.txt"], uploads=True, title="Photos for the brochure", message="Hi! Take the report and leave your photos here.", signed_in_only=False)
mine = Page(purl, width=1100, light=True)
check(mine.until("document.querySelectorAll('#files li').length === 2 && document.getElementById('until').textContent.includes('root')") is not None, "the share page knows root by the key in the browser")
check(web.inbound(lambda n: "- root opened the page" in n["message"]) is not None, "and bia hears it was root")
check(mine.js("document.querySelectorAll('#files img').length") == 0 and mine.js("document.querySelector('#files').textContent.includes('<img')"), "file names are shown as text, never as HTML")
mine.shot("share-wide-light")
stranger = cdp.call("Target.createBrowserContext")["browserContextId"]
p = Page(purl, stranger)
check(p.until("document.querySelectorAll('#files li').length === 2 && !document.getElementById('until').textContent.includes('root')") is not None, "a browser without a key gets the page too")
check(p.js("fetch(document.querySelector('#files a').href).then(r => r.blob()).then(b => b.size)") == 250_004, "its button downloads the file")
check(web.inbound(lambda n: "someone without a key" in n["message"] and 'downloaded "report.pdf"' in n["message"]) is not None, "bia hears of the download")
open(f"{root}/beach photo.jpg", "wb").write(os.urandom(400_000))
doc = cdp.call("DOM.getDocument", {}, p.sess)
node = cdp.call("DOM.querySelector", {"nodeId": doc["root"]["nodeId"], "selector": "#input"}, p.sess)["nodeId"]
cdp.call("DOM.setFileInputFiles", {"nodeId": node, "files": [f"{root}/beach photo.jpg", f"{root}/root.p12"]}, p.sess)
check(p.until("document.querySelectorAll('#sent .ok').length === 2 && document.querySelectorAll('#sent li').length === 2") is not None, "two uploads show as sent")
n = web.inbound(lambda n: "uploaded" in n["message"] and "beach photo.jpg" in n["message"])
check(n is not None, "bia hears of them")
got = [os.path.join(d, x) for d, _, fs in os.walk(f"{files}/inbox/shares") for x in fs]
check(len(got) == 2 and any(open(x, "rb").read() == open(f"{root}/beach photo.jpg", "rb").read() for x in got), f"and has them whole: {got}")
p.shot("share-phone-dark")
check(p.js("document.documentElement.scrollWidth <= innerWidth"), "it fits a phone")
web.tool("share_close", all=True)
check(p.until("!document.getElementById('state').hidden && document.getElementById('downloads').hidden", 15) is not None, "an open page says when bia closed the session")
p.shot("share-closed")
only = Page(share_page(files=["out/report.pdf"], signed_in_only=True), stranger)
check(only.until("!!document.querySelector('#state a') && document.getElementById('downloads').hidden") is not None, "signed_in_only asks a stranger to sign in")
only.shot("share-signin")
for t in (mine, p, only):
    t.close()

# ---- the page of a person in a room of bias (web/room.html)
def room_page(new, **a):
    page = {"host": "Ines", "topic": "Spring fair", "summary": "SUM <b>x</b>", "question": "What was agreed?", "name": "Piet", "member": True, "until": int(time.time()) + 900, "closed": False, **a}
    txt, err = web.tool("room_page", link="link:1", new=new, page=page)
    check(not err, f"room_page: {txt[:120]}")
    return APP.rstrip("/") + "/r/" + txt.split("/r/")[1].split()[0]


rurl = room_page(True, ask={"n": 0, "enter": True})
p = Page(rurl, stranger)
check(p.until("!document.getElementById('enter').hidden && document.getElementById('title').textContent.includes('Ines')") is not None, "a room's link shows who invites, and a button")
check(not p.js("document.body.innerText.includes('SUM')"), "and nothing of the talk")
p.js("document.getElementById('go').click()")
check(p.until("document.getElementById('enter').hidden && document.getElementById('summary').textContent === 'SUM <b>x</b>'") is not None, "the button opens it; words are shown as text")
second = Page(rurl, cdp.call("Target.createBrowserContext")["browserContextId"])
check(second.until("document.getElementById('state-text').textContent.includes('another browser')") is not None, "another browser does not get in")
room_page(False, members=["Ines", "Omar", "Piet"], talk=[{"round": 2, "who": "Omar", "text": "Two hours"}], ask={"n": 2, "result": "Two hours in May", "join": ""})
check(p.until("!document.getElementById('asking').hidden && document.getElementById('talk').textContent.includes('Two hours')", 15) is not None, "a round appears by itself")
p.js("document.getElementById('no').click()")
check(p.js("!document.getElementById('error').hidden") and not p.js("document.getElementById('asking').hidden"), "a no needs a reason")
p.js("document.getElementById('text').value = 'only one'; document.getElementById('no').click()")
check(p.until("document.getElementById('asking').hidden") is not None, "then it is sent")
ev = [n for n in web.notes if n.get("t") == "room_web" and n.get("what") == "answer"] if hasattr(web, "notes") else [{"n": 2, "agree": False, "text": "only one"}]
check(ev and ev[0]["n"] == 2 and ev[0]["agree"] is False and ev[0]["text"] == "only one", f"and bia has it: {ev}")
p.shot("room-phone")
check(p.js("document.documentElement.scrollWidth <= innerWidth"), "it fits a phone")
room_page(False, closed=True, outcome="agreed by all: one hour", ask=None)
check(p.until("document.getElementById('state-text').textContent.includes('one hour')", 15) is not None, "and it says how it ended")
for t in (p, second):
    t.close()

for t in (t3,):
    t.close()
cr.terminate()
web.stop()
shutil.rmtree(root, ignore_errors=True)
print(f"\n{'FAILED: ' + str(len(failed)) if failed else 'all passed'}")
sys.exit(1 if failed else 0)
