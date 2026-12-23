// End-to-end: how the web app loads over a bad connection. The real bia-mcp-web sits behind a proxy
// that drops, stalls, cuts, slows or changes answers; a real headless Chrome opens the page through
// it, one browser context per case, all at once (about 45 s).
//
//   node tests/integration/web-loader-e2e.js target/debug/bia-mcp-web [chrome]      (Node 22+)
'use strict';
const { spawn, execFileSync } = require('child_process');
const fs = require('fs'), os = require('os'), path = require('path'), https = require('https'), zlib = require('zlib');

const exe = path.resolve(process.argv[2]);
const chrome = process.argv[3] || ['/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/usr/bin/chromium', '/usr/bin/google-chrome'].find(p => fs.existsSync(p));
if (!chrome) { console.log('SKIP: no Chrome or Chromium here'); process.exit(0); }
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'bia-loader-e2e-'));
const PORT = 18443, files = tmp + '/bia';
fs.mkdirSync(files + '/state', { recursive: true });
const sleep = ms => new Promise(r => setTimeout(r, ms));
let failed = 0;
const check = (ok, what) => { console.log((ok ? 'ok   ' : 'FAIL ') + what); if (!ok) failed++; };

execFileSync('openssl', ['req', '-x509', '-newkey', 'rsa:2048', '-nodes', '-days', '2', '-subj', '/CN=127.0.0.1', '-keyout', tmp + '/k.pem', '-out', tmp + '/c.pem'], { stdio: 'ignore' });
const tls = { key: fs.readFileSync(tmp + '/k.pem'), cert: fs.readFileSync(tmp + '/c.pem') };
const web = spawn(exe, [], { stdio: ['pipe', 'ignore', 'ignore'], env: { ...process.env, BIA_FILES: files, BIA_WEB_PORT: String(PORT), BIA_WEB_HTTP_PORT: '0' } });
web.stdin.write('{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}\n');

function fetchWeb(method, url, headers, body) {
  return new Promise((ok, no) => {
    const r = https.request({ host: '127.0.0.1', port: PORT, path: url, method, headers, rejectUnauthorized: false }, a => {
      const b = []; a.on('data', d => b.push(d)); a.on('end', () => ok({ status: a.statusCode, headers: a.headers, body: Buffer.concat(b) }));
    });
    r.on('error', no); r.end(body);
  });
}

// One proxy per case; `rule(path, n, res, answer)` returns true when it dealt with the request itself.
async function proxy(rule = () => false) {
  const seen = {}, p = { seen, rule };
  const srv = https.createServer(tls, (req, res) => {
    const b = [];
    req.on('data', d => b.push(d));
    req.on('end', async () => {
      const url = req.url.split('?')[0], n = seen[url] = (seen[url] || 0) + 1;
      try {
        const a = await fetchWeb(req.method, req.url, req.headers, Buffer.concat(b));
        if (await p.rule(url, n, res, a)) return;
        res.writeHead(a.status, a.headers); res.end(a.body);
      } catch { res.destroy(); }
    });
  });
  await new Promise(r => srv.listen(0, '127.0.0.1', r));
  p.url = `https://127.0.0.1:${srv.address().port}/`;
  return p;
}

let ws, id = 0; const wait = new Map();
function call(method, params = {}, sessionId) {
  return new Promise((ok, no) => { const i = ++id; wait.set(i, { ok, no }); ws.send(JSON.stringify({ id: i, method, params, sessionId })); });
}
async function tab(url) {
  const { browserContextId } = await call('Target.createBrowserContext');
  const { targetId } = await call('Target.createTarget', { url: 'about:blank', browserContextId });
  const { sessionId } = await call('Target.attachToTarget', { targetId, flatten: true });
  const t = {
    cdp: (m, p) => call(m, p, sessionId),
    js: async e => (await call('Runtime.evaluate', { expression: e, awaitPromise: true, returnByValue: true }, sessionId)).result.value,
    until: async (e, secs) => { const end = Date.now() + secs * 1000; while (Date.now() < end) { if (await t.js(e).catch(() => 0)) return true; await sleep(100); } return false; },
    text: () => t.js("(document.getElementById('loading') || {}).innerText || ''"),
  };
  await t.cdp('Page.enable'); await t.cdp('Page.navigate', { url });
  return t;
}
const SIGNIN = "!!document.querySelector('#boot input[type=file]')", APP = "!!document.getElementById('app') && !document.getElementById('app').hidden && !!document.getElementById('side').children.length";
const GONE = "!document.getElementById('loading')", AGAIN = "!!document.querySelector('#loading button')";
const click = t => t.js("document.querySelector('#loading button').click()");
const hang = () => true;

const cases = {
  async 'a good connection'() {
    const p = await proxy(), t = await tab(p.url);
    check(await t.until(SIGNIN, 10) && await t.js(GONE), 'good connection: the sign-in page, no loading text left');
    check(await t.js("getComputedStyle(document.querySelector('#boot .logo')).width") === '120px', 'the styles in the one file apply');
    check(Object.keys(p.seen).filter(u => /\.(js|css)$/.test(u)).join() === '/bundle.js', 'one file carries every script and the styles');
  },
  async 'compression and caching'() {
    const page = (await fetchWeb('GET', '/', {})).body.toString(), url = page.match(/data-bundle="([^"]+)" data-size="(\d+)"/);
    const z = await fetchWeb('GET', url[1], { 'accept-encoding': 'gzip, br' }), plain = await fetchWeb('GET', url[1], {});
    check(z.headers['content-encoding'] === 'gzip' && zlib.gunzipSync(z.body).equals(plain.body) && !plain.headers['content-encoding'], `packed ${plain.body.length} bytes into ${z.body.length}; plain for who cannot unpack`);
    check(plain.body.length === +url[2], 'the page knows the size');
    check(/immutable/.test(z.headers['cache-control']) && !/no-store/.test(z.headers['cache-control']), 'kept by browsers under its own name');
    check((await fetchWeb('GET', '/bundle.js?v=other', {})).headers['cache-control'] === 'no-store', 'not kept under another version\'s name');
    check((await fetchWeb('GET', '/v1/pki/bootstrap', {})).headers['cache-control'] === 'no-store', 'other answers are still never kept');
  },
  async 'two drops'() {
    const p = await proxy((u, n, res) => u === '/bundle.js' && n <= 4 && (res.destroy(), true)), t = await tab(p.url);
    check(await t.until("/Trying again/.test((document.getElementById('loading')||{}).innerText)", 8), 'dropped: says it tries again');
    check(await t.until(SIGNIN, 20) && await t.js(GONE), `dropped ${p.seen['/bundle.js'] - 1} times: loads by itself`);
  },
  async 'never arrives'() {
    const p = await proxy((u, n, res) => u === '/bundle.js' && (res.destroy(), true)), t = await tab(p.url);
    check(await t.until(AGAIN, 30), 'never arrives: a Try again button after the last try');
    const x = await t.text();
    check(/does not answer/.test(x) && /app: try 5 of 5, NO_ANSWER/.test(x) && /Chrome/.test(x) && x.includes('127.0.0.1'), 'the reason, every try, the browser and the address are shown');
    if (process.env.SHOT) fs.writeFileSync(process.env.SHOT, Buffer.from((await t.cdp('Page.captureScreenshot')).data, 'base64'));
    p.rule = () => false; await click(t);
    check(await t.until(SIGNIN, 10) && await t.js(GONE), 'Try again works once the connection is back');
  },
  async 'cut in the middle'() {
    const p = await proxy((u, n, res, a) => { if (u !== '/bundle.js' || n > 1) return false; res.writeHead(200, a.headers); res.write(a.body.subarray(0, 60000)); setTimeout(() => res.destroy(), 1500); return true; }), t = await tab(p.url);
    check(await t.until(SIGNIN, 15) && await t.js(GONE), 'cut in the middle: loads by itself');
  },
  async 'a slow connection'() {
    const p = await proxy(async (u, n, res, a) => { if (u !== '/bundle.js') return false; res.writeHead(200, a.headers); for (let i = 0; i < a.body.length; i += 1875) { res.write(a.body.subarray(i, i + 1875)); await sleep(100); } res.end(); return true; });
    const at = Date.now(), t = await tab(p.url);
    check(await t.until("/Loading bia… \\d+%/.test((document.getElementById('loading')||{}).innerText)", 8), 'slow (150 kbit/s): shows how much has arrived');
    check(await t.until(SIGNIN, 25) && await t.js(GONE), `slow (150 kbit/s): opens after ${((Date.now() - at) / 1000).toFixed(1)} s, nothing left over`);
  },
  async 'changed on the way'() {
    const p = await proxy((u, n, res) => u === '/bundle.js' && (res.writeHead(200, { 'content-type': 'text/html' }), res.end('<h1>Accept the hotel terms</h1>'), true)), t = await tab(p.url);
    check(await t.until(AGAIN, 25) && /not what bia sent/.test(await t.text()), 'another page in its place (a hotel login): says so');
  },
  async 'a browser that cannot run it'() {
    const p = await proxy((u, n, res, a) => { if (u !== '/bundle.js') return false; const src = zlib.gunzipSync(a.body); res.writeHead(200, { 'content-type': 'text/javascript' }); res.end(Buffer.concat([Buffer.from('let = = newer syntax;\n'), src])); return true; }), t = await tab(p.url);
    check(await t.until(AGAIN, 10) && /could not run/.test(await t.text()) && /SyntaxError/.test(await t.text()), 'a script this browser cannot run: says so, with the error');
  },
  async 'a slow sign-in check'() {
    const p = await proxy((u, n) => u === '/v1/whoami' && n === 1 && hang()), t = await tab(p.url);
    check(await t.until("/No answer for \\d+ s/.test((document.getElementById('loading')||{}).innerText)", 11), 'the sign-in check gets no answer: says it is waiting');
    check(await t.until(SIGNIN, 15) && await t.js(GONE), 'asks again after 10 s and opens');
  },
  async 'the sign-in check fails'() {
    const p = await proxy((u, n, res) => u === '/v1/whoami' && (res.writeHead(503), res.end('busy'), true)), t = await tab(p.url + '#enroll=' + 'a'.repeat(32));
    check(await t.until(AGAIN, 12) && /error \(503\)/.test(await t.text()) && !await t.js(SIGNIN), 'an error answer: named, and no sign-in page as if the key were bad');
    check(!p.seen['/v1/pki/link/' + 'a'.repeat(32)], 'the one-time key of the link is not used up meanwhile');
    p.rule = () => false; await click(t);
    check(await t.until(SIGNIN, 10) && p.seen['/v1/pki/link/' + 'a'.repeat(32)] === 1, 'Try again still has the link\'s one-time key');
  },
  async 'signed in before'() {
    const p = await proxy(), t = await tab(p.url);
    await t.until(SIGNIN, 10);
    const { root } = await t.cdp('DOM.getDocument'), { nodeId } = await t.cdp('DOM.querySelector', { nodeId: root.nodeId, selector: '#boot input[type=file]' });
    await t.cdp('DOM.setFileInputFiles', { nodeId, files: [tmp + '/root.p12'] });
    check(await t.until(APP, 15), 'signs in with a key');
    await t.cdp('Network.clearBrowserCookies'); // an ended session, as after an hour or an update
    let down = true;
    p.rule = (u, n, res) => down && u === '/v1/auth/signin' && (res.destroy(), true);
    await t.cdp('Page.reload'); await sleep(500);
    check(await t.until(AGAIN, 15) && !await t.js(SIGNIN), 'its sign-in gets no answer: Try again, not "this key did not work"');
    down = false; await click(t);
    check(await t.until(APP, 10) && await t.js(GONE), 'and gets in afterwards');
  },
};

(async () => {
  for (let i = 0; i < 100 && !fs.existsSync(files + '/state/pki/setup-code'); i++) await sleep(50);
  const code = fs.readFileSync(files + '/state/pki/setup-code', 'utf8').trim();
  const p12 = await fetchWeb('POST', '/v1/pki/bootstrap/root', { 'content-type': 'application/json' }, JSON.stringify({ code }));
  fs.writeFileSync(tmp + '/root.p12', p12.body);
  const cr = spawn(chrome, ['--headless=new', '--remote-debugging-port=0', '--user-data-dir=' + tmp + '/chrome', '--no-first-run', '--no-default-browser-check', '--disable-gpu', '--lang=en-US', '--ignore-certificate-errors', 'about:blank'], { stdio: ['ignore', 'ignore', 'pipe'] });
  process.on('exit', () => { cr.kill(); web.kill(); });
  const url = await new Promise(r => { let s = ''; cr.stderr.on('data', d => { s += d; const m = s.match(/ws:\/\/\S+/); if (m) r(m[0]); }); });
  ws = new WebSocket(url); await new Promise(r => { ws.onopen = r; });
  ws.onmessage = m => { const v = JSON.parse(m.data), w = wait.get(v.id); if (w) { wait.delete(v.id); v.error ? w.no(new Error(v.error.message)) : w.ok(v.result); } };
  await Promise.all(Object.entries(cases).map(([n, f]) => f().catch(e => check(false, `${n}: ${e.stack}`))));
  console.log(failed ? `${failed} FAILED` : 'all passed');
  cr.kill(); web.kill(); await sleep(500);
  fs.rmSync(tmp, { recursive: true, force: true, maxRetries: 3 });
  process.exit(failed ? 1 : 0);
})();
