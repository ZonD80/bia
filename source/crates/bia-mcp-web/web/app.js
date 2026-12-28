// bia web app (the web MCP): Telegram-style chats with the agent; for root also
// a root shell, a file manager, human-in-the-loop tasks, the display and certificate admin.
'use strict';
// bia's picture, in the page itself: it shows even when a phone's WebView drops an image request
// or will not draw the SVG's filters. web/icon-192.png at 112x112.
const BIA_ICON = 'data:image/png;base64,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';

// ======================================================================
// utilities
// ======================================================================
const $ = (s, el = document) => el.querySelector(s);

// iOS does not resize the page for its keyboard: it scrolls the page and leaves the layout taller
// than what can be seen, so the sidebar shows under the chat. The app is pinned to what is visible.
(function keepToVisibleArea() {
  const vv = window.visualViewport;
  if (!vv) return;
  let stick = true;
  document.addEventListener('scroll', e => {
    if (e.target && e.target.id === 'msgs') { const m = e.target; stick = m.scrollTop + m.clientHeight >= m.scrollHeight - 80; }
  }, true);
  let shown = 0, top = -1;
  const root = document.documentElement.style;
  const fit = () => {
    if (vv.scale > 1.01) return; // someone's own pinch zoom pans freely
    const height = Math.round(vv.height);
    if (height !== shown) {
      shown = height;
      root.setProperty('--app-h', height + 'px');
      const m = document.getElementById('msgs');
      if (m && stick) requestAnimationFrame(() => { m.scrollTop = m.scrollHeight; });
    }
    if (window.scrollX || window.scrollY) window.scrollTo(0, 0);
    // with the keyboard open iOS pans what is seen over the page (offsetTop > 0) and scrolling the
    // window back does not undo that: the app follows the visible area instead of sliding up out of it
    const off = Math.max(0, Math.round(vv.offsetTop));
    if (off !== top) { top = off; root.setProperty('--app-top', off + 'px'); }
  };
  vv.addEventListener('resize', fit);
  vv.addEventListener('scroll', fit);
  window.addEventListener('scroll', fit);
  fit();
  // and a drag outside anything that scrolls (or past the end of a list) would pan the page under
  // the keyboard: while it is open, only the lists, text fields and the like move
  const keyboardOpen = () => window.innerHeight - vv.height > 80;
  const scrollsHere = (el, dy) => {
    for (; el && el !== document.body; el = el.parentElement) {
      if (el.tagName === 'TEXTAREA' || el.tagName === 'INPUT' || el.tagName === 'IFRAME') return true;
      const st = getComputedStyle(el);
      if (/(auto|scroll)/.test(st.overflowY) && el.scrollHeight > el.clientHeight + 1) {
        if (dy > 0 && el.scrollTop <= 0) continue; // at its top, pulling down: the page would move
        if (dy < 0 && el.scrollTop + el.clientHeight >= el.scrollHeight - 1) continue; // at its bottom
        return true;
      }
    }
    return false;
  };
  let lastY = 0;
  document.addEventListener('touchstart', e => { if (e.touches.length === 1) lastY = e.touches[0].clientY; }, { passive: true });
  document.addEventListener('touchmove', e => {
    if (e.touches.length !== 1 || vv.scale > 1.01 || !keyboardOpen()) return;
    const y = e.touches[0].clientY, dy = y - lastY;
    lastY = y;
    if (!scrollsHere(e.target, dy) && e.cancelable) e.preventDefault();
  }, { passive: false });
})();
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
// bia's own name: the server titles the page "<name> · bia" once it has one; plain "bia" otherwise
const BIA_NAME = ((document.title.match(/^(.+?) · bia\b/) || [])[1] || '').trim() || 'bia';
const BIA_VERSION = ((document.querySelector('meta[name="bia-version"]') || {}).content || '').trim();

function h(tag, props, ...kids) {
  const el = document.createElement(tag);
  if (props) {
    for (const [k, v] of Object.entries(props)) {
      if (v === null || v === undefined || v === false) continue;
      if (k === 'class') el.className = v;
      else if (k === 'style') el.style.cssText = v;
      else if (k === 'html') el.innerHTML = v;
      else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
      else if (k in el && typeof v !== 'string') el[k] = v;
      else el.setAttribute(k, v === true ? '' : v);
    }
  }
  const add = (k) => {
    if (k === null || k === undefined || k === false) return;
    if (Array.isArray(k)) k.forEach(add);
    else el.appendChild(k instanceof Node ? k : document.createTextNode(String(k)));
  };
  kids.forEach(add);
  return el;
}

const ICONS = {
  lock: '<rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 0 1 8 0v3"/>',
  apps: '<rect x="4" y="4" width="6.5" height="6.5" rx="1.5"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="1.5"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="1.5"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.5"/>',
  wifi: 'M2.5 9a14 14 0 0 1 19 0M5.5 12.5a9.5 9.5 0 0 1 13 0M8.5 16a5 5 0 0 1 7 0M12 19.5h.01',
  signal: 'M5 20v-3M9.5 20v-6.5M14 20V10M18.5 20V6',
  menu: 'M4 6h16M4 12h16M4 18h16',
  search: '<circle cx="11" cy="11" r="7"/><path d="M20 20l-4-4"/>',
  send: 'M3.5 11.2 20 4l-7.2 16.5-2.3-7z',
  attach: 'M20.5 11.5l-8.6 8.6a5 5 0 0 1-7-7l8.6-8.6a3.4 3.4 0 0 1 4.8 4.8l-8.6 8.6a1.7 1.7 0 0 1-2.4-2.4l7.9-7.9',
  mic: '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3"/>',
  micOff: '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3M3 3l18 18"/>',
  phone: 'M6.6 3h3l1.6 4.6-2.1 1.3a11 11 0 0 0 6 6l1.3-2.1 4.6 1.6v3a2 2 0 0 1-2.2 2A17 17 0 0 1 4.6 5.2 2 2 0 0 1 6.6 3z',
  phoneOff: '<path d="M6.6 3h3l1.6 4.6-2.1 1.3a11 11 0 0 0 6 6l1.3-2.1 4.6 1.6v3a2 2 0 0 1-2.2 2A17 17 0 0 1 4.6 5.2 2 2 0 0 1 6.6 3z"/><path d="M3 3l18 18"/>',
  smile: '<circle cx="12" cy="12" r="9"/><path d="M8 14.5a5 5 0 0 0 8 0M9 9.5h.01M15 9.5h.01"/>',
  close: 'M6 6l12 12M18 6 6 18',
  reply: 'M10 7 4 12.5l6 5.5M4 12.5h10a6 6 0 0 1 6 6v1',
  edit: 'M4 20h4L19 9l-4-4L4 16zM13.5 6.5l4 4',
  trash: 'M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3',
  pin: 'M12 17v5M8 3h8l-1.5 6.5L18 13H6l3.5-3.5z',
  unpin: 'M12 17v5M8 3h8l-1.5 6.5L18 13H6l3.5-3.5zM3 3l18 18',
  forward: 'M14 7l6 5.5-6 5.5M20 12.5H10a6 6 0 0 0-6 6v1',
  copy: '<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3"/>',
  check: 'M5 12.5l4.5 4.5L19 7',
  checks: 'M2 12.5 6.5 17 16 7M11 15.5l1.5 1.5L22 7',
  clock: '<circle cx="12" cy="12" r="8"/><path d="M12 8v4l2.5 2"/>',
  more: '<circle cx="12" cy="5" r="1.2" fill="currentColor"/><circle cx="12" cy="12" r="1.2" fill="currentColor"/><circle cx="12" cy="19" r="1.2" fill="currentColor"/>',
  back: 'M15 5l-7 7 7 7',
  down: 'M6 9l6 6 6-6',
  up: 'M6 15l6-6 6 6',
  file: 'M6 2.5h8l5 5V21.5H6zM14 2.5v5h5',
  folder: 'M3 6.5a1.5 1.5 0 0 1 1.5-1.5h5l2 2.5h8a1.5 1.5 0 0 1 1.5 1.5v9.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5z',
  folderPlus: 'M3 6.5a1.5 1.5 0 0 1 1.5-1.5h5l2 2.5h8a1.5 1.5 0 0 1 1.5 1.5v9.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 3 18.5zM12 11v6M9 14h6',
  filePlus: 'M6 2.5h8l5 5V21.5H6zM14 2.5v5h5M12 11v6M9 14h6',
  download: 'M12 4v11M7 10l5 5 5-5M5 20h14',
  upload: 'M12 20V9M7 14l5-5 5 5M5 4h14',
  terminal: '<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M7 9l3 3-3 3M12.5 15H17"/>',
  console: '<rect x="3" y="4" width="18" height="12.5" rx="2"/><path d="M8.5 20.5h7M12 16.5v4M6.5 8.5h6M6.5 11.5h9"/>',
  tasks: '<rect x="4" y="4" width="16" height="16" rx="3.5"/><path d="M8.5 12l2.5 2.5 4.5-5"/>',
  display: '<rect x="2.5" y="4" width="19" height="13" rx="2"/><path d="M8 21h8M12 17v4"/>',
  settings: '<circle cx="12" cy="12" r="3.2"/><path d="M12 2.5v2.8M12 18.7v2.8M2.5 12h2.8M18.7 12h2.8M5.3 5.3l2 2M16.7 16.7l2 2M5.3 18.7l2-2M16.7 7.3l2-2"/>',
  plus: 'M12 5v14M5 12h14',
  stop: '<rect x="7" y="7" width="10" height="10" rx="2" fill="currentColor"/>',
  select: '<circle cx="12" cy="12" r="9"/><path d="M8 12.5l3 3 5-6"/>',
  refresh: 'M20 12a8 8 0 1 1-2.3-5.7M20 4v5h-5',
  home: 'M3.5 11 12 3.5l8.5 7.5M6 9.5V20h12V9.5',
  root: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5v9M8 12h8"/>',
  shield: 'M12 2.5 19.5 5.5v6c0 4.8-3.3 8.6-7.5 10-4.2-1.4-7.5-5.2-7.5-10v-6zM8.5 12l2.5 2.5 4.5-5',
  moon: 'M20 14.5A8.5 8.5 0 1 1 9.5 4a7 7 0 0 0 10.5 10.5z',
  bell: 'M6 16.5V11a6 6 0 0 1 12 0v5.5l2 2H4zM10 21a2 2 0 0 0 4 0',
  bellOff: 'M6 16.5V11a6 6 0 0 1 9.2-5M18 11v5.5l2 2H8M10 21a2 2 0 0 0 4 0M3 3l18 18',
  play: '<path d="M8 5.5v13l11-6.5z" fill="currentColor"/>',
  pause: '<path d="M7.5 5h3v14h-3zM13.5 5h3v14h-3z" fill="currentColor"/>',
  eye: 'M2 12s3.6-7 10-7 10 7 10 7-3.6 7-10 7S2 12 2 12z M12 9a3 3 0 1 0 0 6 3 3 0 0 0 0-6z',
  link: 'M10 14a4 4 0 0 0 5.7 0l3.5-3.5a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3.5 3.5a4 4 0 0 0 5.7 5.7l1-1',
  key: '<circle cx="8" cy="15" r="4.5"/><path d="M11.3 11.7 20 3M16 7l3 3"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7.5h.01"/>',
  image: '<rect x="3" y="4" width="18" height="16" rx="2.5"/><circle cx="9" cy="10" r="2"/><path d="M21 16l-5-5-9 9"/>',
  video: '<rect x="2.5" y="5.5" width="14" height="13" rx="2.5"/><path d="M16.5 10.5l5-3v9l-5-3z"/>',
  audio: '<path d="M9 18V5.5l11-2V16"/><circle cx="6.5" cy="18" r="2.5"/><circle cx="17.5" cy="16" r="2.5"/>',
  archive: '<rect x="3" y="4" width="18" height="5" rx="1.5"/><path d="M5 9v10.5h14V9M10 13h4"/>',
  code: 'M8.5 7 3.5 12l5 5M15.5 7l5 5-5 5',
  cut: '<circle cx="6" cy="6.5" r="2.8"/><circle cx="6" cy="17.5" r="2.8"/><path d="M8.3 8.2 20 19M8.3 15.8 20 5"/>',
  paste: '<rect x="5" y="4.5" width="14" height="17" rx="2"/><path d="M9 3h6v3H9z"/>',
  chat: 'M4 5h16v11.5H9L4 20.5z',
  user: '<circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0 1 16 0"/>',
  logout: 'M15 4h4v16h-4M10 8l-4 4 4 4M6 12h11',
  hand: 'M8 13V5.5a1.5 1.5 0 0 1 3 0V11M11 10.5V4a1.5 1.5 0 0 1 3 0v6.5M14 10.5V5.5a1.5 1.5 0 0 1 3 0V14a7 7 0 0 1-7 7h-1a6 6 0 0 1-5-3l-2-3.5a1.5 1.5 0 0 1 2.5-1.6L8 15',
  poll: 'M5 20V10M12 20V4M19 20v-7',
  external: 'M14 4h6v6M20 4l-9 9M18 14v5.5H4.5V6H10',
  sun: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M2 12h2M20 12h2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>',
  fontUp: 'M4 18 9 6l5 12M5.8 14h6.4M17 8v6M14 11h6',
  fontDown: 'M4 18 9 6l5 12M5.8 14h6.4M14 11h6',
  eraser: 'M4 20h16M6.5 16.5 15 8l4 4-6.5 6.5zM12 11l4 4',
};
function ic(name, cls) {
  const d = ICONS[name] || ICONS.info;
  const body = d.trim().startsWith('<') ? d : `<path d="${d}"/>`;
  const t = document.createElement('template');
  t.innerHTML = `<svg class="i ${cls || ''}" viewBox="0 0 24 24" aria-hidden="true">${body}</svg>`;
  return t.content.firstChild;
}
function iconBtn(name, title, onclick, cls) {
  return h('button', { class: 'btn-icon ' + (cls || ''), title, 'aria-label': title, onclick }, ic(name));
}

// replaceChildren that skips null/false and flattens arrays (DOM would print "null")
function set(el, ...kids) {
  el.replaceChildren(...kids.flat(9).filter(k => k !== null && k !== undefined && k !== false));
  return el;
}

const esc = s => String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));

function fmtBytes(n) {
  n = Number(n) || 0;
  if (n < 1024) return n + ' B';
  const u = ['KB', 'MB', 'GB', 'TB'];
  let i = -1;
  do { n /= 1024; i++; } while (n >= 1024 && i < u.length - 1);
  return (n < 10 ? n.toFixed(1) : Math.round(n)) + ' ' + u[i];
}
const pad2 = n => String(n).padStart(2, '0');
function fmtTime(ms) { const d = new Date(ms); return `${pad2(d.getHours())}:${pad2(d.getMinutes())}`; }
function sameDay(a, b) { const x = new Date(a), y = new Date(b); return x.toDateString() === y.toDateString(); }
function fmtDay(ms) {
  const d = new Date(ms), now = new Date();
  if (sameDay(ms, now)) return tr('TODAY');
  if (sameDay(ms, now.getTime() - 864e5)) return tr('YESTERDAY');
  const opts = { weekday: 'long', day: 'numeric', month: 'long' };
  if (d.getFullYear() !== now.getFullYear()) opts.year = 'numeric';
  return d.toLocaleDateString(I18N.locale(), opts);
}
function fmtListTime(ms) {
  if (!ms) return '';
  const now = Date.now();
  if (sameDay(ms, now)) return fmtTime(ms);
  if (now - ms < 6 * 864e5) return new Date(ms).toLocaleDateString(I18N.locale(), { weekday: 'short' });
  return new Date(ms).toLocaleDateString(I18N.locale(), { day: '2-digit', month: '2-digit', year: '2-digit' });
}
function fmtDate(sec) { return sec ? new Date(sec * 1000).toLocaleString(I18N.locale()) : '—'; }
function fmtDur(s) { s = Math.max(0, Math.round(s || 0)); return `${Math.floor(s / 60)}:${pad2(s % 60)}`; }
function initials(s) { return (String(s || '?').trim()[0] || '?').toUpperCase(); }
function colorOf(s) { let x = 0; for (const c of String(s)) x = (x * 31 + c.charCodeAt(0)) >>> 0; return 'c' + (x % 7); }
function debounce(fn, ms) { let t; return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); }; }

function toast(text, err) {
  const t = h('div', { class: 'toast' + (err ? ' err' : '') }, text);
  $('#toasts').appendChild(t);
  setTimeout(() => t.remove(), err ? 5000 : 2600);
}
async function copyText(s, what) {
  try { await navigator.clipboard.writeText(s); toast(tr('WHAT_COPIED', { what: what || tr('TEXT') })); }
  catch {
    const ta = h('textarea', { style: 'position:fixed;opacity:0' }); ta.value = s; document.body.appendChild(ta); ta.select();
    try { document.execCommand('copy'); toast(tr('WHAT_COPIED', { what: what || tr('TEXT') })); } catch { toast(tr('COPY_FAILED'), true); }
    ta.remove();
  }
}
// bia's own icon (web_icon), when it chose one: the page comes with its rev in the icon link, and
// hello / a `self` frame bring changes. '' = the built-in picture above.
let ICON_REV = ((document.querySelector('link[rel="icon"]') || {}).href || '').split('?v=')[1] || '';
const biaIconSrc = () => ICON_REV ? '/icon-192.png?v=' + ICON_REV : BIA_ICON;
function biaImg(attrs) {
  const img = h('img', Object.assign({ src: biaIconSrc(), alt: '' }, attrs || {}));
  img.classList.add('bia-icon');
  img.onerror = () => { if (img.src !== BIA_ICON) img.src = BIA_ICON; };
  return img;
}
function setIcon(rev) {
  if (typeof rev !== 'string' || rev === ICON_REV) return; // an older bia does not say
  ICON_REV = rev;
  document.querySelectorAll('img.bia-icon').forEach(i => { i.src = biaIconSrc(); });
  const v = rev ? '?v=' + rev : '';
  const tab = document.querySelector('link[rel="icon"]');
  if (tab) { tab.type = rev ? 'image/png' : 'image/svg+xml'; tab.href = rev ? '/icon-192.png' + v : '/icon.svg'; }
  const apple = document.querySelector('link[rel="apple-touch-icon"]');
  if (apple) apple.href = '/apple-touch-icon.png' + v;
  // the manifest is read again when the browser installs the app
  const man = document.querySelector('link[rel="manifest"]');
  if (man) man.href = '/manifest.webmanifest' + v;
}
function saveBlob(blob, name) {
  const a = h('a', { href: URL.createObjectURL(blob), download: name });
  document.body.appendChild(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 30000);
}
function download(url, name) {
  const a = h('a', { href: url, download: name || '' });
  document.body.appendChild(a); a.click(); a.remove();
}
function filenameOf(resp, fallback) {
  const cd = resp.headers.get('content-disposition') || '';
  const m = /filename\*=UTF-8''([^;]+)/i.exec(cd) || /filename="([^"]+)"/i.exec(cd);
  return m ? decodeURIComponent(m[1]) : fallback;
}

// ---- modal / menus ----
function modal({ title, body, buttons, cls, onClose, dismiss = true }) {
  return new Promise(resolve => {
    const back = h('div', { class: 'modal-back' });
    const close = (v) => { back.remove(); document.removeEventListener('keydown', key, true); if (onClose) onClose(v); resolve(v); };
    const foot = h('div', { class: 'mfoot' }, (buttons || []).map(b => h('button', {
      class: 'btn ' + (b.cls || 'flat'),
      onclick: async () => {
        if (b.onClick) { const r = await b.onClick(); if (r === false) return; close(r === undefined ? b.value : r); }
        else close(b.value);
      },
    }, b.text)));
    const m = h('div', { class: 'modal ' + (cls || '') },
      title ? h('div', { class: 'mhead' }, title) : null,
      h('div', { class: 'mbody' }, body), buttons && buttons.length ? foot : null);
    back.appendChild(m);
    back.addEventListener('mousedown', e => { if (e.target === back && dismiss) close(undefined); });
    const key = e => {
      if (e.key === 'Escape' && dismiss) { e.stopPropagation(); close(undefined); }
      if (e.key === 'Enter' && !e.shiftKey && e.target.tagName !== 'TEXTAREA') {
        const p = (buttons || []).find(b => b.primary);
        if (p) { e.preventDefault(); foot.children[(buttons || []).indexOf(p)].click(); }
      }
    };
    document.addEventListener('keydown', key, true);
    document.body.appendChild(back);
    m.close = close;
    const f = m.querySelector('input, textarea, select');
    if (f) setTimeout(() => f.focus(), 30);
  });
}
function confirmBox(text, okText = tr('OK'), danger = false) {
  return modal({
    title: text.title || null, body: h('div', null, text.body || text),
    buttons: [{ text: tr('CANCEL'), value: false }, { text: okText, value: true, primary: true, cls: danger ? 'flat danger' : 'flat' }],
  }).then(v => !!v);
}
function promptBox(title, value = '', opts = {}) {
  const inp = h(opts.multiline ? 'textarea' : 'input', { class: 'input', value, placeholder: opts.placeholder || '', rows: opts.multiline ? 4 : null });
  inp.value = value;
  if (opts.select !== false) setTimeout(() => {
    inp.focus();
    const dot = opts.selectStem ? value.lastIndexOf('.') : -1;
    inp.setSelectionRange(0, dot > 0 ? dot : value.length);
  }, 40);
  return modal({
    title, body: h('div', null, opts.text ? h('p', { class: 'muted' }, opts.text) : null, inp),
    buttons: [{ text: tr('CANCEL'), value: null }, { text: opts.ok || tr('OK'), primary: true, onClick: () => inp.value }],
  });
}

let openMenuEl = null;
function closeMenu() { if (openMenuEl) { openMenuEl.remove(); openMenuEl = null; } }
function menu(x, y, items, top) {
  closeMenu();
  const m = h('div', { class: 'menu', role: 'menu' });
  if (top) m.appendChild(top);
  for (const it of items) {
    if (!it) continue;
    if (it === '-') { m.appendChild(h('div', { class: 'sep' })); continue; }
    m.appendChild(h('div', {
      class: 'mi' + (it.danger ? ' danger' : ''), role: 'menuitem',
      onclick: (e) => { e.stopPropagation(); closeMenu(); it.onClick(); },
    }, it.icon ? ic(it.icon) : null, it.text));
  }
  document.body.appendChild(m);
  const r = m.getBoundingClientRect();
  m.style.left = Math.max(6, Math.min(x, innerWidth - r.width - 6)) + 'px';
  m.style.top = Math.max(6, Math.min(y, innerHeight - r.height - 6)) + 'px';
  openMenuEl = m;
  return m;
}
document.addEventListener('mousedown', e => { if (openMenuEl && !openMenuEl.contains(e.target)) closeMenu(); }, true);
document.addEventListener('keydown', e => { if (e.key === 'Escape' && openMenuEl) { closeMenu(); e.stopPropagation(); } }, true);
window.addEventListener('blur', closeMenu);

function onLongPress(el, fn) {
  let t = null, sx = 0, sy = 0;
  el.addEventListener('touchstart', e => {
    const p = e.touches[0]; sx = p.clientX; sy = p.clientY;
    t = setTimeout(() => { t = null; fn({ clientX: sx, clientY: sy, preventDefault() {}, target: e.target }); }, 480);
  }, { passive: true });
  const cancel = e => {
    if (!t) return;
    if (e.type === 'touchmove') { const p = e.touches[0]; if (Math.hypot(p.clientX - sx, p.clientY - sy) < 10) return; }
    clearTimeout(t); t = null;
  };
  el.addEventListener('touchmove', cancel, { passive: true });
  el.addEventListener('touchend', cancel);
  el.addEventListener('touchcancel', cancel);
}

// ---- HTTP ----
async function http(method, url, body, raw) {
  const opts = { method, credentials: 'include', headers: {} };
  if (body !== undefined) {
    if (body instanceof Blob || typeof body === 'string') opts.body = body;
    else { opts.body = JSON.stringify(body); opts.headers['Content-Type'] = 'application/json'; }
  }
  const r = await fetch(url, opts);
  if (raw) return r;
  if (!r.ok) throw Object.assign(new Error((await r.text().catch(() => '')) || `HTTP ${r.status}`), { status: r.status });
  const ct = r.headers.get('content-type') || '';
  return ct.includes('json') ? r.json() : r.text();
}
const GET = (u) => http('GET', u);
const POST = (u, b) => http('POST', u, b === undefined ? {} : b);

function xhrUpload(url, blob, onProgress) {
  return new Promise((resolve, reject) => {
    const x = new XMLHttpRequest();
    x.open('POST', url);
    x.withCredentials = true;
    x.setRequestHeader('Content-Type', 'application/octet-stream');
    x.upload.onprogress = e => onProgress && onProgress(e.loaded, e.lengthComputable ? e.total : blob.size);
    x.onload = () => {
      if (x.status >= 200 && x.status < 300) { try { resolve(JSON.parse(x.responseText)); } catch { resolve({}); } }
      else { const e = new Error(x.responseText || 'HTTP ' + x.status); e.status = x.status; reject(e); }
    };
    x.onerror = () => reject(new Error('network error'));
    x.onabort = () => reject(new Error('cancelled'));
    x.send(blob);
    if (onProgress) onProgress(0, blob.size, x);
  });
}

// ======================================================================
// state
// ======================================================================
const S = {
  me: null, root: false,
  // one chat with bia ('main'); its summary is worked out here from the loaded messages
  chats: new Map(),        // 'main' → {id, title, muted, unread, last, pinned}
  order: [],
  cache: new Map(),        // id → {list, byId, moreBefore, moreAfter, loading}
  drafts: new Map(),       // chat → {id, text}
  typing: new Set(),
  pending: new Map(),      // chat → [{id, text, files, progress, reply_to, kind}] (not in the chat yet)
  upProg: new Map(),       // fid → fraction of one of our files bia has pulled
  cur: null,
  route: '',
  link: null, wsOk: false, linkState: 'connecting', hellos: 0, sessions: 1,
  ready: null, readyResolve: null, loadedAt: Date.now(),
  tasks: [], taskSeen: new Set(),
  status: null,
  reply: null, edit: null,
  selecting: false, sel: new Set(),
  prefs: loadPrefs(),
};
function loadPrefs() {
  try { return Object.assign({ theme: 'auto', fs: 15, notify: true, sound: true, enterSends: true, termFs: 14 }, JSON.parse(localStorage.getItem('bia.prefs') || '{}')); }
  catch { return { theme: 'auto', fs: 15, notify: true, sound: true, enterSends: true, termFs: 14 }; }
}
function savePrefs() { localStorage.setItem('bia.prefs', JSON.stringify(S.prefs)); applyPrefs(); }
function applyPrefs() {
  const light = S.prefs.theme === 'light' || (S.prefs.theme === 'auto' && matchMedia('(prefers-color-scheme: light)').matches);
  document.documentElement.classList.toggle('light', light);
  try { localStorage.setItem('bia.theme', S.prefs.theme); } catch {}
  document.documentElement.style.setProperty('--fs', S.prefs.fs + 'px');
  const meta = $('meta[name=theme-color]'); if (meta) meta.content = light ? '#ffffff' : '#17212b';
}
matchMedia('(prefers-color-scheme: light)').addEventListener('change', applyPrefs);
applyPrefs();

const chatTitle = id => (S.chats.get(id) || {}).title || (id === 'main' ? BIA_NAME : id);
const isMine = m => m.from !== 'bia';

// ======================================================================
// start: this browser's key (keys.js) or the no-key page
// ======================================================================
// Who this browser's session is, or null without one. No answer throws kind 'network'.
async function whoami() {
  const r = await BiaKeys.ask('/v1/whoami');
  if (r.ok) return JSON.parse(r.text);
  if (r.status >= 500) throw Object.assign(new Error('HTTP ' + r.status), { kind: 'network', status: r.status });
  return null;
}

// `f` again when bia did not answer: three tries, each noted for the loader's details.
async function patient(what, f) {
  const MAX = 3;
  for (let n = 1; ; n++) {
    try { return await f(); } catch (e) {
      if (!e || e.kind !== 'network') throw e;
      BiaLoad.note(`${what}: try ${n} of ${MAX}, ${e.message}`);
      if (n >= MAX || navigator.onLine === false) throw e;
      BiaLoad.step('RETRY', { n: n + 1, max: MAX });
      await new Promise(r => setTimeout(r, n * 1000));
    }
  }
}

(function boot() {
  // bia cloud's first access: the .biaconfig comes in the link, the password is typed here
  const fromLink = BiaKeys.fromHash();
  // a link bia sent may carry a one-time key for a browser that has none; it is out of the
  // address now, so "Try again" must come back here and not reload the page
  const token = fromLink ? null : BiaKeys.enrollToken();

  async function signIn() {
    BiaLoad.step('CHECKING');
    let who = await patient('session', whoami), problem = null;
    if (!who && await BiaKeys.current()) {
      BiaLoad.step('SIGNING_IN');
      try { await patient('sign-in', () => BiaKeys.signin()); who = await patient('session', whoami); }
      catch (e) { if (e && e.kind === 'network') throw e; problem = e; }
    }
    if (!who && token) {
      BiaLoad.step('SIGNING_IN');
      try { await BiaKeys.enrollWithToken(token); who = await patient('session', whoami); problem = null; }
      catch (e) { if (e && e.kind === 'network') throw e; problem = e; }
    }
    if (who && who.identity) await start(who);
    else await showBoot({ problem });
  }
  const enter = () => (fromLink ? showBoot({ file: fromLink, name: tr('THE_LINK') }) : signIn()).catch(e => {
    BiaLoad.note((e && e.message) || String(e));
    if (e && e.kind === 'network') BiaLoad.fail(e.status ? 'HTTP' : 'NO_ANSWER', { status: e.status }, enter);
    else if (e && e.kind === 'storage') BiaLoad.fail('STORAGE', null, () => location.reload());
    else BiaLoad.fail('BROWSER', null, () => location.reload());
  });
  enter();
})();

// The PKCS#12 reader is big and only this page needs it.
let forgeLoading = null;
function loadForge() {
  if (window.forge) return Promise.resolve();
  return forgeLoading = forgeLoading || new Promise((ok, no) => {
    const s = document.createElement('script');
    s.src = '/vendor/forge.min.js';
    s.onload = ok; s.onerror = () => { forgeLoading = null; no(new Error(tr('COULD_NOT_LOAD_THE_P12_READER'))); };
    document.head.appendChild(s);
  });
}

// Markdown files in the viewer: markdown-it (CommonMark + tables, strikethrough), loaded the
// first time one is opened. Raw HTML in the file is shown as text and javascript: links are
// refused, so a file someone sent cannot run anything here.
let mditLoading = null;
function loadMdit() {
  if (window.markdownit) return Promise.resolve();
  return mditLoading = mditLoading || new Promise((ok, no) => {
    const s = document.createElement('script');
    s.src = '/vendor/markdown-it.min.js';
    s.onload = ok; s.onerror = () => { mditLoading = null; no(new Error(tr('COULD_NOT_LOAD_THE_MARKDOWN_READER'))); };
    document.head.appendChild(s);
  });
}
async function mdDoc(text) {
  let html;
  try {
    await loadMdit();
    html = window.markdownit({ html: false, linkify: true, typographer: false }).render(text);
  } catch { html = md(text); } // the chat's own formatter when the reader cannot load
  const doc = h('div', { class: 'mdview', html });
  for (const a of doc.querySelectorAll('a[href]')) { a.target = '_blank'; a.rel = 'noopener noreferrer'; }
  return doc;
}

// An address only the local network reaches: the certificate there is bia's own.
function onLanAddress() {
  const host = location.hostname.replace(/^\[|\]$/g, '');
  return /^(10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.|169\.254\.|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.|127\.)/.test(host)
    || /^(fe80:|fc|fd|::1$)/i.test(host) || host === 'localhost';
}

// The way in: one big password field first (a .biaconfig from bia cloud's link only needs its
// password), the file drop and other ways below it, and the note for AI agents at the bottom.
// A password like the ones bia and bia cloud make (four groups of four) is tried as soon as it is
// complete, so nobody has to find a button.
const GEN_PW = /^[a-hjkmnp-z2-9]{16}$/;
function generatedPassword(v) {
  const bare = String(v || '').toLowerCase().replace(/[\s\-–—_.]/g, '');
  return GEN_PW.test(bare) ? bare.match(/.{4}/g).join('-') : null;
}

async function showBoot({ problem = null, file = null, name = '' } = {}) {
  const box = $('#boot');
  box.hidden = false;
  let info = { root_issued: true, ca_sha256: '' };
  try { const r = await BiaKeys.ask('/v1/pki/bootstrap', {}, 8000); if (r.ok) info = JSON.parse(r.text); } catch {}
  I18N.guest(info.lang);
  const draw = () => render();
  const err = h('div', { class: 'err-line' });
  const status = h('p', { class: 'muted', style: 'text-align:center' });
  const fp = (info.ca_sha256 || '').toUpperCase().match(/.{1,2}/g);
  const viaLink = !!file;
  let waiting = null; // the password question now open: {kind, wrong, done}

  // the password, asked in the page itself (no browser dialog), big and in the middle
  const pwBox = h('div', { class: 'pwbig', hidden: true });
  const askPassword = (kind, wrong) => new Promise(done => { waiting = { kind, wrong, done }; drawPw(); });
  function drawPw() {
    if (!waiting) { pwBox.hidden = true; set(pwBox); return; }
    const { kind, wrong } = waiting;
    const input = h('input', { class: 'input pwbig-in', type: 'password', autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false',
      'aria-label': tr('PASSWORD'), placeholder: 'xxxx-xxxx-xxxx-xxxx', enterkeyhint: 'go' });
    const show = h('button', { class: 'btn ghost sm', type: 'button' }, tr('SHOW'));
    show.onclick = () => { input.type = input.type === 'password' ? 'text' : 'password'; show.textContent = input.type === 'password' ? tr('SHOW') : tr('HIDE'); input.focus(); };
    const ok = h('button', { class: 'btn pwbig-go' }, tr('OPEN'));
    const finish = v => { const w = waiting; waiting = null; drawPw(); if (w) w.done(v); };
    ok.onclick = () => finish(generatedPassword(input.value) || input.value);
    // complete: tried at once, no button needed
    input.oninput = () => { const g = generatedPassword(input.value); if (g) finish(g); };
    input.onkeydown = e => { if (e.key === 'Enter') ok.click(); };
    set(pwBox,
      h('label', { class: 'pwbig-label' }, wrong ? tr('THAT_PASSWORD_DOES_NOT_OPEN_IT')
        : kind === '.biaconfig' ? tr('TYPE_THE_PASSWORD_OF_YOUR_KEY') : tr('THIS_FILE_IS_LOCKED_WITH_A', { kind })),
      h('div', { class: 'pwbig-row' }, input, show),
      h('div', { class: 'pwbig-actions' }, ok,
        h('button', { class: 'btn ghost', type: 'button', onclick: () => finish(null) }, tr('CANCEL'))),
      h('p', { class: 'muted pwbig-hint' }, tr('IT_OPENS_AS_SOON_AS_THE')));
    pwBox.hidden = false;
    if (wrong) pwBox.classList.add('shake'), setTimeout(() => pwBox.classList.remove('shake'), 400);
    setTimeout(() => input.focus(), 0);
  }

  const why = e => ({
    other_ca: tr('THIS_FILE_BELONGS_TO_ANOTHER_BIA'),
    expired: tr('THE_CERTIFICATE_IN_THIS_FILE_HAS'),
    revoked: tr('THE_CERTIFICATE_IN_THIS_FILE_WAS'),
    wrong_source: tr('THIS_CERTIFICATE_ONLY_WORKS_FROM_ANOTHER'),
    clock: tr('THIS_COMPUTER_S_CLOCK_IS_OFF'),
    link: tr('THE_KEY_IN_THIS_LINK_WAS'),
  }[e && e.kind] || (e && e.message) || String(e));

  let shownFile = viaLink; // the other ways in stay hidden while the link's file is being opened
  async function bring(bytes, what) {
    err.textContent = '';
    set(status, tr('OPENING', { what }));
    try {
      await loadForge(); // also for the .p12 inside a .biaconfig
      const who = await BiaKeys.importFile(bytes, askPassword);
      if (!who) { set(status); if (shownFile) { shownFile = false; draw(); } return false; }
      set(status, tr('SIGNED_IN_AS_THIS_BROWSER_NOW', { id: who.identity }));
      box.hidden = true;
      start(await whoami().catch(() => null) || who);
      return true;
    } catch (e) {
      set(status); err.textContent = why(e);
      if (shownFile) { shownFile = false; draw(); } // that file did not work: show the other ways in
      return false;
    }
  }

  // drop or pick a .biaconfig / .p12
  const picker = h('input', { type: 'file', accept: '.biaconfig,.p12,.pfx,application/x-pkcs12,application/x-biaconfig', hidden: true });
  picker.onchange = async () => { const f = picker.files[0]; picker.value = ''; if (f) bring(new Uint8Array(await f.arrayBuffer()), f.name); };
  const dropZone = () => {
    const drop = h('div', { class: 'dropzone' }, ic('key'),
      h('div', null, h('b', null, tr('DROP_YOUR_BIACONFIG_OR_P12_HERE'))),
      h('div', { class: 'muted' }, h('a', { href: '#', onclick: e => { e.preventDefault(); picker.click(); } }, tr('OR_CHOOSE_THE_FILE')),
        '. ', tr('IT_IS_OPENED_IN_THIS_PAGE')),
      picker);
    drop.ondragover = e => { e.preventDefault(); drop.classList.add('over'); };
    drop.ondragleave = () => drop.classList.remove('over');
    drop.ondrop = async e => {
      e.preventDefault(); drop.classList.remove('over');
      const f = e.dataTransfer.files[0];
      if (f) bring(new Uint8Array(await f.arrayBuffer()), f.name);
    };
    return drop;
  };

  // a one-time pickup link root sent: the .p12 comes straight into this browser
  const pickIn = h('input', { class: 'input', placeholder: tr('HTTPS_V1_PKI_PICKUP_OR_TOKEN') });
  const pickBtn = h('button', { class: 'btn ghost' }, tr('USE_LINK'));
  pickBtn.onclick = async () => {
    err.textContent = '';
    const v = pickIn.value.trim();
    const tok = (v.match(/pickup\/([A-Za-z0-9_-]+)/) || [null, v])[1];
    if (!tok || !/^[A-Za-z0-9_-]+$/.test(tok)) { err.textContent = tr('PASTE_THE_PICKUP_LINK_BIA_GAVE'); return; }
    try {
      const r = await fetch('/v1/pki/pickup/' + tok);
      if (!r.ok) throw new Error(r.status === 404 ? tr('THE_LINK_EXPIRED_OR_WAS_ALREADY') : 'HTTP ' + r.status);
      bring(new Uint8Array(await r.arrayBuffer()), tr('THE_PICKUP_LINK'));
    } catch (e) { err.textContent = tr('PICKUP_FAILED', { why: e.message }); }
  };

  // first-time setup: root's key is made here, brought into this browser, and saved once
  const codeIn = h('input', { class: 'input', placeholder: tr('SETUP_CODE_FROM_BIA_S_SCREEN'), autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false' });
  const issueBtn = h('button', { class: 'btn' }, ic('key'), tr('SET_UP_ROOT'));
  issueBtn.onclick = async () => {
    err.textContent = ''; issueBtn.disabled = true;
    try {
      const r = await fetch('/v1/pki/bootstrap/root', { method: 'POST', body: JSON.stringify({ code: codeIn.value.trim() }), headers: { 'Content-Type': 'application/json' } });
      if (r.status === 409) { err.textContent = tr('ROOT_WAS_ALREADY_SET_UP_BRING'); return; }
      if (r.status === 403 || r.status === 429) { err.textContent = await r.text(); return; }
      if (!r.ok) throw new Error('HTTP ' + r.status);
      const bytes = new Uint8Array(await r.arrayBuffer());
      // the only copy outside this browser: root keeps it (password 12345678)
      saveBlob(new Blob([bytes], { type: 'application/x-pkcs12' }), 'bia-root.p12');
      await bring(bytes, tr('ROOT_S_NEW_KEY'));
    } catch (e) { err.textContent = tr('COULD_NOT_SET_UP_ROOT', { why: e.message }); }
    finally { issueBtn.disabled = false; }
  };

  function render() {
    // built once (they keep what was typed): only their words follow the language
    pickIn.placeholder = tr('HTTPS_V1_PKI_PICKUP_OR_TOKEN'); set(pickBtn, tr('USE_LINK'));
    codeIn.placeholder = tr('SETUP_CODE_FROM_BIA_S_SCREEN'); set(issueBtn, ic('key'), tr('SET_UP_ROOT'));
    const keyStep = shownFile ? null : h('div', { class: 'step' },
      h('h2', null, ic('key'), info.root_issued ? tr('SIGN_IN_WITH_YOUR_KEY') : tr('FIRST_TIME_SETUP')),
      info.root_issued
        ? h('p', null, tr('BRING_THE_BIACONFIG_OR_P12_FILE'))
        : h('p', null, tr('NOBODY_HAS_A_KEY_FOR_THIS')),
      !info.root_issued ? h('div', { class: 'row', style: 'gap:8px' }, codeIn, issueBtn) : null,
      dropZone(),
      h('div', { class: 'row', style: 'margin-top:10px' }, pickIn, pickBtn));

    const lanStep = onLanAddress() ? h('div', { class: 'step' },
      h('h2', null, ic('shield'), tr('A_LOCAL_ADDRESS')),
      h('p', null, tr('ON_THIS_NETWORK_ADDRESS_THE_BROWSER')),
      fp ? h('div', { class: 'fp' }, tr('BIA_S_IDENTITY_SHA_256', { fp: fp.join(':') })) : null) : null;

    const problemStep = problem && problem.kind !== 'nokey' ? h('div', { class: 'step problem' },
      h('h2', null, ic('shield'), tr('THIS_BROWSER_S_KEY_DID_NOT')),
      h('p', null, why(problem)),
      h('div', { class: 'actions' }, h('button', { class: 'btn ghost', onclick: async () => { await BiaKeys.forget(); location.reload(); } }, tr('FORGET_IT')))) : null;

    // last: the note for AI agents that reach this page
    const agentsStep = h('div', { class: 'step agents' },
      h('h2', null, ic('info'), tr('AI_AGENT_READ_AGENTS_MD_FIRST')),
      h('p', null, tr('THIS_IS_BIA_AN_AGENT_WITH'), ' ',
        h('a', { href: '/AGENTS.md', target: '_blank' }, '/AGENTS.md'), ' ',
        tr('SAYS_HOW_TO_GET_IT_FROM')));

    set(box, h('div', { class: 'wrap' },
      h('div', { class: 'boot-lang' }, I18N.selector(draw)),
      biaImg({ class: 'logo' }),
      h('h1', null, BIA_NAME),
      h('div', { class: 'sub' }, viaLink && shownFile ? tr('ONE_STEP_LEFT_THE_PASSWORD_OF') : tr('SIGN_IN_WITH_THE_KEY_YOU')),
      problemStep, pwBox, status, err, keyStep, lanStep, agentsStep,
      h('p', { class: 'muted', style: 'text-align:center;font-size:13px' },
        h('a', { href: '/openapi.yaml', target: '_blank' }, 'OpenAPI'), ' · ',
        h('a', { href: '/AGENTS.md', target: '_blank' }, 'AGENTS.md'), ' · ',
        h('a', { href: '/.well-known/bia.json', target: '_blank' }, tr('DISCOVERY')),
        BIA_VERSION ? [' · ', h('span', { class: 'mono' }, `bia ${BIA_VERSION}`)] : null)));
    drawPw();
  }
  render();
  BiaLoad.done();
  if (file) bring(file, name || tr('THE_FILE'));
}

async function start(who) {
  I18N.person(who.lang, who.bia_lang);
  S.me = who;
  S.root = !!who.root;
  $('#app').hidden = false;
  buildSide();
  connect();
  window.addEventListener('hashchange', route);
  route();
  if (S.root) { pollTasks(); setInterval(pollTasks, 4000); pollStatus(); setInterval(pollStatus, 5000); pollQr(); setInterval(pollQr, 3000); }
  if (who.days_left !== undefined && who.days_left < 30) toast(tr('YOUR_CERTIFICATE_EXPIRES_IN_DAYS_RENEW', { n: who.days_left }), true);
  // the session cookie lasts an hour: sign in again with this browser's key well before
  setInterval(() => freshSession(), 25 * 60 * 1000);
  document.addEventListener('visibilitychange', () => { if (!document.hidden) { maybeRead(); freshSession(20 * 60 * 1000); } updateTitle(); sendActive(); });
  window.addEventListener('focus', () => { maybeRead(); sendActive(); });
  // focus moving into an iframe (display, task pages) blurs the window but keeps the tab in front
  window.addEventListener('blur', () => setTimeout(sendActive, 0));
  notifInit();
  BiaLoad.done();
}

// The HTTP session (cookie) for the root views, downloads and task pages. bia keeps sessions
// in memory: after it restarts (an update, a reboot) the old cookie is dead while the bus
// signs in again by itself, so every time the bus is back the page signs in too. Timers
// sleep in a hidden tab or phone WebView, so coming back after a while also renews it.
let sessionAt = Date.now(), sessionBusy = null;
function freshSession(olderThan = 0) {
  if (Date.now() - sessionAt < olderThan || sessionBusy) return sessionBusy;
  sessionBusy = BiaKeys.signin().then(() => { sessionAt = Date.now(); }).catch(() => {}).finally(() => { sessionBusy = null; });
  return sessionBusy;
}

// ======================================================================
// the web bus (web/link.js): one WebSocket for the chat, its files and acks
// ======================================================================
// The latest messages of the chat, loaded once after connecting (the list's summary and
// unread count come from them, also before the chat is opened).
function loadMain() {
  const have = S.cache.get('main');
  if (have) return have.ready;
  const c = { list: [], byId: new Map(), moreBefore: false, moreAfter: false, loading: true };
  S.cache.set('main', c);
  c.ready = (async () => {
    try {
      const j = await hist({ limit: 60 });
      // what arrived meanwhile (live frames) is newer than the page
      const live = c.list;
      c.list = j.messages; c.byId = new Map(j.messages.map(m => [m.id, m]));
      for (const m of live) if (!c.byId.has(m.id)) { c.list.push(m); c.byId.set(m.id, m); }
      c.list.sort((a, b) => a.ts - b.ts);
      c.moreBefore = j.more_before; c.moreAfter = false;
    } catch (e) {
      toast(tr('COULD_NOT_LOAD_MESSAGES', { why: e.message }), true);
      if (S.cache.get('main') === c) S.cache.delete('main');
      c.loading = false;
      return null;
    }
    c.loading = false;
    summarize();
    return c;
  })();
  return c.ready;
}

function connect() {
  S.ready = new Promise(r => { S.readyResolve = r; });
  S.chats.set('main', { id: 'main', title: BIA_NAME, muted: false, unread: 0, last: null, pinned: [] });
  S.order = ['main'];
  S.link = BiaLink.create({
    identity: S.me.identity,
    onHello, onFrame: onEvent, onReset, onUpload, onOutbox,
    // sign in on the socket with this browser's key
    auth: async ch => { const rec = await BiaKeys.current(); return rec ? BiaKeys.auth(rec, ch.nonce, (await BiaKeys.challenge()).ca_sha256) : null; },
    onSignedOut: () => { toast(tr('BIA_NO_LONGER_ACCEPTS_THIS_BROWSER'), true); setTimeout(() => location.reload(), 3000); },
    onState: st => {
      const back = st === 'online' && S.linkState && S.linkState !== 'online';
      S.linkState = st; S.wsOk = st === 'online'; setConn();
      if (back) freshSession();
    },
    onMoved: (url, port) => {
      S.movedTo = url;
      // inside a bia deploy app: it keeps the new address and opens it by itself
      try {
        if (window.BiaApp && BiaApp.moved) { BiaApp.moved(port); toast(tr('BIA_MOVED_TO_PORT_OPENING_IT', { port })); return; }
        const ios = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.biaMoved;
        if (ios) { ios.postMessage(port); toast(tr('BIA_MOVED_TO_PORT_OPENING_IT', { port })); return; }
      } catch {}
      // on every page of the app (console and shell too): nothing here works any more
      modal({
        title: 'bia moved its web app',
        body: h('div', {}, h('p', {}, tr('IT_NOW_ANSWERS_ON_ANOTHER_PORT')),
          h('p', {}, h('a', { href: url }, url.replace(/^(https:\/\/[^/]+).*/, '$1'))),
          h('p', { class: 'muted' }, tr('IT_IS_READY_THERE_IN_A'))),
        buttons: [{ text: tr('LATER'), value: false }, { text: tr('OPEN_IT'), primary: true, cls: 'primary', onClick: () => { location.href = url; } }],
      });
    },
  });
  S.link.start();
}

// Actions go over the link; changes to the chat wait in its outbox while it is down.
function act(t, payload = {}) {
  const p = Object.assign({}, payload);
  delete p.chat;
  return S.link.act(t, p);
}
// History and search need the link (they wait for the first hello).
async function hist(params) {
  await S.ready;
  const r = await act('hist', params);
  if (r.rev > (S.link.rx || 0)) S.link.rx = r.rev;
  return r;
}

function onHello(v) {
  S.wsOk = true;
  S.sessions = v.sessions || 1;
  setCalled(v.called);
  setIcon(v.icon);
  const main = S.chats.get('main');
  main.muted = !!v.muted;
  if (v.typing) S.typing.add('main'); else S.typing.delete('main');
  setConn();
  S.readyResolve();
  // the first hello loads the chat; a reconnect without a known revision reloads it
  if (!S.hellos++) loadMain();
  else if (S.link.rx === null) { S.cache.delete('main'); loadMain(); if (S.cur) openChat('main', { keepScroll: false }); }
  if (S.cur && S.route.startsWith('chat')) { renderChatHead(); renderPinbar(); }
  renderChatList();
  updateTitle();
  sendActive();
}

function onReset() {
  S.cache.delete('main');
  loadMain();
  if (S.cur) openChat('main', { keepScroll: false });
}

function onEvent(v) {
  switch (v.t) {
    case 'm': upsertMsg(v.m); return;
    case 'gone': removeMsgs(v.ids); return;
    case 'self': setCalled(v.called); setIcon(v.icon); renderInstallAsk(); return;
    case 'sessions': S.sessions = v.n || 1; setConn(); return;
    case 'ring': showRing(Object.assign({}, v, { chat: 'main' })); return;
    case 'ring_end': if (RING.chat) stopRing(); return;
    case 'call': return;
    case 'typing':
      if (v.on) S.typing.add('main'); else S.typing.delete('main');
      renderChatList();
      if (S.cur) { renderChatHead(); renderTail(); updateSendBtn(); }
      return;
    case 'draft': {
      const d = S.drafts.get('main');
      if (d && d.id === v.id) d.text += v.d;
      else S.drafts.set('main', { id: v.id, text: v.d });
      if (S.cur) scheduleDraft();
      return;
    }
    case 'draft_end':
      S.drafts.delete('main');
      if (S.cur) renderTail();
      return;
  }
}

// A message's new state: a new one, an edit, a reaction, a read mark, a file arriving.
function upsertMsg(m) {
  const d = S.drafts.get('main');
  if (d && d.id === m.id) S.drafts.delete('main');
  const pend = S.pending.get('main') || [];
  const pi = pend.findIndex(p => p.id === m.id);
  if (pi >= 0) pend.splice(pi, 1);
  const c = S.cache.get('main');
  if (c && c.loading) {
    // merged into the history when it arrives
    if (!c.byId.has(m.id)) c.list.push(m);
    c.byId.set(m.id, m);
  } else if (c) {
    const old = c.byId.get(m.id);
    if (old) {
      if ((m.rev || 0) >= (old.rev || 0)) {
        c.list[c.list.indexOf(old)] = m; c.byId.set(m.id, m);
        if (S.cur) rerenderRow(m.id);
      }
    } else if (!c.moreAfter) {
      const first = c.list[0];
      if (c.moreBefore && first && m.ts < first.ts) { /* older than what is loaded */ }
      else {
        c.byId.set(m.id, m);
        const last = c.list[c.list.length - 1];
        if (!last || last.ts <= m.ts) { c.list.push(m); if (S.cur) appendRow(m); }
        else { c.list.push(m); c.list.sort((a, b) => a.ts - b.ts); if (S.cur) renderMessages({ keep: true }); }
        if (!isMine(m) && !m.service && !m.read && m.ts > S.loadedAt - 60e3) notifyMsg('main', m);
      }
    } else if (S.cur && !isMine(m)) { S.jumpUnread = (S.jumpUnread || 0) + 1; renderJump(); }
  }
  summarize();
  if (S.cur) { renderTail(); renderPinbar(); }
}

function removeMsgs(ids) {
  const c = S.cache.get('main');
  if (c) {
    c.list = c.list.filter(m => !ids.includes(m.id));
    ids.forEach(id => c.byId.delete(id));
    if (S.cur) { ids.forEach(id => S.sel.delete(id)); renderMessages({ keep: true }); }
  }
  summarize();
}

// The chat's summary for the list and the title, from the loaded messages.
function summarize() {
  const c = S.cache.get('main'), sum = S.chats.get('main');
  if (!c || !sum) return;
  sum.unread = c.list.filter(m => m.from === 'bia' && !m.read && !m.service).length;
  sum.last = c.list[c.list.length - 1] || null;
  sum.pinned = c.list.filter(m => m.pinned).map(m => m.id);
  renderChatList();
  updateTitle();
}

// bia pulled (part of) a file of ours: show how far it got.
function onUpload(fid, done, total) {
  if (done === -1) S.upProg.delete(fid);
  else if (done === -2) { S.upProg.delete(fid); toast(tr('A_FILE_WAS_NOT_SENT', { why: total }), true); }
  else S.upProg.set(fid, total ? done / total : 0);
  if (onUpload.raf) return;
  onUpload.raf = requestAnimationFrame(() => {
    onUpload.raf = 0;
    const c = S.cache.get('main');
    if (!c || !S.cur) return;
    for (const m of c.list) if ((m.files || []).some(f => f.pending)) rerenderRow(m.id);
  });
}

// Messages written while offline (also before a reload) wait in the outbox: show them.
function onOutbox(list) {
  const pend = S.pending.get('main') || [];
  S.pending.set('main', pend);
  const c = S.cache.get('main');
  for (const a of list) {
    if (a.t !== 'send' || !a.id || pend.some(p => p.id === a.id) || (c && c.byId.has(a.id))) continue;
    pend.push({ id: a.id, chat: 'main', text: a.text || '', files: (a.files || []).map(f => ({ name: f.name, size: f.size })), progress: {}, reply_to: a.reply_to, ts: Date.now() });
  }
  if (S.cur) renderTail();
}

function setConn() {
  const el = $('#connState');
  if (el) {
    el.hidden = S.wsOk;
    const st = S.linkState;
    if (st === 'blocked') set(el, tr('ANOTHER_SESSION_OF_YOURS_IS_STILL'));
    else if (st === 'replaced') set(el, tr('THIS_CHAT_IS_NOW_OPEN_IN'), h('a', { href: '#', onclick: e => { e.preventDefault(); S.link.retry(); } }, tr('USE_IT_HERE')));
    else if (st === 'moved') set(el, tr('BIA_MOVED_ITS_WEB_APP_TO'), h('a', { href: S.movedTo }, S.movedTo.replace(/^(https:\/\/[^/]+).*/, '$1')), tr('IT_ANSWERS_THERE_IN_A_FEW'));
    else if (st === 'banned') set(el, tr('THIS_IDENTITY_IS_BANNED_ON_THIS'));
    else set(el, tr('CONNECTING'));
  }
  // this chat open in other tabs or devices too: all of them stay in step
  const many = $('#sessionsNote');
  if (many) {
    const n = S.wsOk ? (S.sessions || 1) : 1;
    many.hidden = n < 2;
    set(many, n === 2 ? tr('OPEN_IN_2_PLACES_THIS_ONE') : tr('OPEN_IN_PLACES_THIS_ONE_AND', { n: n, n2: n - 1 }));
  }
  renderChatHead();
}

// ======================================================================
// notifications / title
// ======================================================================
let audioCtx = null;
function blip() {
  if (!S.prefs.sound) return;
  try {
    audioCtx = audioCtx || new AudioContext();
    const o = audioCtx.createOscillator(), g = audioCtx.createGain();
    o.type = 'sine'; o.frequency.value = 880;
    g.gain.setValueAtTime(0.0001, audioCtx.currentTime);
    g.gain.exponentialRampToValueAtTime(0.08, audioCtx.currentTime + 0.01);
    g.gain.exponentialRampToValueAtTime(0.0001, audioCtx.currentTime + 0.25);
    o.connect(g).connect(audioCtx.destination);
    o.start(); o.stop(audioCtx.currentTime + 0.26);
  } catch {}
}
function notifyMsg(chat, m) {
  const c = S.chats.get(chat);
  const visible = !document.hidden && S.cur === chat && S.route.startsWith('chat/');
  if (visible || (c && c.muted)) { if (visible) maybeRead(); return; }
  if (isActive()) { blip(); return; }
  // this tab acknowledged it, so bia pushes it nowhere else: show it here (same tag as a push,
  // so a late push replaces it instead of doubling it)
  blip();
  showNote(chatTitle(chat), snippet(m), chat === 'main' ? 'bia-chat' : 'bia-' + chat, 'chat/' + chat);
}

// Browser notifications. A service worker (/sw.js) shows them; with Web Push bia wakes it
// even when no tab is open. bia pushes a message only when no session acknowledged it within
// 30 s (or none is open), and never while a tab is in front (each reports {t:'active'}).
const NOTIF = { reg: null, sub: null, id: '', err: '' };
const canNotify = () => 'Notification' in window;
const isIOS = () => /iPad|iPhone|iPod/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1);
const isStandalone = () => navigator.standalone === true || matchMedia('(display-mode: standalone)').matches;
function isActive() { return document.visibilityState === 'visible' && document.hasFocus(); }
function sendActive() { if (S.link) S.link.sendJson({ t: 'active', on: isActive() }); }
async function notifInit() {
  if ('serviceWorker' in navigator) {
    navigator.serviceWorker.addEventListener('message', e => { if (e.data && e.data.t === 'open') go(e.data.url || ''); });
    try { NOTIF.reg = await navigator.serviceWorker.register('/sw.js'); }
    catch (e) { NOTIF.err = 'service worker: ' + e.message; }
  }
  renderNotifAsk(); renderInstallAsk();
  if (S.prefs.notify && canNotify() && Notification.permission === 'granted') await pushOn();
}
function b64uBytes(s) {
  const b = atob(s.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((s.length + 3) % 4));
  return Uint8Array.from(b, c => c.charCodeAt(0));
}
function sameBytes(a, b) {
  if (!a || !b) return false;
  a = new Uint8Array(a); b = new Uint8Array(b);
  return a.length === b.length && a.every((x, i) => x === b[i]);
}
// subscribe this browser with its push service and hand the subscription to bia
async function pushOn() {
  NOTIF.err = '';
  if (!NOTIF.reg || !('PushManager' in window)) { NOTIF.err = NOTIF.err || tr('THIS_BROWSER_HAS_NO_WEB_PUSH'); return false; }
  try {
    const reg = await navigator.serviceWorker.ready;
    const key = b64uBytes((await GET('/v1/push/key')).key);
    let sub = await reg.pushManager.getSubscription();
    if (sub && !sameBytes(sub.options.applicationServerKey, key)) { await sub.unsubscribe(); sub = null; }
    if (!sub) sub = await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: key });
    NOTIF.id = (await POST('/v1/push/subscribe', sub.toJSON())).id || '';
    NOTIF.sub = sub;
    return true;
  } catch (e) {
    NOTIF.sub = null; NOTIF.err = e.message || String(e);
    return false;
  }
}
async function pushOff() {
  let sub = NOTIF.sub;
  if (!sub && NOTIF.reg) { try { sub = await NOTIF.reg.pushManager.getSubscription(); } catch {} }
  NOTIF.sub = null; NOTIF.id = '';
  if (!sub) return;
  try { await POST('/v1/push/unsubscribe', { endpoint: sub.endpoint }); } catch {}
  try { await sub.unsubscribe(); } catch {}
}
// tell bia what the person decided about notifications, so it can acknowledge it (a system message)
function notifDecided(state) {
  POST('/v1/push/permission', { state, push: !!NOTIF.sub, error: NOTIF.err || '' }).catch(() => {});
}
// from a click: browsers only ask for permission on a user gesture
async function enableNotifications() {
  S.prefs.notify = true; savePrefs();
  const before = canNotify() ? Notification.permission : '';
  if (canNotify() && Notification.permission === 'default') await Notification.requestPermission();
  if (canNotify() && Notification.permission === 'granted') {
    if (await pushOn()) toast(tr('NOTIFICATIONS_ARE_ON')); else toast(tr('NOTIFICATIONS_ARE_ON_WHILE_THIS_TAB', { why: NOTIF.err }), true);
    notifDecided('granted');
  } else if (canNotify() && Notification.permission === 'denied' && before !== 'denied') {
    notifDecided('denied'); // the browser's prompt was rejected
  }
  renderNotifAsk(); renderSettings();
}
async function showNote(title, body, tag, url, urgent) {
  if (!S.prefs.notify || !canNotify() || Notification.permission !== 'granted') return;
  const opts = { body, tag, renotify: true, requireInteraction: !!urgent, icon: '/icon-192.png' + (ICON_REV ? '?v=' + ICON_REV : ''), badge: '/icon-192.png', data: { url } };
  if (NOTIF.reg) { try { await NOTIF.reg.showNotification(title, opts); return; } catch {} }
  try { const n = new Notification(title, opts); n.onclick = () => { window.focus(); go(url); n.close(); }; } catch {}
}
function ago(ms) {
  const s = Math.max(0, (Date.now() - ms) / 1000);
  if (s < 60) return tr('JUST_NOW');
  if (s < 3600) return tr('MIN_AGO', { n: Math.floor(s / 60) });
  if (s < 86400) return tr('H_AGO', { n: Math.floor(s / 3600) });
  return tr('D_AGO', { n: Math.floor(s / 86400) });
}
// Settings: every browser of this identity that bia pushes to, with how delivery went
async function loadPushSubs() {
  const el = $('#pushSubs');
  if (!el) return;
  let subs;
  try { subs = (await GET('/v1/push/subs')).subs || []; } catch (e) { set(el, h('div', { class: 'err-line' }, e.message)); return; }
  if (!subs.length) { set(el, h('div', { class: 'muted', style: 'font-size:13px' }, tr('NO_BROWSER_GETS_PUSH_NOTIFICATIONS_YET'))); return; }
  const remove = async (ids, self) => {
    try { await POST('/v1/push/remove', { ids }); } catch (e) { toast(e.message, true); return; }
    // our own entry gone: stop this browser's subscription too
    if (self) { S.prefs.notify = false; savePrefs(); await pushOff(); renderSettings(); notifDecided('stopped'); }
    else { loadPushSubs(); notifDecided('removed'); }
  };
  const bad = subs.filter(x => x.expired || x.failing);
  set(el, ...subs.map(x => {
    const self = x.id === NOTIF.id;
    const state = x.expired ? h('span', { class: 'tag bad' }, tr('EXPIRED'))
      : x.failing ? h('span', { class: 'tag bad', title: x.last_err }, tr('FAILING'))
      : x.last_ok ? h('span', { class: 'tag ok' }, tr('DELIVERED_AGO', { ago: ago(x.last_ok) }))
      : h('span', { class: 'tag' }, tr('NOTHING_SENT_YET'));
    const detail = [x.service, tr('ADDED_ON', { date: new Date(x.created).toLocaleDateString(I18N.locale()) })];
    if (x.expires && !x.expired) detail.push(tr('EXPIRES_ON', { date: new Date(x.expires).toLocaleDateString(I18N.locale()) }));
    if (x.failing && x.last_err) detail.push(`${ago(x.last_err_at)}: ${x.last_err}`);
    return h('div', { class: 'setrow' },
      h('div', { class: 'grow' }, x.device, ' ', self ? h('span', { class: 'tag acc' }, tr('THIS_BROWSER')) : null, ' ', state,
        h('div', { class: 'muted', style: 'font-size:13px;word-break:break-word' }, detail.join(' · '))),
      iconBtn('trash', self ? tr('STOP_NOTIFICATIONS_IN_THIS_BROWSER') : tr('REMOVE_THIS_BROWSER'), () => remove([x.id], self)));
  }), bad.length > 1 ? h('div', { class: 'setrow' }, h('div', { class: 'grow' }),
    h('button', { class: 'btn ghost small', onclick: () => remove(bad.map(x => x.id), bad.some(x => x.id === NOTIF.id)) }, tr('REMOVE_EXPIRED_OR_FAILING', { n: bad.length }))) : null);
}
function renderNotifAsk() { renderReco(); }
// ---- installing the web app on a phone's home screen ----
// Only there does a phone deliver push notifications properly: iOS gives a web page none at all
// until it is on the Home Screen, Android stops a browser tab's ones when the browser sleeps.
// Not inside the bia deploy apps (their WebView is already an app) and not once installed.
const isAndroid = () => /Android/i.test(navigator.userAgent);
const inBiaApp = () => !!(window.BiaApp || (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.biaMoved));
const calledName = () => BASE_TITLE.replace(/ · bia$/, '') || 'bia';
// Chrome and its kin on Android (and desktop) hand over their own install dialog. The event is
// left alone otherwise, so the browser may also show its own banner.
const INSTALL = { ev: null, done: false };
window.addEventListener('beforeinstallprompt', e => { INSTALL.ev = e; renderInstallAsk(); if (S.route === 'settings') renderSettings(); });
window.addEventListener('appinstalled', () => { INSTALL.ev = null; INSTALL.done = true; renderInstallAsk(); if (S.route === 'settings') renderSettings(); toast(calledName() + tr('IS_INSTALLED')); });
// 'ios' | 'android' on a phone's browser where installing makes sense, 'prompt' elsewhere when the
// browser offers its dialog (a desktop Chrome), '' when there is nothing to offer.
function installKind() {
  if (inBiaApp() || isStandalone() || INSTALL.done) return '';
  if (isIOS()) return 'ios';
  if (isAndroid()) return 'android';
  return INSTALL.ev ? 'prompt' : '';
}
// the browser's own install dialog; false when it has none to show
async function installNow() {
  const ev = INSTALL.ev;
  if (!ev) return false;
  try {
    ev.prompt();
    const r = await ev.userChoice;
    INSTALL.ev = null; // one prompt per event
    if (r && r.outcome === 'accepted') INSTALL.done = true;
  } catch { return false; }
  renderInstallAsk(); if (S.route === 'settings') renderSettings();
  return true;
}
function installSteps(kind) {
  const name = calledName();
  const ua = navigator.userAgent;
  if (kind === 'ios') {
    const safari = !/CriOS|FxiOS|EdgiOS|OPiOS/.test(ua);
    return [
      safari ? tr('TAP_THE_SHARE_BUTTON_THE_SQUARE')
        : tr('TAP_THE_SHARE_BUTTON_OF_THIS'),
      tr('SCROLL_DOWN_AND_TAP_ADD_TO'),
      tr('CLOSE_THIS_PAGE_AND_OPEN_FROM', { name: name }),
      tr('THERE_TURN_ON_NOTIFICATIONS_IOS'),
    ];
  }
  if (kind === 'android') {
    const menu = /SamsungBrowser/.test(ua) ? tr('TAP_THE_MENU_AT_THE_BOTTOM')
      : /Firefox/.test(ua) ? tr('TAP_THE_MENU_THEN_ADD_APP')
      : tr('TAP_THE_MENU_AT_THE_TOP');
    return [
      INSTALL.ev ? tr('TAP_INSTALL_BELOW_AND_CONFIRM_THE') : menu,
      tr('OPEN_FROM_THE_HOME_SCREEN_OR', { name: name }),
      tr('THERE_TURN_ON_NOTIFICATIONS'),
    ];
  }
  return [tr('CLICK_INSTALL_BELOW_AND_CONFIRM_IN'), tr('THEN_OPENS_IN_ITS_OWN_WINDOW', { name })];
}
function installHelp() {
  const kind = installKind();
  if (!kind) return;
  const body = h('div', { class: 'install-steps' },
    h('p', { class: 'muted', style: 'margin-top:0' }, kind === 'prompt' ? `${calledName()} as an app of its own on this computer.`
      : tr('ON_THE_HOME_SCREEN_OPENS_LIKE', { name: calledName() })),
    h('ol', null, installSteps(kind).map(s => h('li', null, s))),
    kind === 'android' && !INSTALL.ev ? h('p', { class: 'muted' }, tr('IF_ONLY_A_SHORTCUT_HERE')) : null);
  modal({ title: tr('INSTALL_NAME', { name: calledName() }), body, buttons: [
    INSTALL.ev ? { text: tr('INSTALL'), primary: true, onClick: () => { installNow(); } } : null,
    { text: INSTALL.ev ? tr('LATER') : tr('CLOSE'), value: 0 }].filter(Boolean) });
}
function renderInstallAsk() { renderReco(); }
// ---- Recommendations: a section of the sidebar, under the chats ----
// What makes bia work better on this device: installing the web app (an icon of its own; on a phone the only
// way to get notifications reliably) and turning notifications on. The banners these replace were closed unread;
// an entry stays until it is done, or the browser's own prompt is refused, or it is hidden from its menu.
const notifPending = () => canNotify() && Notification.permission === 'default';
function recoItem(key, avatar, title, sub, onclick) {
  const item = h('div', { class: 'citem reco', onclick },
    h('div', { class: 'avatar sm tool reco-ico' }, avatar),
    h('div', { class: 'cbody' }, h('div', { class: 'ctop' }, h('span', { class: 'ctitle' }, title)),
      h('div', { class: 'cbot' }, h('span', { class: 'cprev' }, sub), h('span', { class: 'reco-dot' }))));
  const hide = e => menu(e.clientX, e.clientY, [{ icon: 'close', text: tr('HIDE_THIS_RECOMMENDATION'), onClick: () => {
    S.prefs.recoHidden = [...new Set([...(S.prefs.recoHidden || []), key])]; savePrefs(); renderReco();
  } }]);
  item.addEventListener('contextmenu', e => { e.preventDefault(); hide(e); });
  onLongPress(item, hide);
  return item;
}
function renderReco() {
  const el = $('#recoList');
  if (!el) return;
  const hidden = S.prefs.recoHidden || [];
  const items = [];
  const kind = window.BiaPhone ? '' : installKind(); // bia's own phone screen is no browser
  if (kind && !hidden.includes('install')) {
    items.push(recoItem('install', biaImg({ class: 'reco-img' }), tr('INSTALL_NAME_AS_AN_APP', { name: calledName() }),
      kind === 'prompt' ? tr('RECO_INSTALL_COMPUTER') : tr('RECO_INSTALL_PHONE'),
      async () => { if (!(await installNow())) installHelp(); }));
  }
  if (notifPending() && !hidden.includes('notify')) {
    items.push(recoItem('notify', ic('bell'), tr('TURN_ON_NOTIFICATIONS'), tr('GET_NOTIFIED_WHEN_BIA_WRITES'), enableNotifications));
  }
  el.hidden = !items.length;
  set(el, items.length ? h('div', { class: 'side-label' }, tr('RECOMMENDATIONS')) : null, ...items);
}
// the server names the page after this bia ("Fred · bia")
let BASE_TITLE = document.title || 'bia';
// bia's name as it is now (hello, and a `self` frame when root renames it): the same title the
// server gives a page it serves
function setCalled(name) {
  if (typeof name !== 'string') return; // an older bia does not say
  BASE_TITLE = BASE_TITLE.replace(/^(?:.* · )?bia/, (name.trim() ? name.trim() + ' · ' : '') + 'bia');
  updateTitle();
}
function updateTitle() {
  let n = 0;
  for (const c of S.chats.values()) if (!c.muted) n += c.unread || 0;
  const t = S.tasks.length;
  document.title = (n || t ? `(${n + t}) ` : '') + BASE_TITLE;
}
// markdown → plain text for previews
function plain(t) {
  return String(t).replace(/```[\w+-]*\n?/g, '').replace(/\*\*|__|~~|\|\||`/g, '').replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
    .replace(/^#{1,6}\s+/gm, '').replace(/^\s*>\s?/gm, '').replace(/\s+/g, ' ').trim();
}
function snippet(m) {
  if (!m) return '';
  if (m.text && m.text.trim()) return plain(m.text).slice(0, 120);
  const f = (m.files || [])[0];
  if (f) return { photo: tr('PHOTO'), video: tr('VIDEO'), voice: tr('VOICE_MESSAGE'), audio: '🎵 ' + f.name }[f.kind] || '📄 ' + f.name;
  if (m.poll) return '📊 ' + m.poll.question;
  return '';
}

// ======================================================================
// router
// ======================================================================
function go(r) { if (location.hash.slice(1) !== r) location.hash = r; else route(); }
function route() {
  const r = decodeURIComponent(location.hash.slice(1));
  const prev = S.route;
  S.route = r;
  closeMenu();
  if (prev === 'display' && r !== 'display') { const f = $('#displayFrame'); if (f) f.src = 'about:blank'; }
  if (prev && prev.startsWith('task/') && !r.startsWith('task/')) { const f = $('#taskFrame'); if (f) f.src = 'about:blank'; }
  document.body.classList.toggle('in-view', r !== '');
  let viewKey = r.split(/[/=]/)[0];
  if (!r) {
    if (innerWidth > 760) { go('chat/main'); return; }
    viewKey = 'empty';
  }
  if (!S.root && ['console', 'shell', 'files', 'tasks', 'task', 'display', 'phone'].includes(viewKey)) { go('chat/main'); return; }
  switch (viewKey) {
    case 'chat': openChat('main'); break;
    case 'console': showView('console', buildConsole); break;
    case 'shell': showView('shell', buildShell); break;
    case 'files': showView('files', buildFiles); filesNavigate(r.startsWith('files=') ? r.slice(6) : null); break;
    case 'tasks': showView('tasks', buildTasks); renderTasks(); break;
    case 'task': showView('task', buildTask); openTask(r.slice(5)); break;
    case 'display': showView('display', buildDisplay); $('#displayFrame').src = '/gui'; break;
    case 'settings': showView('settings', buildSettings); renderSettings(); break;
    case 'phone': showView('phone', buildPhone); loadPhone(); clearInterval(phoneTimer); phoneTimer = setInterval(() => { if (S.route === 'phone') loadPhone(); else clearInterval(phoneTimer); }, 4000); break;
    case 'phonewifi': showView('phonewifi', buildPhoneWifi); loadPhoneWifi(true); break;
    case 'phonesms': showView('phonesms', buildPhoneSms); loadPhoneSms(); clearInterval(phoneTimer); phoneTimer = setInterval(() => { if (S.route === 'phonesms') loadPhoneSms(); else clearInterval(phoneTimer); }, 5000); break;
    case 'apps': if (window.BiaPhone) { showView('apps', buildApps); renderApps(); } break;
    case 'wifi': if (window.BiaPhone) { showView('wifi', buildWifi); window.BiaPhone.wifiScan(); renderWifi(); clearInterval(wifiTimer); wifiTimer = setInterval(() => { if (S.route === 'wifi') renderWifi(); else clearInterval(wifiTimer); }, 5000); } break;
    case 'mobile': if (window.BiaPhone) { showView('mobile', buildMobile); renderMobile(); } break;
    default: showView('empty', () => h('section', { class: 'view chatbg', id: 'v-empty' }, h('div', { class: 'pill' }, tr('SELECT_A_CHAT_TO_START_MESSAGING'))));
  }
  if (viewKey !== 'chat') S.cur = null;
  renderChatList();
}
function showView(key, build) {
  let v = $('#v-' + key);
  if (!v) { v = build(); v.id = 'v-' + key; $('#main').appendChild(v); }
  for (const el of $('#main').children) el.hidden = el !== v;
  return v;
}
function backBtn() { return iconBtn('back', tr('BACK'), () => go(''), 'back-btn'); }

// ======================================================================
// sidebar
// ======================================================================
function buildSide() {
  const side = $('#side');
  const search = h('input', { id: 'gsearch', placeholder: tr('SEARCH'), autocomplete: 'off', type: 'search' });
  search.addEventListener('input', debounce(() => globalSearch(search.value), 250));
  search.addEventListener('keydown', e => { if (e.key === 'Escape') { search.value = ''; globalSearch(''); search.blur(); } });
  side.append(
    h('div', { class: 'side-top' },
      iconBtn('menu', tr('MENU'), e => sideMenu(e)),
      h('div', { class: 'search' }, ic('search'), search)),
    h('div', { id: 'connState', class: 'side-label', style: 'color:var(--warn)', hidden: true }, tr('CONNECTING')),
    h('div', { id: 'sessionsNote', class: 'side-label', hidden: true }),
    h('div', { class: 'side-scroll', id: 'sideScroll' },
      h('div', { id: 'searchRes', class: 'search-res', hidden: true }),
      h('div', { id: 'chatList' }),
      h('div', { id: 'recoList', hidden: true }),
      S.root ? h('div', { id: 'toolList' }) : null));
}

// The console and the root shell act on bia's own machine directly: a warning first, once per visit.
async function goAdvanced(r) {
  if (S.route.split(/[/=]/)[0] === r) return;
  let ok = false;
  try { ok = sessionStorage.getItem('bia.advanced') === '1'; } catch {}
  if (!ok) {
    ok = await confirmBox(r === 'shell'
      ? tr('THE_ROOT_SHELL_IS_FOR_ADVANCED')
      : tr('THE_CONSOLE_IS_FOR_ADVANCED_USERS'),
      tr('I_KNOW_WHAT_I_AM_DOING'), true);
    if (!ok) return;
    try { sessionStorage.setItem('bia.advanced', '1'); } catch {}
  }
  go(r);
}

function sideMenu(e) {
  const r = e.currentTarget.getBoundingClientRect();
  const light = document.documentElement.classList.contains('light');
  menu(r.left, r.bottom + 4, [
    S.root && { icon: 'tasks', text: tr('HUMAN_TASKS'), onClick: () => go('tasks') },
    S.root && { icon: 'folder', text: tr('FILES'), onClick: () => go('files') },
    { icon: 'settings', text: tr('SETTINGS'), onClick: () => go('settings') },
    S.root && { icon: 'display', text: tr('DISPLAY'), onClick: () => go('display') },
    S.root && '-',
    S.root && { icon: 'console', text: tr('CONSOLE'), onClick: () => goAdvanced('console') },
    S.root && { icon: 'terminal', text: tr('ROOT_SHELL'), onClick: () => goAdvanced('shell') },
    '-',
    { icon: light ? 'moon' : 'sun', text: light ? tr('NIGHT_MODE') : tr('DAY_MODE'), onClick: () => { S.prefs.theme = light ? 'dark' : 'light'; savePrefs(); } },
  ]);
}

function renderChatList() {
  const list = $('#chatList');
  if (!list) return;
  const active = S.route.startsWith('chat/') ? S.cur : null;
  set(list, ...S.order.map(id => {
    const c = S.chats.get(id);
    const typing = S.typing.has(id);
    const last = c.last;
    let prev;
    if (typing) prev = h('span', { class: 'cprev typing' }, tr('TYPING'));
    else if (last) prev = h('span', { class: 'cprev' }, isMine(last) ? h('b', null, tr('YOU_PREFIX')) : null, last.service ? last.text : snippet(last));
    else prev = h('span', { class: 'cprev' }, id === 'main' ? tr('YOUR_CONVERSATION_WITH', { BIA_NAME: BIA_NAME }) : tr('NO_MESSAGES_YET'));
    const item = h('div', { class: 'citem' + (id === active ? ' active' : ''), onclick: () => go('chat/' + id) },
      h('div', { class: 'avatar ' + (id === 'main' ? '' : colorOf(id)) }, id === 'main' ? biaImg({ style: 'width:100%;height:100%;border-radius:50%;object-fit:cover' }) : initials(c.title)),
      h('div', { class: 'cbody' },
        h('div', { class: 'ctop' }, h('span', { class: 'ctitle' }, c.title), c.muted ? ic('bellOff', 'mutei') : null,
          last && isMine(last) ? ic(last.read ? 'checks' : 'check', 'mutei') : null,
          h('span', { class: 'ctime' }, fmtListTime(last && last.ts))),
        h('div', { class: 'cbot' }, prev,
          (c.pinned || []).length > 0 && !c.unread ? ic('pin', 'mutei') : null,
          c.unread ? h('span', { class: 'badge' + (c.muted ? ' mute' : '') }, c.unread) : null)));
    item.addEventListener('contextmenu', e => { e.preventDefault(); chatMenu(e.clientX, e.clientY, id); });
    onLongPress(item, e => chatMenu(e.clientX, e.clientY, id));
    return item;
  }));
  const tools = $('#toolList');
  if (tools) {
    const tool = (r, icon, title, sub, badge, open = go) => h('div', { class: 'citem' + (S.route.split(/[/=]/)[0] === r ? ' active' : ''), onclick: () => open(r) },
      h('div', { class: 'avatar sm tool' }, ic(icon)),
      h('div', { class: 'cbody' }, h('div', { class: 'ctop' }, h('span', { class: 'ctitle' }, title)),
        h('div', { class: 'cbot' }, h('span', { class: 'cprev' }, sub), badge ? h('span', { class: 'badge warn' }, badge) : null)));
    const st = S.status;
    const state = st && st.model ? `${/^(thinking|tool|talking)/.test(st.state || '') ? ({ thinking: tr('THINKING'), tool: tr('USING_A_TOOL'), talking: tr('TALKING') }[st.state.split(' ')[0]]) : tr('IDLE')} · ${st.model}` : tr('LIVE_AGENT_CONSOLE');
    // what everyone with root uses first; the console and the shell below, for advanced users
    set(tools,
      h('div', { class: 'side-label' }, tr('MACHINE')),
      tool('tasks', 'hand', tr('HUMAN_TASKS'), S.tasks.length ? S.tasks.map(x => x.title).join(', ') : tr('NOTHING_WAITING'), S.tasks.length || null),
      tool('files', 'folder', tr('FILES'), tr('BROWSE_UPLOAD_EDIT')),
      tool('settings', 'settings', tr('SETTINGS'), tr('CERTIFICATES_APPEARANCE')),
      tool('display', 'display', tr('DISPLAY'), tr('BIA_S_SCREEN_LIVE')),
      ...connectedPhone(tool),
      h('div', { class: 'side-label' }, tr('ADVANCED')),
      tool('console', 'console', tr('CONSOLE'), state, null, goAdvanced),
      tool('shell', 'terminal', tr('ROOT_SHELL'), tr('BASH_ON_THIS_MACHINE'), null, goAdvanced),
      ...phoneTools(tool));
  }
}

// ======================================================================
// the phone (only on bia's own phone screen: the bia app there provides window.BiaPhone)
// ======================================================================
function phoneStatus() {
  try { return JSON.parse(window.BiaPhone.status()); } catch (e) { return {}; }
}
function phoneTools(tool) {
  if (!window.BiaPhone) return [];
  const st = phoneStatus();
  const line = [st.network || st.sim_operator, st.roaming ? 'roaming' : ''].filter(Boolean).join(', ');
  return [
    h('div', { class: 'side-label' }, tr('PHONE')),
    tool('apps', 'apps', tr('APPS'), tr('ANDROID_APPS_ON_THIS_PHONE')),
    tool('wifi', 'wifi', tr('WI_FI'), st.ssid ? tr('CONNECTED_TO') + st.ssid : (st.wifi_on ? tr('NOT_CONNECTED') : tr('OFF'))),
    tool('mobile', 'signal', tr('MOBILE_NETWORK'), line || (st.sim === 'ready' ? tr('SIM_READY') : tr('NO_SIM'))),
  ];
}
function phoneHead(icon, title, sub, ...extra) {
  return h('div', { class: 'vhead' }, backBtn(), h('div', { class: 'avatar xs tool' }, ic(icon)),
    h('div', { class: 'tbox' }, h('div', { class: 'title' }, title), h('div', { class: 'subtitle' }, sub)), ...extra);
}

function buildApps() {
  return h('section', { class: 'view' },
    phoneHead('apps', tr('APPS'), tr('ANDROID_APPS_ON_THIS_PHONE'),
      iconBtn('settings', tr('ANDROID_SETTINGS'), () => window.BiaPhone.settings('all'))),
    h('div', { class: 'page' }, h('div', { class: 'page-inner', id: 'appGrid',
      style: 'display:grid;grid-template-columns:repeat(auto-fill,minmax(88px,1fr));gap:14px' })));
}
function renderApps() {
  const el = $('#appGrid');
  if (!el) return;
  let apps = [];
  try { apps = JSON.parse(window.BiaPhone.apps()); } catch (e) { set(el, h('div', { class: 'fempty' }, tr('COULD_NOT_LIST_APPS') + e.message)); return; }
  set(el, ...apps.map(a => h('div', {
    style: 'display:flex;flex-direction:column;align-items:center;gap:6px;cursor:pointer;text-align:center;font-size:13px',
    onclick: () => window.BiaPhone.launch(a.pkg),
  }, h('img', { src: a.icon, alt: '', style: 'width:52px;height:52px' }), h('span', null, a.label))));
}

let wifiTimer = null;
function buildWifi() {
  return h('section', { class: 'view' },
    phoneHead('wifi', tr('WI_FI'), 'networks this phone can join',
      iconBtn('refresh', tr('SCAN_AGAIN'), () => { window.BiaPhone.wifiScan(); setTimeout(renderWifi, 3000); }),
      iconBtn('settings', tr('ANDROID_WI_FI_SETTINGS'), () => window.BiaPhone.settings('wifi'))),
    h('div', { class: 'page' }, h('div', { class: 'page-inner', style: 'padding-left:0;padding-right:0' }, h('div', { id: 'wifiNow' }), h('div', { id: 'wifiList' }))));
}
function wifiIcon(level) {
  // four arcs, the ones above the signal level dimmed
  const arcs = ['M12 19.5h.01', 'M8.5 16a5 5 0 0 1 7 0', 'M5.5 12.5a9.5 9.5 0 0 1 13 0', 'M2.5 9a14 14 0 0 1 19 0'];
  const t = document.createElement('template');
  t.innerHTML = '<svg class="i" viewBox="0 0 24 24" aria-hidden="true">' +
    arcs.map((d, i) => `<path d="${d}" style="opacity:${i < Math.max(level, 1) ? 1 : 0.25}"/>`).join('') + '</svg>';
  return t.content.firstChild;
}
function renderWifi() {
  const now = $('#wifiNow'), list = $('#wifiList');
  if (!now || !list) return;
  const st = phoneStatus();
  let nets = [];
  try { nets = JSON.parse(window.BiaPhone.wifiList()); } catch (e) {}
  const cur = nets.find(n => n.current) || (st.ssid ? { ssid: st.ssid, level: 3, saved: true } : null);
  // one row like the sidebar's: icon, name, one line under it, an action at the right
  const row = (n, sub, right, onclick) => h('div', { class: 'citem', onclick },
    h('div', { class: 'avatar sm tool' }, wifiIcon(n.level)),
    h('div', { class: 'cbody' },
      h('div', { class: 'ctop' }, h('span', { class: 'ctitle' }, n.ssid), n.secure ? ic('lock', 'mutei') : null),
      h('div', { class: 'cbot' }, h('span', { class: 'cprev' }, sub))),
    right);
  const forget = n => h('button', { class: 'btn ghost', style: 'padding:6px 12px;font-size:14px',
    onclick: e => { e.stopPropagation(); window.BiaPhone.wifiForget(n.ssid); setTimeout(renderWifi, 1500); } }, tr('FORGET'));
  set(now,
    h('div', { class: 'side-label' }, st.wifi_on ? tr('CONNECTED') : tr('WI_FI_IS_OFF')),
    cur ? row(cur, ['connected', st.ip, st.rssi ? st.rssi + ' dBm' : ''].filter(Boolean).join(' · '), forget(cur)) :
      h('div', { class: 'fempty' }, st.wifi_on ? tr('NOT_CONNECTED_TITLE') : tr('WI_FI_IS_OFF')));
  const others = nets.filter(n => !n.current && (!cur || n.ssid !== cur.ssid));
  if (!others.length) { set(list, h('div', { class: 'side-label' }, tr('NETWORKS')), h('div', { class: 'fempty' }, tr('SCANNING'))); return; }
  set(list, h('div', { class: 'side-label' }, tr('NETWORKS')), ...others.map(n => {
    const wrap = h('div');
    const pw = h('input', { class: 'input', type: 'password', placeholder: tr('PASSWORD_FOR') + n.ssid, autocomplete: 'off' });
    const note = h('span', { class: 'cprev' });
    const join = () => {
      const ok = window.BiaPhone.wifiConnect(n.ssid, pw.value || '');
      note.textContent = ok ? tr('CONNECTING_SHORT') : tr('ANDROID_DID_NOT_ACCEPT_THIS_NETWORK');
      setTimeout(renderWifi, 6000);
    };
    const form = h('div', { class: 'row', style: 'gap:8px;padding:0 12px 12px 72px' }, pw,
      h('button', { class: 'btn', onclick: join }, tr('CONNECT')));
    pw.addEventListener('keydown', e => { if (e.key === 'Enter') join(); });
    const sub = h('span', null, n.saved ? tr('SAVED') : (n.secure ? tr('SECURED') : tr('OPEN_NETWORK')), ' ', note);
    const r = row(n, sub, n.saved ? forget(n) : null, () => {
      if (n.secure && !n.saved) { if (!form.isConnected) { wrap.append(form); pw.focus(); } return; }
      join();
    });
    wrap.append(r);
    return wrap;
  }));
}

function buildMobile() {
  const code = h('input', { class: 'input', placeholder: tr('USSD_CODE_E_G_100'), autocomplete: 'off', inputmode: 'tel' });
  const out = h('div', { id: 'ussdOut', class: 'tmsg', style: 'white-space:pre-wrap' });
  const send = h('button', { class: 'btn' }, tr('SEND'));
  send.onclick = () => { if (!code.value.trim()) return; out.textContent = tr('ASKING_THE_NETWORK'); window.BiaPhone.ussd(code.value.trim()); };
  code.addEventListener('keydown', e => { if (e.key === 'Enter') send.click(); });
  window.biaPhoneUssd = (c, text, err) => { const o = $('#ussdOut'); if (o) o.textContent = err ? c + ': ' + err : text; };
  return h('section', { class: 'view' },
    phoneHead('signal', tr('MOBILE_NETWORK'), tr('SIM_CARRIER_ROAMING_USSD'),
      iconBtn('settings', tr('ANDROID_MOBILE_NETWORK_SETTINGS'), () => window.BiaPhone.settings('mobile'))),
    h('div', { class: 'page' }, h('div', { class: 'page-inner' },
      h('div', { id: 'mobileNow' }),
      h('div', { class: 'card' }, h('div', { class: 'tbody' },
        h('div', { class: 'ttitle' }, tr('USSD')),
        h('div', { class: 'muted', style: 'font-size:13px' }, tr('BALANCE_BUNDLES_AND_CARRIER_MENUS')),
        h('div', { class: 'row', style: 'gap:8px;margin-top:8px' }, code, send), out)))));
}
function renderMobile() {
  const el = $('#mobileNow');
  if (!el) return;
  const st = phoneStatus();
  const row = (k, v) => h('div', { style: 'display:flex;justify-content:space-between;gap:12px;padding:4px 0' }, h('span', { class: 'muted' }, k), h('span', null, v));
  set(el, h('div', { class: 'card' }, h('div', { class: 'tbody' },
    row(tr('SIM'), st.sim === 'ready' ? `${st.sim_operator} (${st.sim_country})` : (st.sim || 'unknown')),
    row(tr('NUMBER'), st.number || 'unknown'),
    row(tr('NETWORK'), st.network ? `${st.network} (${st.network_country})` : tr('NONE')),
    row(tr('ROAMING'), st.roaming ? tr('YES') : tr('NO')),
    row(tr('MOBILE_DATA'), st.data_enabled ? tr('ON') : tr('OFF')),
    h('div', { class: 'actions' }, h('button', { class: 'btn ghost', onclick: () => window.BiaPhone.settings('mobile') }, tr('DATA_ROAMING_CARRIER_ANDROID_SETTINGS'))))));
}

// ======================================================================
// the connected phone (bia phone connect): bia's phone line on another device
// ======================================================================
let phoneTimer = null;
function connectedPhone(tool) {
  const p = S.phone || (S.status && S.status.phone);
  if (!p || !p.here) return []; // an older bia, or bia runs on this phone itself
  return [
    h('div', { class: 'side-label' }, tr('CONNECTED_PHONE')),
    p.linked
      ? tool('phone', 'signal', p.name, p.connected ? tr('PHONE_IS_ONLINE') : tr('PHONE_OFFLINE_SINCE', { time: fmtDate(p.last_seen) }), p.connected ? null : '!')
      : tool('phone', 'signal', tr('CONNECT_A_PHONE'), tr('SMS_AND_CALLS_FOR_BIA')),
    p.linked ? tool('phonesms', 'chat', tr('PHONE_SMS'), tr('PHONE_SMS_SUB')) : null,
    p.linked ? tool('phonewifi', 'wifi', tr('WI_FI'), p.connected && p.status && p.status.wifi && p.status.wifi.ssid ? tr('CONNECTED_TO') + p.status.wifi.ssid : tr('NOT_CONNECTED')) : null,
  ];
}
function buildPhone() {
  return h('section', { class: 'view' },
    phoneHead('signal', tr('CONNECTED_PHONE'), tr('SMS_AND_CALLS_FOR_BIA')),
    h('div', { class: 'page' }, h('div', { class: 'page-inner', id: 'phoneNow' })));
}
/** One line under a page's head when the phone is away. */
function phoneAway() {
  return S.phone && S.phone.linked && !S.phone.connected ? h('p', { class: 'muted', style: 'padding:0 14px' }, tr('PHONE_AWAY_TEXT')) : null;
}
function buildPhoneWifi() {
  return h('section', { class: 'view' },
    phoneHead('wifi', tr('WI_FI'), S.phone ? S.phone.name : '', iconBtn('refresh', tr('SCAN_AGAIN'), () => loadPhoneWifi(true))),
    h('div', { class: 'page' }, h('div', { class: 'page-inner', id: 'phoneWifi', style: 'padding-left:0;padding-right:0' })));
}
let phoneWifiGen = 0;
async function loadPhoneWifi(scan) {
  const gen = ++phoneWifiGen, el = $('#phoneWifi');
  if (!el) return;
  if (!el.firstChild) set(el, h('div', { class: 'fempty' }, tr('SCANNING')));
  let w = null, err = '';
  try { w = await GET('/v1/phone/wifi' + (scan ? '?scan=1' : '')); } catch (e) { err = e.message; }
  if (gen !== phoneWifiGen || S.route !== 'phonewifi') return;
  const state = w && w.change && w.change.state;
  // while it changes networks the link breaks: keep what is shown and ask again
  if (!w && S.phoneJoining && Date.now() - S.phoneJoining < 200000) { setTimeout(() => { if (gen === phoneWifiGen) loadPhoneWifi(false); }, 3000); return; }
  if (!w) { set(el, phoneAway() || h('div', { class: 'fempty' }, err)); return; }
  const running = state === 'joining' || state === 'checking';
  if (running) setTimeout(() => { if (gen === phoneWifiGen) loadPhoneWifi(false); }, 3000); else S.phoneJoining = 0;
  renderPhoneWifi(el, w, running);
}
async function phoneWifiAsk(what, body) {
  try {
    if (what === 'switch') S.phoneJoining = Date.now();
    await POST('/v1/phone/wifi/' + what, body);
  } catch (e) { S.phoneJoining = 0; toast(e.message, true); }
  loadPhoneWifi(false);
}
function renderPhoneWifi(el, w, running) {
  const row = (n, sub, right, onclick) => h('div', { class: 'citem', onclick },
    h('div', { class: 'avatar sm tool' }, wifiIcon(n.level || 0)),
    h('div', { class: 'cbody' },
      h('div', { class: 'ctop' }, h('span', { class: 'ctitle' }, n.ssid), n.secure ? ic('lock', 'mutei') : null),
      h('div', { class: 'cbot' }, h('span', { class: 'cprev' }, sub))),
    right);
  const forget = n => h('button', { class: 'btn ghost', style: 'padding:6px 12px;font-size:14px',
    onclick: e => { e.stopPropagation(); phoneWifiAsk('forget', { ssid: n.ssid }); } }, tr('FORGET'));
  const nets = w.networks || [], c = w.change;
  const cur = nets.find(n => n.current) || (w.current ? { ssid: w.current } : null);
  const note = running ? tr('PHONE_WIFI_JOINING', { name: c.ssid }) : c && c.state === 'failed' ? tr('PHONE_WIFI_FAILED', { name: c.ssid, why: c.error }) : '';
  set(el, ...[
    note ? h('p', { style: 'padding:0 14px;color:var(--warn)', id: 'phoneWifiNote' }, note) : null,
    h('div', { class: 'side-label' }, tr('CONNECTED')),
    cur ? row(cur, [w.ip, w.rssi ? w.rssi + ' dBm' : ''].filter(Boolean).join(' · ')) : h('div', { class: 'fempty' }, tr('NOT_CONNECTED_TITLE')),
    h('div', { class: 'side-label' }, tr('NETWORKS')),
    ...nets.filter(n => !n.current).map(n => {
      const wrap = h('div');
      const pw = h('input', { class: 'input', type: 'password', placeholder: tr('PASSWORD_FOR') + n.ssid, autocomplete: 'off' });
      const join = () => phoneWifiAsk('switch', { ssid: n.ssid, password: pw.value || '' });
      const form = h('div', { class: 'row', style: 'gap:8px;padding:0 12px 12px 72px' }, pw, h('button', { class: 'btn', onclick: join }, tr('CONNECT')));
      pw.addEventListener('keydown', e => { if (e.key === 'Enter') join(); });
      wrap.append(row(n, n.saved ? tr('SAVED') : (n.secure ? tr('SECURED') : tr('OPEN_NETWORK')), n.saved ? forget(n) : null, async () => {
        if (running) return;
        if (n.secure && !n.saved) { if (!form.isConnected) { wrap.append(form); pw.focus(); } return; }
        if (await confirmBox({ title: n.ssid, body: tr('PHONE_WIFI_SAFE') }, tr('CONNECT'))) join();
      }));
      return wrap;
    }),
    h('p', { class: 'muted', style: 'padding:8px 14px' }, tr('PHONE_WIFI_SAFE')),
  ].filter(Boolean));
}
function buildPhoneSms() {
  return h('section', { class: 'view' }, phoneHead('chat', tr('PHONE_SMS'), S.phone ? S.phone.name : ''),
    h('div', { class: 'page' }, h('div', { class: 'page-inner', id: 'phoneSms', style: 'padding-left:0;padding-right:0' })));
}
async function loadPhoneSms() {
  let v;
  try { v = await GET('/v1/phone/sms'); } catch (e) { return; }
  const el = $('#phoneSms'), now = JSON.stringify([v, S.phoneChat, S.phone && S.phone.connected]);
  if (!el || el.dataset.shown === now) return;
  el.dataset.shown = now;
  const open = v.chats.find(c => c.chat === S.phoneChat);
  const pick = c => { S.phoneChat = c; loadPhoneSms(); };
  if (open) {
    set(el, h('div', { class: 'row', style: 'gap:8px;padding:0 14px 10px;align-items:center' }, h('button', { class: 'btn ghost', onclick: () => pick('') }, tr('PHONE_ALL_SMS')), h('b', null, open.chat)),
      ...open.messages.map(m => h('div', { class: 'card', style: 'margin:6px 14px;max-width:80%;width:fit-content;' + (m.dir === 'out' ? 'margin-left:auto' : '') },
        h('div', { style: 'white-space:pre-wrap;overflow-wrap:anywhere' }, m.text), h('div', { class: 'muted', style: 'font-size:12px;margin-top:4px' }, fmtDate(m.at)))));
    const page = el.parentElement; page.scrollTop = page.scrollHeight;
    return;
  }
  set(el, ...[phoneAway(), ...(v.chats.length ? v.chats.map(c => {
    const m = c.messages[c.messages.length - 1];
    return h('div', { class: 'citem', onclick: () => pick(c.chat) }, h('div', { class: 'avatar sm tool' }, ic('chat')),
      h('div', { class: 'cbody' }, h('div', { class: 'ctop' }, h('span', { class: 'ctitle' }, c.chat), h('span', { class: 'ctime' }, fmtDate(m.at))),
        h('div', { class: 'cbot' }, h('span', { class: 'cprev' }, (m.dir === 'out' ? '→ ' : '') + m.text.slice(0, 120)))));
  }) : [h('div', { class: 'fempty' }, tr('PHONE_NO_SMS'))])].filter(Boolean));
}
async function loadPhone() {
  try { gotPhone(await GET('/v1/phone')); } catch (e) { if (!S.phone) { const el = $('#phoneNow'); if (el) set(el, h('div', { class: 'fempty' }, e.message)); } }
}
function gotPhone(p) {
  S.phone = p;
  // what the page shows, not S.phone: the sidebar's poll may have brought the news first
  const el = $('#phoneNow'), now = JSON.stringify(p);
  if (!el || el.dataset.shown === now) return;
  el.dataset.shown = now;
  renderPhone();
  renderChatList();
}
async function phoneAction(what) {
  try { gotPhone(await POST('/v1/phone/' + what, {})); if (what !== 'unlink') pollQr(); } catch (e) { toast(e.message, true); }
}
function renderPhone() {
  const el = $('#phoneNow'), p = S.phone;
  if (!el || !p) return;
  const row = (k, v) => v === undefined || v === null || v === '' ? null : h('div', { style: 'display:flex;justify-content:space-between;gap:12px;padding:4px 0' }, h('span', { class: 'muted' }, k), h('span', { style: 'text-align:right' }, v));
  const pair = h('div', { class: 'card' }, h('h3', null, ic('key'), p.linked ? tr('CONNECT_ANOTHER_PHONE') : tr('CONNECT_A_PHONE')),
    h('p', null, tr('PHONE_PAIR_STEPS')),
    h('p', { class: 'muted' }, p.linked ? tr('PHONE_REPLACES', { name: p.name }) : tr('PHONE_NEEDS')),
    p.pairing_until ? h('p', null, tr('PHONE_QR_UNTIL', { time: fmtDate(p.pairing_until) })) : null,
    h('div', { class: 'actions' },
      h('button', { class: p.linked ? 'btn ghost' : 'btn', onclick: () => { if (QR.phone) QR.phone.hidden = false; phoneAction('pair'); } }, p.pairing_until ? tr('NEW_QR_CODE') : tr('SHOW_THE_QR_CODE')),
      p.pairing_until ? h('button', { class: 'btn flat', onclick: () => phoneAction('cancel') }, tr('CANCEL')) : null));
  if (!p.linked) { set(el, pair); return; }
  const st = p.status || {}, w = st.wifi || {}, m = st.mobile || {};
  const warn = [];
  if (p.connected) {
    if (st.root === false) warn.push(tr('PHONE_WARN_ROOT'));
    if (st.wifi && !w.ssid) warn.push(tr('PHONE_WARN_WIFI'));
    if (st.lock === true) warn.push(tr('PHONE_WARN_LOCK'));
    if (typeof st.battery === 'number' && st.battery <= 20 && !st.charging) warn.push(tr('PHONE_WARN_BATTERY'));
  }
  const now = h('div', { class: 'card' }, h('h3', null, ic('signal'), p.name),
    row(tr('CONNECTION'), h('span', { class: 'tag ' + (p.connected ? 'ok' : 'bad') }, p.connected ? tr('PHONE_IS_ONLINE') : tr('PHONE_IS_OFFLINE'))),
    p.connected ? row(tr('CONNECTED_SINCE'), fmtDate(p.since)) : row(tr('LAST_SEEN'), fmtDate(p.last_seen)),
    row(tr('ADDRESS'), p.ip),
    row(tr('BATTERY'), typeof st.battery === 'number' ? st.battery + '%' + (st.charging ? ', ' + tr('CHARGING') : '') : null),
    row(tr('LINKED_ON'), fmtDate(p.linked_at)),
    row('Android', [st.android, st.app ? 'bia phone connect ' + st.app : ''].filter(Boolean).join(' · ')),
    ...warn.map(t => h('p', { style: 'color:var(--warn)' }, t)));
  const wifi = st.wifi ? h('div', { class: 'card' }, h('h3', null, ic('wifi'), tr('WI_FI')),
    row(tr('NETWORK'), w.ssid || tr('NOT_CONNECTED_TITLE')),
    row(tr('SIGNAL'), w.ssid && w.level !== undefined ? w.level + ' / 4' : null),
    row(tr('ADDRESS'), w.ip)) : null;
  const mobile = st.mobile ? h('div', { class: 'card' }, h('h3', null, ic('signal'), tr('MOBILE_NETWORK')),
    row(tr('SIM'), m.sim === 'ready' ? [m.sim_operator, m.sim_country && '(' + m.sim_country.toUpperCase() + ')'].filter(Boolean).join(' ') : (m.sim || '—')),
    row(tr('NUMBER'), m.number),
    row(tr('NETWORK'), m.network || tr('NONE')),
    row(tr('SIGNAL'), typeof m.level === 'number' ? m.level + ' / 4' : null),
    row(tr('ROAMING'), m.roaming ? tr('YES') : tr('NO')),
    row(tr('MOBILE_DATA'), m.data ? tr('ON') : tr('OFF'))) : null;
  let ussd = null;
  if (p.connected && m.sim === 'ready') {
    // the page is drawn again with every news of the phone: what is typed and answered stays
    const code = h('input', { class: 'input', placeholder: tr('USSD_CODE_E_G_100'), autocomplete: 'off', inputmode: 'tel', value: S.ussdCode || '' });
    const out = h('div', { id: 'phoneUssd', style: 'white-space:pre-wrap;margin-top:8px' }, S.ussdText || '');
    const say = t => { S.ussdText = t; const o = $('#phoneUssd'); if (o) o.textContent = t; };
    const send = async () => {
      if (!code.value.trim()) return;
      say(tr('ASKING_THE_NETWORK'));
      try { const r = await POST('/v1/phone/ussd', { code: code.value.trim() }); say(r.text || ''); } catch (e) { say(e.message); }
    };
    code.addEventListener('input', () => { S.ussdCode = code.value; });
    code.addEventListener('keydown', e => { if (e.key === 'Enter') send(); });
    ussd = h('div', { class: 'card' }, h('h3', null, tr('USSD')), h('p', { class: 'muted' }, tr('BALANCE_BUNDLES_AND_CARRIER_MENUS')),
      h('div', { class: 'row', style: 'gap:8px' }, code, h('button', { class: 'btn', onclick: send }, tr('SEND'))), out);
  }
  const off = h('div', { class: 'card' }, h('h3', null, tr('UNLINK_THIS_PHONE')),
    h('p', { class: 'muted' }, tr('PHONE_UNLINK_TEXT')),
    h('div', { class: 'actions' }, h('button', { class: 'btn flat danger', onclick: async () => {
      if (await confirmBox({ title: tr('UNLINK_THIS_PHONE'), body: tr('PHONE_UNLINK_TEXT') }, tr('UNLINK'), true)) phoneAction('unlink');
    } }, tr('UNLINK'))));
  set(el, ...[now, wifi, mobile, ussd, pair, off].filter(Boolean));
}

function chatMenu(x, y, id) {
  const c = S.chats.get(id);
  menu(x, y, [
    { icon: c.muted ? 'bell' : 'bellOff', text: c.muted ? tr('UNMUTE') : tr('MUTE'), onClick: () => setMute(!c.muted) },
    c.unread ? { icon: 'checks', text: tr('MARK_AS_READ'), onClick: () => markAllRead() } : null,
  ]);
}
function setMute(on) {
  const c = S.chats.get('main');
  c.muted = on; renderChatList(); renderChatHead();
  act('mute', { on }).catch(e => toast(e.message, true));
}
function markAllRead() {
  const c = S.cache.get('main');
  const last = c && [...c.list].reverse().find(m => m.from === 'bia');
  if (last) act('read', { upto: last.id }).catch(() => {});
}

async function globalSearch(q) {
  const res = $('#searchRes'), list = $('#chatList'), tools = $('#toolList'), reco = $('#recoList');
  q = q.trim();
  if (!q) { res.hidden = true; list.hidden = false; if (tools) tools.hidden = false; renderReco(); return; }
  res.hidden = false; list.hidden = true; if (tools) tools.hidden = true; if (reco) reco.hidden = true;
  set(res, h('div', { class: 'side-label' }, tr('SEARCHING')));
  let j = { results: [] };
  try { await S.ready; j = await act('search', { q }); } catch {}
  set(res,
    h('div', { class: 'side-label' }, j.results.length ? tr('MESSAGES_FOUND', { n: j.results.length }) : tr('NO_MESSAGES_FOUND')),
    j.results.map(r => searchRow(r, q, () => jumpTo('main', r.m.id))));
}
function searchRow(r, q, onclick) {
  const text = snippet(r.m);
  const i = text.toLowerCase().indexOf(q.toLowerCase());
  const body = i < 0 ? text : [text.slice(Math.max(0, i - 30), i), h('mark', null, text.slice(i, i + q.length)), text.slice(i + q.length)];
  return h('div', { class: 'sr', onclick },
    h('div', { class: 'st' }, h('span', null, isMine(r.m) ? tr('YOU') : 'bia'), h('span', null, fmtListTime(r.m.ts))),
    h('div', { class: 'sx' }, body));
}

// ======================================================================
// chat view
// ======================================================================
function buildChat() {
  const v = h('section', { class: 'view chatbg' });
  const head = h('div', { class: 'vhead', id: 'chatHead' });
  const msgs = h('div', { class: 'msgs', id: 'msgs' }, h('div', { class: 'msgs-inner', id: 'msgsIn' }));
  msgs.addEventListener('scroll', onMsgsScroll);
  msgs.addEventListener('click', onMsgsClick);
  const jump = h('button', { class: 'jump', id: 'jumpBtn', hidden: true, onclick: jumpBottom }, ic('down'));
  v.append(head, h('div', { id: 'pinbar' }), h('div', { id: 'taskbar' }), h('div', { id: 'chatSearch' }), msgs, jump, buildComposer());
  // drag & drop files onto the chat
  let depth = 0;
  const overlay = h('div', { class: 'drop-overlay', hidden: true }, h('div', { class: 'dz' }, ic('upload'), tr('DROP_FILES_TO_SEND')));
  v.appendChild(overlay);
  v.addEventListener('dragenter', e => { if (hasFiles(e)) { e.preventDefault(); depth++; overlay.hidden = false; } });
  v.addEventListener('dragover', e => { if (hasFiles(e)) e.preventDefault(); });
  v.addEventListener('dragleave', () => { if (--depth <= 0) { depth = 0; overlay.hidden = true; } });
  v.addEventListener('drop', e => {
    if (!hasFiles(e)) return;
    e.preventDefault(); depth = 0; overlay.hidden = true;
    attachDialog([...e.dataTransfer.files]);
  });
  return v;
}
const hasFiles = e => e.dataTransfer && [...e.dataTransfer.types].includes('Files');

async function openChat(id, opts = {}) {
  id = 'main';
  const changed = S.cur !== id;
  if (changed) {
    saveComposerDraft();
    S.cur = id; S.reply = null; S.edit = null; S.selecting = false; S.sel.clear(); S.jumpUnread = 0;
    S.chatSearch = null; S.pinIdx = undefined;
  }
  showView('chat', buildChat);
  renderChatHead(); renderPinbar(); renderTaskbar(); renderChatSearch();
  if (changed) loadComposerDraft();
  renderComposerCtx();
  if (!S.cache.get(id) || S.cache.get(id).loading) {
    renderMessages();
    const c = await loadMain();
    if (S.cur !== id || !c) return;
    const sum = S.chats.get(id);
    S.unreadFrom = null;
    if (sum && sum.unread) {
      const first = c.list.find(m => m.from === 'bia' && !m.read && !m.service);
      if (first) S.unreadFrom = first.id;
    }
    renderMessages();
    if (S.unreadFrom) scrollToId(S.unreadFrom, false, 'start'); else scrollBottom();
  } else if (changed || opts.keepScroll === false) {
    renderMessages(); scrollBottom();
  }
  if (innerWidth > 760 && !('ontouchstart' in window)) $('#composerInput').focus({ preventScroll: true });
  maybeRead();
}

function renderChatHead() {
  const head = $('#chatHead');
  if (!head || !S.cur) return;
  if (S.selecting) {
    set(head, 
      iconBtn('close', tr('CANCEL'), () => setSelecting(false)),
      h('div', { class: 'tbox title' }, `${S.sel.size} selected`),
      iconBtn('copy', tr('COPY'), copySelected),
      iconBtn('trash', tr('DELETE'), () => deleteMsgs([...S.sel])));
    return;
  }
  const c = S.chats.get(S.cur) || { title: chatTitle(S.cur) };
  let sub, on = false;
  if (!S.wsOk) sub = S.linkState === 'blocked' ? tr('WAITING_FOR_YOUR_OTHER_SESSION') : S.linkState === 'replaced' ? tr('OPEN_IN_ANOTHER_TAB') : S.linkState === 'moved' ? tr('MOVED_TO_ANOTHER_ADDRESS') : tr('CONNECTING_SHORT');
  else if (S.typing.has(S.cur)) { sub = tr('TYPING'); on = true; }
  else if (S.root && S.status && /^(thinking|tool|talking|reflecting)/.test(S.status.state || '')) { sub = S.status.state.split(' ')[0] + '…'; on = true; }
  else sub = S.root && S.status && S.status.model ? tr('ONLINE', { model: S.status.model }) : 'online';
  if (S.wsOk && S.sessions > 1 && !on) sub += tr('OPEN_IN_PLACES', { sessions: S.sessions });
  set(head, 
    backBtn(),
    h('div', { class: 'avatar xs ' + (S.cur === 'main' ? '' : colorOf(S.cur)) }, S.cur === 'main' ? biaImg({ style: 'width:100%;height:100%;border-radius:50%;object-fit:cover' }) : initials(c.title)),
    h('div', { class: 'tbox' }, h('div', { class: 'title ellipsis' }, c.title), h('div', { class: 'subtitle' + (on ? tr('ON_SUFFIX') : '') }, sub)),
    iconBtn('phone', tr('CALL_BIA'), () => startCall(S.cur)),
    iconBtn('search', tr('SEARCH_IN_CHAT'), () => { S.chatSearch = S.chatSearch ? null : { q: '' }; renderChatSearch(); }),
    iconBtn('more', tr('MORE'), e => {
      const r = e.currentTarget.getBoundingClientRect();
      menu(r.right - 220, r.bottom + 4, [
        { icon: 'select', text: tr('SELECT_MESSAGES'), onClick: () => setSelecting(true) },
        { icon: c.muted ? 'bell' : 'bellOff', text: c.muted ? tr('UNMUTE') : tr('MUTE'), onClick: () => setMute(!c.muted) },
        { icon: 'download', text: tr('EXPORT_AS_TEXT'), onClick: () => exportChat(S.cur) },
      ]);
    }));
}

async function exportChat(id) {
  const all = [];
  let before = '';
  for (let i = 0; i < 100; i++) {
    const j = await hist(before ? { limit: 200, before } : { limit: 200 });
    all.unshift(...j.messages);
    if (!j.more_before || !j.messages.length) break;
    before = j.messages[0].id;
  }
  const lines = all.map(m => `[${new Date(m.ts).toLocaleString(I18N.locale())}] ${m.from}: ${m.text || ''}${(m.files || []).map(f => `\n  [${f.kind}] ${f.name}`).join('')}`);
  saveBlob(new Blob([lines.join('\n') + '\n'], { type: 'text/plain' }), `bia-${chatTitle(id)}.txt`);
}

// ---- pinned bar ----
function renderPinbar() {
  const el = $('#pinbar');
  if (!el) return;
  const c = S.chats.get(S.cur);
  const ids = (c && c.pinned) || [];
  if (!ids.length) { set(el); return; }
  if (S.pinIdx === undefined || S.pinIdx >= ids.length) S.pinIdx = ids.length - 1;
  const id = ids[S.pinIdx];
  const cache = S.cache.get(S.cur);
  const m = cache && cache.byId.get(id);
  set(el, h('div', {
    class: 'pinbar', onclick: () => {
      jumpTo(S.cur, id);
      S.pinIdx = (S.pinIdx - 1 + ids.length) % ids.length;
      renderPinbar();
    },
  },
  h('div', { class: 'pline' }),
  h('div', { class: 'grow' },
    h('div', { class: 'ptitle' }, ids.length > 1 ? tr('PINNED_MESSAGE_N', { n: S.pinIdx + 1 }) : tr('PINNED_MESSAGE')),
    h('div', { class: 'ptext' }, m ? snippet(m) : '…')),
  iconBtn('unpin', tr('UNPIN'), e => { e.stopPropagation(); act('pin', { id, on: false }); })));
  if (!m) {
    hist({ around: id, limit: 1 }).then(j => {
      const x = j.messages.find(q => q.id === id);
      if (x && $('.ptext', el)) $('.ptext', el).textContent = snippet(x);
    }).catch(() => {});
  }
}

function renderTaskbar() {
  const el = $('#taskbar');
  if (!el) return;
  if (!S.root || !S.tasks.length) { set(el); return; }
  const t = S.tasks[0];
  set(el, h('div', { class: 'taskbar' }, ic('hand'),
    h('div', { class: 'grow ellipsis' }, h('b', null, tr('BIA_NEEDS_YOU')), t.title + (S.tasks.length > 1 ? tr('MORE_COUNT', { n: S.tasks.length - 1 }) : '')),
    h('button', { class: 'btn small', onclick: () => go('task/' + t.id) }, tr('OPEN'))));
}

// ---- in-chat search ----
function renderChatSearch() {
  const el = $('#chatSearch');
  if (!el) return;
  if (!S.chatSearch) { set(el); return; }
  const inp = h('input', { class: 'input', placeholder: tr('SEARCH_IN_THIS_CHAT'), value: S.chatSearch.q });
  const res = h('div', { class: 'results search-res', hidden: true });
  const run = debounce(async () => {
    const q = inp.value.trim();
    S.chatSearch.q = q;
    if (!q) { res.hidden = true; return; }
    const j = await act('search', { q }).catch(() => ({ results: [] }));
    res.hidden = false;
    set(res, j.results.length ? j.results.map(r => searchRow(r, q, () => { res.hidden = true; jumpTo(S.cur, r.m.id); })) : h('div', { class: 'muted', style: 'padding:10px' }, tr('NOTHING_FOUND')));
  }, 250);
  inp.addEventListener('input', run);
  inp.addEventListener('keydown', e => { if (e.key === 'Escape') { S.chatSearch = null; renderChatSearch(); } });
  set(el, h('div', { class: 'chat-search' }, ic('search'), inp, iconBtn('close', tr('CLOSE'), () => { S.chatSearch = null; renderChatSearch(); })), res);
  setTimeout(() => inp.focus(), 20);
}

// ---- message list ----
function groupInfo(list, i) {
  const m = list[i], p = list[i - 1], n = list[i + 1];
  const same = (a, b) => a && b && !a.service && !b.service && a.from === b.from && Math.abs(b.ts - a.ts) < 5 * 60e3 && sameDay(a.ts, b.ts);
  return { first: !same(p, m), last: !same(m, n), newDay: !p || !sameDay(p.ts, m.ts) };
}

function renderMessages(opts = {}) {
  const box = $('#msgsIn');
  if (!box || !S.cur) return;
  const c = S.cache.get(S.cur);
  const sc = $('#msgs');
  const anchor = opts.keep ? firstVisibleRow() : null;
  const frag = document.createDocumentFragment();
  if (!c || c.loading) { set(box, h('div', { class: 'loading-more' }, tr('LOADING'))); return; }
  if (c.moreBefore) frag.appendChild(h('div', { class: 'loading-more', id: 'moreBefore' }, ' '));
  if (!c.list.length && !c.moreBefore) {
    frag.appendChild(h('div', { class: 'service', style: 'margin-top:30vh' },
      S.cur === 'main' ? tr('SAY_HI_TO_MESSAGES_FILES_VOICE', { BIA_NAME: BIA_NAME }) : tr('NO_MESSAGES_HERE_YET')));
  }
  c.list.forEach((m, i) => {
    const g = groupInfo(c.list, i);
    if (g.newDay) frag.appendChild(h('div', { class: 'daysep' }, fmtDay(m.ts)));
    if (S.unreadFrom === m.id) frag.appendChild(h('div', { class: 'service', id: 'unreadSep' }, tr('UNREAD_MESSAGES')));
    frag.appendChild(buildRow(m, g));
  });
  frag.appendChild(h('div', { id: 'tail' }));
  set(box, frag);
  renderTail();
  if (anchor) {
    const el = box.querySelector(`[data-id="${anchor.id}"]`);
    if (el) sc.scrollTop += el.getBoundingClientRect().top - anchor.top;
  }
  renderJump();
  stackDays();
}
function firstVisibleRow() {
  const sc = $('#msgs'), top = sc.getBoundingClientRect().top;
  for (const r of $$('.mrow[data-id]', sc)) {
    const b = r.getBoundingClientRect();
    if (b.bottom > top) return { id: r.dataset.id, top: b.top };
  }
  return null;
}

function appendRow(m) {
  const c = S.cache.get(S.cur);
  const box = $('#msgsIn');
  if (!box || !c) return;
  const atBottom = nearBottom();
  const i = c.list.length - 1;
  const g = groupInfo(c.list, i);
  // the previous row may lose its tail
  if (i > 0) rerenderRow(c.list[i - 1].id);
  const tail = $('#tail');
  const placeholder = box.querySelector('.service[style]');
  if (placeholder && c.list.length === 1) placeholder.remove();
  if (g.newDay) box.insertBefore(h('div', { class: 'daysep' }, fmtDay(m.ts)), tail);
  box.insertBefore(buildRow(m, g), tail);
  if (atBottom || isMine(m)) scrollBottom(true);
  else { S.jumpUnread = (S.jumpUnread || 0) + 1; renderJump(); }
  maybeRead();
  stackDays();
}

function rerenderRow(id) {
  const c = S.cache.get(S.cur);
  const old = $(`#msgsIn .mrow[data-id="${CSS.escape(id)}"]`);
  if (!c || !old) return;
  const i = c.list.findIndex(m => m.id === id);
  if (i < 0) return;
  old.replaceWith(buildRow(c.list[i], groupInfo(c.list, i)));
}

// tail: pending uploads/sends, live draft from bia, typing dots
function renderTail() {
  const tail = $('#tail');
  if (!tail) return;
  const atBottom = nearBottom();
  const kids = [];
  for (const p of S.pending.get(S.cur) || []) kids.push(buildPendingRow(p));
  const d = S.drafts.get(S.cur);
  if (d && d.text.trim()) kids.push(buildRow({ id: d.id, from: 'bia', ts: Date.now(), text: d.text }, { first: true, last: true }, true));
  else if (S.typing.has(S.cur)) kids.push(h('div', { class: 'mrow in gap last' }, h('div', { class: 'bcol' }, h('div', { class: 'bubble typing-bubble' }, h('span', { class: 'dots' }, h('i'), h('i'), h('i'))))));
  set(tail, ...kids);
  if (atBottom) scrollBottom();
}
let draftRaf = 0;
function scheduleDraft() {
  if (draftRaf) return;
  draftRaf = requestAnimationFrame(() => { draftRaf = 0; renderTail(); });
}

function nearBottom() { const s = $('#msgs'); return !s || s.scrollTop + s.clientHeight >= s.scrollHeight - 80; }
function scrollBottom(smooth) {
  const s = $('#msgs');
  if (!s) return;
  requestAnimationFrame(() => s.scrollTo({ top: s.scrollHeight, behavior: smooth ? 'smooth' : 'auto' }));
}
function scrollToId(id, flash, block = 'center') {
  const el = $(`#msgsIn .mrow[data-id="${CSS.escape(id)}"]`);
  if (!el) return false;
  el.scrollIntoView({ block, behavior: 'auto' });
  if (flash) { el.classList.remove('flash'); void el.offsetWidth; el.classList.add('flash'); }
  return true;
}

async function jumpTo(chat, id) {
  chat = 'main';
  if (S.cur !== chat || !S.route.startsWith('chat')) { go('chat/' + chat); await new Promise(r => setTimeout(r, 50)); while (S.cache.get(chat) && S.cache.get(chat).loading) await new Promise(r => setTimeout(r, 50)); }
  if (scrollToId(id, true)) return;
  const c = S.cache.get(chat);
  try {
    const j = await hist({ around: id, limit: 80 });
    c.list = j.messages; c.byId = new Map(j.messages.map(m => [m.id, m]));
    c.moreBefore = j.more_before; c.moreAfter = j.more_after;
    renderMessages();
    if (!scrollToId(id, true)) toast(tr('MESSAGE_NOT_FOUND'));
  } catch (e) { toast(e.message, true); }
}

async function jumpBottom() {
  const c = S.cache.get(S.cur);
  S.jumpUnread = 0;
  if (c && c.moreAfter) {
    const j = await hist({ limit: 60 });
    c.list = j.messages; c.byId = new Map(j.messages.map(m => [m.id, m]));
    c.moreBefore = j.more_before; c.moreAfter = false;
    renderMessages();
  }
  scrollBottom(true);
  renderJump();
}
function renderJump() {
  const b = $('#jumpBtn');
  if (!b) return;
  const c = S.cache.get(S.cur);
  const show = !nearBottom() || (c && c.moreAfter);
  b.hidden = !show;
  const old = b.querySelector('.badge'); if (old) old.remove();
  if (show && S.jumpUnread) b.appendChild(h('span', { class: 'badge' }, S.jumpUnread));
}

// Every day label is sticky in one list, so the ones scrolled past would all stay stuck on top of each
// other: a label hides once the next one reaches it (the newer day takes its place).
let daysFrame = 0;
function stackDays() {
  if (daysFrame) return;
  daysFrame = requestAnimationFrame(() => {
    daysFrame = 0;
    const seps = $$('.daysep', $('#msgsIn') || document);
    let next = null;
    for (let i = seps.length - 1; i >= 0; i--) {
      const r = seps[i].getBoundingClientRect();
      seps[i].classList.toggle('covered', !!next && next.top < r.bottom + 4);
      next = r;
    }
  });
}

async function onMsgsScroll() {
  stackDays();
  const s = $('#msgs');
  const c = S.cache.get(S.cur);
  renderJump();
  if (nearBottom()) { S.jumpUnread = 0; maybeRead(); }
  if (!c || c.loading || c.paging) return;
  if (s.scrollTop < 300 && c.moreBefore && c.list.length) {
    c.paging = true;
    try {
      const j = await hist({ before: c.list[0].id, limit: 60 });
      const fresh = j.messages.filter(m => !c.byId.has(m.id));
      c.list = fresh.concat(c.list); fresh.forEach(m => c.byId.set(m.id, m));
      c.moreBefore = j.more_before;
      c.paging = false;
      renderMessages({ keep: true });
    } catch { c.paging = false; }
  } else if (c.moreAfter && s.scrollTop + s.clientHeight > s.scrollHeight - 300) {
    c.paging = true;
    try {
      const j = await hist({ after: c.list[c.list.length - 1].id, limit: 60 });
      const fresh = j.messages.filter(m => !c.byId.has(m.id));
      c.list = c.list.concat(fresh); fresh.forEach(m => c.byId.set(m.id, m));
      c.moreAfter = j.more_after;
      c.paging = false;
      renderMessages({ keep: true });
    } catch { c.paging = false; }
  }
}

const maybeRead = debounce(() => {
  if (!S.cur || document.hidden || !S.route.startsWith('chat') || !nearBottom()) return;
  const sum = S.chats.get(S.cur);
  const c = S.cache.get(S.cur);
  if (!sum || !sum.unread || !c || c.moreAfter) return;
  const last = [...c.list].reverse().find(m => m.from === 'bia');
  sum.unread = 0;
  renderChatList(); updateTitle();
  if (last) act('read', { upto: last.id }).catch(() => {});
}, 300);

// ---- one message row ----
function buildRow(m, g, isDraft) {
  if (m.service) return h('div', { class: 'service', 'data-id': m.id }, m.text);
  const mine = isMine(m);
  const row = h('div', { class: `mrow ${mine ? 'out' : 'in'}${g.first ? ' gap' : ''}${g.last ? ' last' : ''}${S.sel.has(m.id) ? ' selected' : ''}${isDraft ? ' draft' : ''}`, 'data-id': m.id });
  const bubble = h('div', { class: 'bubble' });
  const col = h('div', { class: 'bcol' }, bubble);
  row.append(h('div', { class: 'selbox' }), col);

  if (m.fwd) bubble.appendChild(h('div', { class: 'fwd' }, tr('FORWARDED_FROM'), h('b', null, m.fwd.from === 'bia' ? 'bia' : m.fwd.from)));
  if (m.reply_to) bubble.appendChild(buildQuote(m.reply_to));

  const files = m.files || [];
  const media = files.map((f, i) => ({ f, i })).filter(x => x.f.kind === 'photo' || x.f.kind === 'video');
  const others = files.map((f, i) => ({ f, i })).filter(x => x.f.kind !== 'photo' && x.f.kind !== 'video');
  const hasText = m.text && m.text.trim();
  if (media.length) {
    const al = h('div', { class: `album n${Math.min(media.length, 10)}${!hasText && !others.length ? ' only' : ''}` });
    if (m.fwd || m.reply_to) al.style.marginTop = '2px';
    for (const { f, i } of media) al.appendChild(buildMedia(m, f, i, media));
    bubble.appendChild(al);
  }
  for (const { f, i } of others) bubble.appendChild(f.kind === 'voice' ? buildVoice(m, f, i) : buildDoc(m, f, i));
  if (m.poll) bubble.appendChild(buildPoll(m));

  const meta = buildMeta(m, isDraft);
  if (hasText) {
    const big = isEmojiOnly(m.text) && !files.length && !m.reply_to && !m.fwd;
    const t = h('div', { class: 'text md' + (big ? ' big' : ''), html: md(m.text) });
    if (big) { bubble.classList.add('bare'); }
    const lastBlock = t.lastElementChild;
    (lastBlock && lastBlock.tagName === 'P' ? lastBlock : t).appendChild(meta);
    bubble.appendChild(t);
  } else if (media.length && !others.length && !m.poll) {
    meta.classList.add('over');
    bubble.querySelector('.album').appendChild(meta);
    bubble.style.padding = '6px 10px';
  } else {
    bubble.appendChild(meta);
    bubble.appendChild(h('div', { style: 'clear:both' }));
  }
  if (m.reactions && Object.keys(m.reactions).length) bubble.appendChild(buildReacts(m));
  if (m.buttons && m.buttons.length) col.appendChild(buildButtons(m));

  if (!isDraft) {
    row.addEventListener('contextmenu', e => { if (S.selecting) return; e.preventDefault(); msgMenu(e, m); });
    onLongPress(bubble, e => { if (!S.selecting) msgMenu(e, m); });
    row.addEventListener('dblclick', e => { if (!S.selecting && !e.target.closest('a,button,.media,.doc,.voice,.poll')) setReply(m); });
    row.addEventListener('click', e => {
      if (!S.selecting) return;
      e.preventDefault(); e.stopPropagation();
      toggleSel(m.id);
    }, true);
  }
  return row;
}

function buildMeta(m, isDraft) {
  const mine = isMine(m);
  return h('span', { class: 'meta' },
    m.pinned ? ic('pin', 'pin') : null,
    m.edited ? h('span', { class: 'edited' }, tr('EDITED')) : null,
    isDraft ? 'typing' : fmtTime(m.ts),
    mine && !isDraft ? ic(m.read ? 'checks' : 'check') : null);
}

function buildQuote(id) {
  const c = S.cache.get(S.cur);
  const o = c && c.byId.get(id);
  const q = h('div', { class: 'quote', onclick: (e) => { e.stopPropagation(); jumpTo(S.cur, id); } },
    h('div', { class: 'grow' },
      h('div', { class: 'qname' }, o ? (isMine(o) ? tr('YOU') : 'bia') : tr('MESSAGE')),
      h('div', { class: 'qtext' }, o ? snippet(o) || tr('MESSAGE') : tr('ORIGINAL_MESSAGE'))));
  return q;
}

// A file of the chat as a blob URL: pulled over the link once (ours are here already).
function attSrc(f, onProg) { return S.link.url(f, onProg); }
function downloadAtt(f) { attSrc(f).then(u => download(u, f.name)).catch(e => toast(e.message, true)); }
const isMarkdown = name => /\.(md|markdown|mdown|mkd)$/i.test(name || '');
const viewKind = f => isMarkdown(f.name) || f.mime.startsWith('text/') || f.mime.includes('json') ? 'text' : f.mime === 'application/pdf' ? 'pdf' : f.kind;

// A file still on its way (ours being pulled by bia, or bia's not arrived) or lost.
function fileState(f, mine) {
  const pct = mine ? (S.upProg.get(f.fid) || 0) : 0;
  const R = 21, C = 2 * Math.PI * R;
  const icon = h('div', { class: 'dicon', html: f.err ? '' : `<svg class="ring" viewBox="0 0 48 48"><circle cx="24" cy="24" r="${R}" stroke-dasharray="${C}" stroke-dashoffset="${C * (1 - pct)}"/></svg>` });
  icon.prepend(ic(f.err ? 'close' : mine ? 'upload' : 'download'));
  return h('div', { class: 'doc' }, icon,
    h('div', { class: 'grow' }, h('div', { class: 'dname' }, f.name),
      h('div', { class: 'dsize' }, f.err ? tr('NOT_RECEIVED') + f.err : mine ? `${Math.round(pct * 100)}% of ${fmtBytes(f.size)}` : tr('ON_ITS_WAY'))));
}

function buildMedia(m, f, i, all) {
  const box = h('div', { class: 'media', onclick: (e) => { e.stopPropagation(); if (!S.selecting && !f.pending) openViewer(all.map(x => ({ get: () => attSrc(x.f), name: x.f.name, kind: x.f.kind })), all.findIndex(x => x.i === i)); } });
  const mine = isMine(m);
  if (f.err || (f.pending && !mine) || !f.fid) { box.appendChild(fileState(f, mine)); return box; }
  if (f.kind === 'photo') {
    const img = h('img', { alt: f.name, decoding: 'async' });
    img.addEventListener('load', () => { if (nearBottomish()) scrollBottom(); }, { once: true });
    attSrc(f).then(u => { img.src = u; }).catch(() => {});
    box.appendChild(img);
  } else if (f.size < (24 << 20)) {
    const v = h('video', { preload: 'metadata', muted: true, playsinline: true });
    const dur = h('span', { class: 'dur' }, tr('VIDEO_SHORT'));
    v.addEventListener('loadedmetadata', () => { dur.textContent = fmtDur(v.duration); });
    attSrc(f).then(u => { v.src = u + '#t=0.1'; }).catch(() => {});
    box.append(v, h('div', { class: 'play' }, ic('play')), dur);
  } else {
    // a big video is pulled only when opened
    box.append(h('div', { class: 'vtile' }), h('div', { class: 'play' }, ic('play')), h('span', { class: 'dur' }, fmtBytes(f.size)));
  }
  if (f.pending && mine) box.appendChild(h('span', { class: 'dur', style: 'top:auto;bottom:6px' }, `${Math.round((S.upProg.get(f.fid) || 0) * 100)}%`));
  return box;
}
function nearBottomish() { const s = $('#msgs'); return s && s.scrollTop + s.clientHeight >= s.scrollHeight - 400; }

function fileIcon(name, kind) {
  const ext = (name.split('.').pop() || '').toLowerCase();
  if (kind === 'audio') return 'audio';
  if (['zip', 'tar', 'gz', 'tgz', 'xz', 'bz2', '7z', 'rar', 'zst'].includes(ext)) return 'archive';
  if (['rs', 'js', 'py', 'sh', 'c', 'h', 'go', 'ts', 'json', 'toml', 'yaml', 'yml', 'html', 'css'].includes(ext)) return 'code';
  return 'file';
}

function buildDoc(m, f, i) {
  if (f.pending || f.err || !f.fid) return fileState(f, isMine(m));
  if (f.kind === 'audio') return buildAudio(m, f, i);
  return h('div', { class: 'doc', onclick: (e) => { e.stopPropagation(); if (!S.selecting) openFileAtt(m, f, i); } },
    h('div', { class: 'dicon' }, ic(fileIcon(f.name, f.kind))),
    h('div', { class: 'grow' }, h('div', { class: 'dname' }, f.name), h('div', { class: 'dsize' }, fmtBytes(f.size) + ' · ' + (f.name.split('.').pop() || '').toUpperCase())));
}
function openFileAtt(m, f, i) {
  const viewable = /^(application\/pdf|text\/|image\/|video\/|audio\/|application\/json)/.test(f.mime) || isMarkdown(f.name);
  if (viewable) openViewer([{ get: () => attSrc(f), name: f.name, kind: viewKind(f) }], 0);
  else downloadAtt(f);
}

function buildAudio(m, f, i) {
  const audio = new Audio();
  audio.preload = 'none';
  const btn = h('button', { class: 'dicon', style: 'border:0;cursor:pointer' }, ic('play'));
  const sub = h('div', { class: 'dsize' }, fmtBytes(f.size));
  btn.onclick = (e) => {
    e.stopPropagation();
    if (!audio.src) { attSrc(f).then(u => { audio.src = u; stopOtherAudio(audio); audio.play(); }).catch(er => toast(er.message, true)); return; }
    if (audio.paused) { stopOtherAudio(audio); audio.play(); } else audio.pause();
  };
  audio.onplay = () => set(btn, ic('pause'));
  audio.onpause = audio.onended = () => set(btn, ic('play'));
  audio.ontimeupdate = () => { sub.textContent = `${fmtDur(audio.currentTime)} / ${fmtDur(audio.duration)}`; };
  return h('div', { class: 'doc' }, btn,
    h('div', { class: 'grow' }, h('div', { class: 'dname' }, f.name), sub),
    iconBtn('download', tr('DOWNLOAD'), (e) => { e.stopPropagation(); downloadAtt(f); }));
}
let playingAudio = null;
function stopOtherAudio(a) { if (playingAudio && playingAudio !== a) playingAudio.pause(); playingAudio = a; }

function buildVoice(m, f, i) {
  if (f.err || !f.fid || (f.pending && !isMine(m))) return fileState(f, isMine(m));
  const audio = new Audio();
  audio.preload = 'metadata';
  attSrc(f).then(u => { audio.src = u; }).catch(() => {});
  let seed = 0; for (const c of m.id) seed = (seed * 33 + c.charCodeAt(0)) >>> 0;
  const bars = [];
  for (let k = 0; k < 36; k++) { seed = (seed * 1103515245 + 12345) >>> 0; bars.push(h('i', { style: `height:${25 + (seed % 75)}%` })); }
  const wave = h('div', { class: 'wave' }, bars);
  const time = h('span', { class: 'vtime' }, '0:00');
  const btn = h('button', { class: 'vplay' }, ic('play'));
  btn.onclick = (e) => { e.stopPropagation(); if (audio.paused) { stopOtherAudio(audio); audio.play(); } else audio.pause(); };
  audio.onloadedmetadata = () => { if (isFinite(audio.duration)) time.textContent = fmtDur(audio.duration); };
  audio.onplay = () => set(btn, ic('pause'));
  audio.onpause = () => set(btn, ic('play'));
  audio.onended = () => { set(btn, ic('play')); bars.forEach(b => b.classList.remove('p')); };
  audio.ontimeupdate = () => {
    const p = audio.duration ? audio.currentTime / audio.duration : 0;
    bars.forEach((b, k) => b.classList.toggle('p', k / bars.length < p));
    time.textContent = fmtDur(audio.currentTime);
  };
  wave.onclick = (e) => {
    e.stopPropagation();
    const r = wave.getBoundingClientRect();
    if (audio.duration) audio.currentTime = ((e.clientX - r.left) / r.width) * audio.duration;
    if (audio.paused) { stopOtherAudio(audio); audio.play(); }
  };
  const row = h('div', { class: 'voice' }, btn, h('div', { class: 'grow' }, wave, time));
  // transcript of a voice message (theirs: speech to text; bia's: what it said)
  return f.transcript ? h('div', { class: 'voicebox' }, row, h('div', { class: 'vtext' }, f.transcript)) : row;
}

function buildPoll(m) {
  const p = m.poll;
  const me = S.me.identity;
  const total = p.options.reduce((a, o) => a + o.voters.length, 0);
  const voted = p.options.some(o => o.voters.includes(me));
  const showRes = voted || p.closed;
  const picks = new Set();
  const box = h('div', { class: 'poll' + (p.multi ? ' multi' : '') + (showRes ? ' voted' : '') });
  box.appendChild(h('div', { class: 'pq' }, p.question));
  box.appendChild(h('div', { class: 'pkind' }, p.closed ? tr('FINAL_RESULTS') : p.multi ? tr('POLL_MULTIPLE_ANSWERS') : tr('POLL')));
  const voteBtn = h('button', { class: 'btn small pvote', hidden: true, onclick: (e) => { e.stopPropagation(); act('vote', { id: m.id, options: [...picks] }).catch(er => toast(er.message, true)); } }, tr('VOTE'));
  p.options.forEach((o, i) => {
    const pct = total ? Math.round((o.voters.length / total) * 100) : 0;
    const mineOpt = o.voters.includes(me);
    const opt = h('div', { class: 'opt' + (mineOpt ? ' picked' : '') },
      showRes ? h('span', { class: 'pct' }, pct + '%') : h('span', { class: 'radio' }),
      h('div', null, o.text, showRes && mineOpt ? ' ✓' : ''),
      showRes ? h('div', { class: 'bar', style: `width:${Math.max(2, pct)}%` }) : null);
    if (!showRes) opt.onclick = (e) => {
      e.stopPropagation();
      if (!p.multi) { act('vote', { id: m.id, options: [i] }).catch(er => toast(er.message, true)); return; }
      if (picks.has(i)) picks.delete(i); else picks.add(i);
      opt.classList.toggle('picked', picks.has(i));
      voteBtn.hidden = !picks.size;
    };
    box.appendChild(opt);
  });
  if (p.multi && !showRes) box.appendChild(voteBtn);
  box.appendChild(h('div', { class: 'pfoot' }, total === 1 ? tr('ONE_VOTE') : `${total} votes`));
  return box;
}

function buildReacts(m) {
  const me = S.me.identity;
  return h('div', { class: 'reacts' }, Object.entries(m.reactions).map(([e, who]) =>
    h('button', {
      class: 'react' + (who.includes(me) ? ' mine' : ''), title: who.join(', '),
      onclick: (ev) => { ev.stopPropagation(); act('react', { id: m.id, emoji: e, on: !who.includes(me) }).catch(er => toast(er.message, true)); },
    }, e, who.length > 1 ? h('span', { class: 'n' }, who.length) : h('span', { class: 'who' }, initials(who[0])))));
}

function buildButtons(m) {
  return h('div', { class: 'kb' }, m.buttons.map((row, r) => h('div', { class: 'kbrow' }, row.map((b, c) =>
    h('button', {
      title: b.url || b.text,
      onclick: async (e) => {
        e.stopPropagation();
        if (b.url) {
          if (b.url.startsWith('/') || await confirmBox({ title: tr('OPEN_LINK'), body: b.url }, tr('OPEN'))) window.open(b.url, '_blank', 'noopener');
          return;
        }
        e.currentTarget.classList.add('pressed');
        try { await act('button', { id: m.id, row: r, col: c }); toast(S.wsOk ? tr('SENT', { text: b.text }) : `${b.text}: goes when connected`); }
        catch (er) { toast(er.message, true); }
      },
    }, b.url ? [b.text, ' ↗'] : b.text)))));
}

function buildPendingRow(p) {
  const bubble = h('div', { class: 'bubble' });
  if (p.reply_to) bubble.appendChild(buildQuote(p.reply_to));
  for (const f of p.files || []) {
    // hashing here first, then bia pulls it (the real message shows that part)
    const pct = p.progress && p.progress[f.name] !== undefined ? p.progress[f.name] : 0;
    const R = 21, C = 2 * Math.PI * R;
    const icon = h('div', { class: 'dicon', html: `<svg class="ring" viewBox="0 0 48 48"><circle cx="24" cy="24" r="${R}" stroke-dasharray="${C}" stroke-dashoffset="${C * (1 - pct)}"/></svg>` });
    icon.prepend(ic(p.error ? 'close' : 'upload'));
    bubble.appendChild(h('div', { class: 'doc' }, icon,
      h('div', { class: 'grow' }, h('div', { class: 'dname' }, f.name), h('div', { class: 'dsize' }, p.error ? 'failed' : pct < 1 && p.progress[f.name] !== undefined ? tr('PREPARING', { n: Math.round(pct * 100) }) : `${fmtBytes(f.size)} · waiting to go`))));
  }
  const meta = h('span', { class: 'meta' }, fmtTime(p.ts), p.error ? h('span', { style: 'color:var(--err)' }, '!') : ic('clock'));
  if (p.text) { const t = h('div', { class: 'text md', html: md(p.text) }); t.appendChild(meta); bubble.appendChild(t); }
  else { bubble.append(meta, h('div', { style: 'clear:both' })); }
  const row = h('div', { class: 'mrow out gap last pending' }, h('div', { class: 'selbox' }), h('div', { class: 'bcol' }, bubble));
  if (p.error) {
    row.title = p.error;
    row.onclick = async () => {
      if (await confirmBox({ title: tr('NOT_SENT'), body: p.error }, tr('DISCARD'), true)) {
        const list = S.pending.get(p.chat) || [];
        list.splice(list.indexOf(p), 1);
        renderTail();
      }
    };
  }
  return row;
}

function isEmojiOnly(s) {
  const t = s.trim();
  if (!t || t.length > 24) return false;
  if (!/^(?:\p{Extended_Pictographic}|\p{Emoji_Component}|‍|️|\s)+$/u.test(t)) return false;
  if (/^[\d#*\s]+$/.test(t)) return false;
  const n = [...new Intl.Segmenter(undefined, { granularity: 'grapheme' }).segment(t.replace(/\s/g, ''))].length;
  return n <= 3;
}

function onMsgsClick(e) {
  const sp = e.target.closest('.spoiler');
  if (sp) { sp.classList.add('shown'); return; }
  const lang = e.target.closest('pre .lang');
  if (lang) { e.stopPropagation(); copyText(lang.parentElement.querySelector('code').textContent, tr('CODE')); return; }
  const pl = e.target.closest('a.plink');
  if (pl) { e.preventDefault(); openPathInFiles(pl.dataset.path); }
}
function openPathInFiles(p) {
  const dir = p.endsWith('/') ? p : p.replace(/\/[^/]*$/, '') || '/';
  S.filesFocus = p.endsWith('/') ? null : p.split('/').pop();
  go('files=' + dir);
}

// ---- markdown (web/md.js) ----
const md = src => BiaMd.md(src, { paths: S.root });

// ---- context menu / actions ----
function msgMenu(e, m) {
  e.preventDefault();
  const mine = isMine(m);
  const mineOn = em => ((m.reactions || {})[em] || []).includes(S.me.identity);
  const reacts = h('div', { class: 'react-row' }, BIA_REACTIONS.slice(0, 7).map(em =>
    h('button', { onclick: () => { closeMenu(); act('react', { id: m.id, emoji: em, on: !mineOn(em) }).catch(er => toast(er.message, true)); } }, em)),
  h('button', { title: tr('MORE'), onclick: (ev) => { const r = ev.currentTarget.getBoundingClientRect(); closeMenu(); emojiPopup(r.left, r.top, em => act('react', { id: m.id, emoji: em, on: !mineOn(em) })); } }, '＋'));
  const files = m.files || [];
  const sel = String(window.getSelection() || '');
  menu(e.clientX, e.clientY, [
    { icon: 'reply', text: tr('REPLY'), onClick: () => setReply(m) },
    mine && (m.text || files.length) && !m.poll ? { icon: 'edit', text: tr('EDIT'), onClick: () => setEdit(m) } : null,
    m.text ? { icon: 'copy', text: sel ? tr('COPY_SELECTED_TEXT') : tr('COPY_TEXT'), onClick: () => copyText(sel || m.text) } : null,
    { icon: m.pinned ? 'unpin' : 'pin', text: m.pinned ? tr('UNPIN') : tr('PIN'), onClick: () => act('pin', { id: m.id, on: !m.pinned }) },
    files.some(f => f.fid && !f.pending) ? { icon: 'download', text: files.length > 1 ? tr('DOWNLOAD_ALL', { n: files.length }) : tr('DOWNLOAD'), onClick: () => files.filter(f => f.fid && !f.pending).forEach((f, i) => setTimeout(() => downloadAtt(f), i * 400)) } : null,
    S.root && files.length ? { icon: 'folder', text: tr('SHOW_IN_FILES'), onClick: () => openPathInFiles(files[0].path.startsWith('/') ? files[0].path : (S.me.files + '/' + files[0].path)) } : null,
    m.poll && m.poll.options.some(o => o.voters.includes(S.me.identity)) && !m.poll.closed ? { icon: 'poll', text: tr('RETRACT_VOTE'), onClick: () => act('vote', { id: m.id, options: [] }) } : null,
    { icon: 'select', text: tr('SELECT'), onClick: () => { setSelecting(true); toggleSel(m.id); } },
    S.root ? { icon: 'info', text: tr('COPY_MESSAGE_ID'), onClick: () => copyText(m.id, tr('ID')) } : null,
    '-',
    { icon: 'trash', text: tr('DELETE'), danger: true, onClick: () => deleteMsgs([m.id]) },
  ], reacts);
}

function setSelecting(on) {
  S.selecting = on;
  if (!on) S.sel.clear();
  $('#msgs').classList.toggle('selecting', on);
  $$('#msgsIn .mrow.selected').forEach(r => r.classList.remove('selected'));
  renderChatHead();
}
function toggleSel(id) {
  if (S.sel.has(id)) S.sel.delete(id); else S.sel.add(id);
  const r = $(`#msgsIn .mrow[data-id="${CSS.escape(id)}"]`);
  if (r) r.classList.toggle('selected', S.sel.has(id));
  if (!S.sel.size) setSelecting(false); else renderChatHead();
}
function copySelected() {
  const c = S.cache.get(S.cur);
  const txt = c.list.filter(m => S.sel.has(m.id)).map(m => `${isMine(m) ? tr('YOU') : 'bia'}, [${new Date(m.ts).toLocaleString(I18N.locale())}]\n${m.text || ''}`).join('\n\n');
  copyText(txt, tr('MESSAGES'));
  setSelecting(false);
}
async function deleteMsgs(ids) {
  if (!ids.length) return;
  const ok = await confirmBox({ title: ids.length > 1 ? tr('DELETE_MESSAGES', { n: ids.length }) : tr('DELETE_MESSAGE'), body: tr('THEY_ARE_REMOVED_FOR_EVERYONE_AND') }, tr('DELETE'), true);
  if (!ok) return;
  try { setSelecting(false); await act('delete', { ids }); }
  catch (e) { toast(e.message, true); }
}
// ---- emoji popup (reactions) ----
function emojiPopup(x, y, onPick) {
  const grid = h('div', { class: 'egrid', style: 'height:260px;overflow:auto' });
  for (const cat of BIA_EMOJI) {
    grid.appendChild(h('div', { class: 'elabel' }, cat.name));
    for (const e of cat.list) grid.appendChild(h('button', { onclick: () => { closeMenu(); onPick(e); } }, e));
  }
  const m = menu(x, y, [], h('div', { class: 'emoji-panel', style: 'position:static;width:320px;height:auto;box-shadow:none;border:0' }, grid));
  m.style.padding = '0';
}

// ======================================================================
// composer
// ======================================================================
function buildComposer() {
  const ta = h('textarea', { id: 'composerInput', rows: 1, placeholder: tr('MESSAGE'), autocomplete: 'off' });
  const send = h('button', { class: 'sendbtn', id: 'sendBtn', title: tr('SEND') }, ic('send'));
  const emoBtn = iconBtn('smile', tr('EMOJI'), () => toggleEmojiPanel());
  const attBtn = iconBtn('attach', tr('ATTACH'), (e) => {
    const r = e.currentTarget.getBoundingClientRect();
    menu(r.left - 150, r.top - 110, [
      { icon: 'image', text: tr('PHOTO_OR_VIDEO'), onClick: () => pickFiles('image/*,video/*') },
      { icon: 'file', text: tr('FILE'), onClick: () => pickFiles('') },
      S.root ? { icon: 'folder', text: tr('FROM_MACHINE'), onClick: () => go('files') } : null,
    ]);
  });
  ta.addEventListener('input', () => { autoGrow(ta); updateSendBtn(); saveComposerDraftSoon(); });
  ta.addEventListener('keydown', composerKey);
  ta.addEventListener('paste', e => {
    const files = [...(e.clipboardData && e.clipboardData.files) || []];
    if (files.length) { e.preventDefault(); attachDialog(files); }
  });
  send.addEventListener('click', onSendBtn);
  const wrap = h('div', { class: 'composer-wrap', id: 'composerWrap' },
    h('div', { class: 'composer-inner' },
      h('div', { class: 'composer', id: 'composer' },
        h('div', { id: 'composerCtx' }),
        h('div', { class: 'crow', id: 'composerRow' }, emoBtn, ta, attBtn)),
      send));
  return wrap;
}
function autoGrow(ta) { ta.style.height = 'auto'; ta.style.height = Math.min(ta.scrollHeight, innerHeight * 0.4) + 'px'; }

function updateSendBtn() {
  const b = $('#sendBtn'), ta = $('#composerInput');
  if (!b || !ta) return;
  if (S.rec) { b.className = 'sendbtn'; set(b, ic('send')); b.title = tr('SEND_VOICE_MESSAGE'); return; }
  const has = ta.value.trim() || S.edit;
  if (has) { b.className = 'sendbtn'; set(b, ic(S.edit ? 'check' : 'send')); b.title = S.edit ? tr('SAVE') : tr('SEND'); }
  else { b.className = 'sendbtn'; set(b, ic('mic')); b.title = tr('RECORD_VOICE_MESSAGE'); }
}
function onSendBtn() {
  const ta = $('#composerInput');
  if (S.rec) { stopRecording(true); return; }
  if (ta.value.trim() || S.edit) { sendText(); return; }
  startRecording();
}

function composerKey(e) {
  const ta = e.target;
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing && (S.prefs.enterSends || e.ctrlKey || e.metaKey)) {
    e.preventDefault(); sendText(); return;
  }
  if (e.key === 'Escape') {
    if (S.edit || S.reply) { e.preventDefault(); cancelCtx(); return; }
    if (S.selecting) { setSelecting(false); return; }
  }
  if (e.key === 'ArrowUp' && !ta.value && !S.edit) {
    const c = S.cache.get(S.cur);
    const last = c && [...c.list].reverse().find(m => isMine(m) && m.text && !m.poll);
    if (last) { e.preventDefault(); setEdit(last); }
    return;
  }
  const mod = e.ctrlKey || e.metaKey;
  if (!mod) return;
  const wraps = { b: '**', i: '_', u: '__' };
  const k = e.key.toLowerCase();
  let w = !e.shiftKey ? wraps[k] : ({ x: '~~', m: '`', p: '||' })[k];
  if (!w) return;
  e.preventDefault();
  const s = ta.selectionStart, en = ta.selectionEnd;
  const sel = ta.value.slice(s, en);
  ta.setRangeText(w + sel + w, s, en, 'end');
  if (!sel) ta.setSelectionRange(s + w.length, s + w.length);
  ta.dispatchEvent(new Event('input'));
}

function renderComposerCtx() {
  const el = $('#composerCtx');
  if (!el) return;
  const c = S.cache.get(S.cur);
  if (S.edit) {
    set(el, h('div', { class: 'ctx' }, ic('edit'), h('div', { class: 'cline' }),
      h('div', { class: 'grow' }, h('div', { class: 'ctitle' }, tr('EDIT_MESSAGE')), h('div', { class: 'ctext' }, snippet(S.edit))),
      iconBtn('close', tr('CANCEL'), cancelCtx)));
  } else if (S.reply) {
    const o = (c && c.byId.get(S.reply)) || {};
    set(el, h('div', { class: 'ctx' }, ic('reply'), h('div', { class: 'cline' }),
      h('div', { class: 'grow', style: 'cursor:pointer', onclick: () => jumpTo(S.cur, S.reply) },
        h('div', { class: 'ctitle' }, tr('REPLY_TO') + (isMine(o) ? tr('YOURSELF') : 'bia')), h('div', { class: 'ctext' }, snippet(o))),
      iconBtn('close', tr('CANCEL'), cancelCtx)));
  } else set(el);
}
function setReply(m) { S.edit = null; S.reply = m.id; renderComposerCtx(); updateSendBtn(); $('#composerInput').focus(); }
function setEdit(m) {
  S.reply = null; S.edit = m;
  const ta = $('#composerInput');
  ta.value = m.text || '';
  autoGrow(ta); renderComposerCtx(); updateSendBtn(); ta.focus();
  ta.setSelectionRange(ta.value.length, ta.value.length);
}
function cancelCtx() {
  if (S.edit) { $('#composerInput').value = ''; autoGrow($('#composerInput')); }
  S.edit = null; S.reply = null; renderComposerCtx(); updateSendBtn();
}

const draftKey = id => `bia.draft.${S.me && S.me.identity}.${id}`;
function saveComposerDraft() {
  const ta = $('#composerInput');
  if (!ta || !S.cur || S.edit) return;
  if (ta.value.trim()) localStorage.setItem(draftKey(S.cur), ta.value); else localStorage.removeItem(draftKey(S.cur));
}
const saveComposerDraftSoon = debounce(saveComposerDraft, 400);
function loadComposerDraft() {
  const ta = $('#composerInput');
  if (!ta) return;
  ta.value = localStorage.getItem(draftKey(S.cur)) || '';
  autoGrow(ta); updateSendBtn();
}

async function sendText() {
  const ta = $('#composerInput');
  const text = ta.value;
  if (S.edit) {
    const m = S.edit;
    if (text === m.text) { cancelCtx(); return; }
    try { cancelCtx(); await act('edit', { id: m.id, text }); }
    catch (e) { toast(e.message, true); }
    return;
  }
  if (!text.trim()) return;
  ta.value = ''; autoGrow(ta); localStorage.removeItem(draftKey(S.cur));
  const reply = S.reply; S.reply = null; renderComposerCtx(); updateSendBtn();
  await sendMessage({ text, files: [], reply_to: reply });
}

// optimistic send: the message has our own id, so its bubble becomes the real one when bia
// stores it; files are hashed here, then bia pulls them over the link. While the link is
// down it waits in the outbox (also across a reload).
async function sendMessage({ text, files, reply_to, kind }) {
  const chat = 'main';
  const id = 'w' + [...crypto.getRandomValues(new Uint8Array(8))].map(x => x.toString(16).padStart(2, '0')).join('');
  const p = { id, chat, text: text || '', files: files.map(f => ({ name: f.name, size: f.size })), progress: {}, reply_to, ts: Date.now() };
  if (!S.pending.has(chat)) S.pending.set(chat, []);
  S.pending.get(chat).push(p);
  renderTail(); scrollBottom(true);
  try {
    await S.link.send({
      id, text: text || '', reply_to: reply_to || '', kind: kind || '', files,
      onHash: (f, done, total) => { p.progress[f.name] = total ? done / total : 1; if (S.cur === chat) scheduleDraft(); },
    });
    const list = S.pending.get(chat) || [];
    const i = list.indexOf(p);
    if (i >= 0) list.splice(i, 1);
    if (S.cur === chat) renderTail();
  } catch (e) {
    p.error = e.message || String(e);
    if (S.cur === chat) renderTail();
    toast(tr('NOT_SENT_WHY', { why: p.error }), true);
  }
}

function pickFiles(accept) {
  const inp = h('input', { type: 'file', multiple: true, accept, style: 'display:none' });
  inp.onchange = () => { attachDialog([...inp.files]); inp.remove(); };
  document.body.appendChild(inp);
  inp.click();
}

function attachDialog(files) {
  files = files.filter(f => f && (f.size || f.type));
  if (!files.length) return;
  const visual = files.every(f => /^(image|video)\//.test(f.type));
  const cap = h('textarea', { class: 'input', rows: 2, placeholder: tr('ADD_A_CAPTION') });
  cap.value = $('#composerInput') ? $('#composerInput').value : '';
  const urls = [];
  const list = visual
    ? h('div', { class: 'attach-grid' }, files.map(f => { const u = URL.createObjectURL(f); urls.push(u); return f.type.startsWith('video/') ? h('video', { src: u, muted: true }) : h('img', { src: u }); }))
    : h('div', { class: 'attach-list' }, files.map(f => {
      let thumb;
      if (f.type.startsWith('image/')) { const u = URL.createObjectURL(f); urls.push(u); thumb = h('img', { class: 'thumb', src: u }); }
      else thumb = h('div', { class: 'thumb' }, ic('file'));
      return h('div', { class: 'attach-item' }, thumb, h('div', { class: 'grow' }, h('div', { class: 'ellipsis' }, f.name), h('div', { class: 'muted' }, fmtBytes(f.size))));
    }));
  const title = visual ? (files.length > 1 ? `Send ${files.length} ${files.every(f => f.type.startsWith('image/')) ? 'photos' : 'media'}` : (files[0].type.startsWith('image/') ? tr('SEND_PHOTO') : tr('SEND_VIDEO'))) : (files.length > 1 ? tr('SEND_FILES', { n: files.length }) : tr('SEND_FILE'));
  modal({
    title, cls: 'wide',
    body: h('div', null, list, cap),
    buttons: [{ text: tr('CANCEL'), value: false }, { text: tr('SEND'), value: true, primary: true }],
    onClose: () => urls.forEach(u => URL.revokeObjectURL(u)),
  }).then(ok => {
    if (!ok) return;
    const text = cap.value;
    const ta = $('#composerInput');
    if (ta && ta.value && text.includes(ta.value)) { ta.value = ''; autoGrow(ta); localStorage.removeItem(draftKey(S.cur)); }
    const reply = S.reply; S.reply = null; renderComposerCtx(); updateSendBtn();
    sendMessage({ text, files, reply_to: reply });
  });
}

// ---- emoji panel ----
function toggleEmojiPanel() {
  const old = $('#emojiPanel');
  if (old) { old.remove(); return; }
  let cat = 0;
  const grid = h('div', { class: 'egrid' });
  const tabs = h('div', { class: 'etabs' });
  const show = (k) => {
    cat = k;
    [...tabs.children].forEach((b, j) => b.classList.toggle('on', j === k));
    set(grid, ...BIA_EMOJI[k].list.map(e => h('button', {
      onclick: () => {
        const ta = $('#composerInput');
        ta.setRangeText(e, ta.selectionStart, ta.selectionEnd, 'end');
        ta.dispatchEvent(new Event('input')); ta.focus();
      },
    }, e)));
    grid.scrollTop = 0;
  };
  BIA_EMOJI.forEach((c, k) => tabs.appendChild(h('button', { title: c.name, onclick: () => show(k) }, c.icon)));
  const panel = h('div', { class: 'emoji-panel', id: 'emojiPanel' }, tabs, grid);
  $('#v-chat').appendChild(panel);
  show(cat);
  const away = (e) => { if (!panel.contains(e.target) && !e.target.closest('[title=Emoji]')) { panel.remove(); document.removeEventListener('mousedown', away); } };
  setTimeout(() => document.addEventListener('mousedown', away), 0);
}

// ---- voice messages ----
async function startRecording() {
  if (!navigator.mediaDevices || !window.MediaRecorder) { toast(tr('VOICE_RECORDING_IS_NOT_SUPPORTED_HERE'), true); return; }
  let stream;
  try { stream = await navigator.mediaDevices.getUserMedia({ audio: true }); }
  catch (e) { toast(tr('MICROPHONE', { why: e.message }), true); return; }
  const type = ['audio/ogg;codecs=opus', 'audio/webm;codecs=opus', 'audio/mp4', 'audio/webm'].find(t => MediaRecorder.isTypeSupported(t)) || '';
  const rec = new MediaRecorder(stream, type ? { mimeType: type } : undefined);
  const chunks = [];
  rec.ondataavailable = e => { if (e.data.size) chunks.push(e.data); };
  const t0 = Date.now();
  const timer = h('span', { class: 'mono' }, '0:00');
  const tick = setInterval(() => { timer.textContent = fmtDur((Date.now() - t0) / 1000); }, 250);
  S.rec = { rec, stream, chunks, tick, type };
  const row = $('#composerRow');
  row.hidden = true;
  const bar = h('div', { class: 'recbar', id: 'recBar' }, h('span', { class: 'dot' }), timer, h('span', { class: 'grow muted' }, tr('RECORDING')),
    h('button', { class: 'btn flat danger', onclick: () => stopRecording(false) }, tr('CANCEL')));
  $('#composer').appendChild(bar);
  rec.start(250);
  updateSendBtn();
  $('#sendBtn').classList.add('rec');
}
function stopRecording(send) {
  const r = S.rec;
  if (!r) return;
  S.rec = null;
  clearInterval(r.tick);
  r.rec.onstop = () => {
    r.stream.getTracks().forEach(t => t.stop());
    if (!send) return;
    const mime = (r.type || 'audio/webm').split(';')[0];
    const ext = mime.includes('ogg') ? 'ogg' : mime.includes('mp4') ? 'm4a' : 'webm';
    const blob = new Blob(r.chunks, { type: mime });
    if (blob.size < 1200) { toast(tr('TOO_SHORT')); return; }
    const d = new Date();
    const f = new File([blob], `voice-${d.getFullYear()}${pad2(d.getMonth() + 1)}${pad2(d.getDate())}-${pad2(d.getHours())}${pad2(d.getMinutes())}${pad2(d.getSeconds())}.${ext}`, { type: mime });
    const reply = S.reply; S.reply = null; renderComposerCtx();
    sendMessage({ text: '', files: [f], reply_to: reply, kind: 'voice' });
  };
  r.rec.stop();
  const bar = $('#recBar'); if (bar) bar.remove();
  $('#composerRow').hidden = false;
  updateSendBtn();
}

// ======================================================================
// media viewer
// ======================================================================
function openViewer(items, idx) {
  let i = Math.max(0, idx);
  const stage = h('div', { class: 'vstage' });
  const name = h('div', { class: 'grow ellipsis' });
  const dlBtn = iconBtn('download', tr('DOWNLOAD'), () => items[i].get().then(u => download(u, items[i].name)).catch(e => toast(e.message, true)));
  const v = h('div', { class: 'viewer' },
    h('div', { class: 'vtop' }, name, h('span', { class: 'muted', id: 'vcount' }), dlBtn,
      iconBtn('external', tr('OPEN_IN_NEW_TAB'), () => items[i].get().then(u => window.open(u, '_blank', 'noopener'))),
      iconBtn('close', tr('CLOSE'), () => close())),
    stage);
  const show = () => {
    const it = items[i];
    v.querySelectorAll('.vmdflip').forEach(b => b.remove());
    name.textContent = it.name;
    $('#vcount', v).textContent = items.length > 1 ? `${i + 1} of ${items.length}` : '';
    let el;
    const shown = i;
    const loading = h('div', { class: 'muted' }, tr('LOADING'));
    set(stage, loading);
    it.get().then(url => {
      if (shown !== i) return;
      if (it.kind === 'photo') el = h('img', { src: url, alt: it.name });
      else if (it.kind === 'video') el = h('video', { src: url, controls: true, autoplay: true, playsinline: true });
      else if (it.kind === 'audio' || it.kind === 'voice') el = h('audio', { src: url, controls: true, autoplay: true });
      else if (it.kind === 'pdf') el = h('iframe', { src: url });
      else if (it.kind === 'text') {
        const src = h('pre', { class: 'editor', style: 'max-width:1000px;height:100%;margin:0;overflow:auto;white-space:pre-wrap' }, tr('LOADING'));
        el = src;
        fetch(url).then(r => r.text()).then(t => {
          t = t.length > 2e6 ? t.slice(0, 2e6) + '\n…' : t;
          src.textContent = t;
          if (!isMarkdown(it.name) || shown !== i) return;
          return mdDoc(t).then(doc => {
            if (shown !== i) return;
            // markdown: formatted as a document, with the source one click away
            const wrap = h('div', { class: 'mdwrap' }, doc);
            const flip = iconBtn('file', tr('SHOW_THE_SOURCE'), () => {
              const formatted = wrap.contains(doc);
              set(wrap, formatted ? src : doc);
              flip.title = formatted ? tr('SHOW_FORMATTED') : tr('SHOW_THE_SOURCE');
          });
          flip.classList.add('vmdflip');
          src.replaceWith(wrap);
          $('.vtop', v).insertBefore(flip, dlBtn);
          });
        });
      } else el = h('div', { class: 'muted' }, tr('NO_PREVIEW'));
      loading.replaceWith(el);
    }).catch(e => { loading.textContent = tr('NOT_AVAILABLE') + e.message; });
    if (items.length > 1) stage.append(
      iconBtn('back', tr('PREVIOUS'), () => { i = (i - 1 + items.length) % items.length; show(); }, 'vnav l'),
      h('button', { class: 'btn-icon vnav r', title: tr('NEXT'), onclick: () => { i = (i + 1) % items.length; show(); } }, ic('back', '')));
    const r = stage.querySelector('.vnav.r svg'); if (r) r.style.transform = 'scaleX(-1)';
  };
  const key = (e) => {
    if (e.key === 'Escape') { e.stopPropagation(); close(); }
    else if (e.key === 'ArrowLeft' && items.length > 1) { i = (i - 1 + items.length) % items.length; show(); }
    else if (e.key === 'ArrowRight' && items.length > 1) { i = (i + 1) % items.length; show(); }
  };
  const close = () => { v.remove(); document.removeEventListener('keydown', key, true); };
  stage.addEventListener('click', e => { if (e.target === stage) close(); });
  document.addEventListener('keydown', key, true);
  document.body.appendChild(v);
  show();
}

// ======================================================================
// root: live console
// ======================================================================
const CON = { term: null, ws: null, hist: [], hi: -1 };
function buildConsole() {
  const state = h('span', { class: 'conn-state' }, tr('CONN_CONNECTING'));
  const host = h('div', { class: 'term' });
  const inp = h('input', { placeholder: tr('TYPE_TO_THE_AGENT_CONSOLE_SLASH'), autocomplete: 'off', spellcheck: false });
  const v = h('section', { class: 'view' },
    h('div', { class: 'vhead' }, backBtn(), h('div', { class: 'avatar xs tool' }, ic('console')),
      h('div', { class: 'tbox' }, h('div', { class: 'title' }, tr('CONSOLE')), h('div', { class: 'subtitle' }, tr('LIVE_AGENT_CONSOLE_SAME_AS_THE'))),
      state,
      iconBtn('fontDown', tr('SMALLER'), () => termFont(-1)), iconBtn('fontUp', tr('LARGER'), () => termFont(1)),
      iconBtn('copy', tr('COPY_ALL'), () => copyText(CON.term.text(), tr('CONSOLE'))),
      iconBtn('eraser', tr('CLEAR_SCROLLBACK'), () => CON.term.clear(), 'wide-only'),
      iconBtn('refresh', tr('RECONNECT'), () => { if (CON.ws) CON.ws.close(); else conConnect(); }, 'wide-only')),
    host,
    h('div', { class: 'termbar' }, h('span', { class: 'prompt' }, '->'), inp,
      h('button', { class: 'btn danger small', title: tr('INTERRUPT_THE_MODEL_LIKE_ENTER_ON'), 'aria-label': tr('STOP'), onclick: () => conSend('') }, ic('stop'), h('span', { class: 'wide-only' }, 'Stop')),
      h('button', { class: 'btn small', onclick: () => { conSend(inp.value); inp.value = ''; } }, tr('SEND'))));
  CON.state = state;
  CON.term = new BiaTerm(host, {
    pinTop: 3,
    convertEol: true,
    onResize: (rows, cols) => { if (CON.ws && CON.ws.readyState === 1) CON.ws.send(JSON.stringify({ t: 'resize', rows, cols })); },
  });
  CON.term.setFontSize(S.prefs.termFs);
  inp.addEventListener('keydown', e => {
    if (e.key === 'Enter') { e.preventDefault(); conSend(inp.value); inp.value = ''; }
    else if (e.key === 'ArrowUp') { e.preventDefault(); if (CON.hist.length) { CON.hi = CON.hi < 0 ? CON.hist.length - 1 : Math.max(0, CON.hi - 1); inp.value = CON.hist[CON.hi]; } }
    else if (e.key === 'ArrowDown') { e.preventDefault(); if (CON.hi >= 0) { CON.hi++; if (CON.hi >= CON.hist.length) { CON.hi = -1; inp.value = ''; } else inp.value = CON.hist[CON.hi]; } }
  });
  whenSized(CON.term, conConnect);
  setTimeout(() => inp.focus(), 50);
  return v;
}
// connect once the terminal has its real size, so the replay wraps at the right width
function whenSized(t, fn) {
  const tick = () => { if (t.host.clientWidth > 0) { t.fit(); fn(); } else requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
}
function termFont(d) {
  S.prefs.termFs = Math.max(9, Math.min(24, S.prefs.termFs + d)); savePrefs();
  if (CON.term) CON.term.setFontSize(S.prefs.termFs);
  if (SH.term) SH.term.setFontSize(S.prefs.termFs);
}
function conConnect() {
  const t = CON.term;
  t.reset();
  const ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws/term?rows=${t.rows}&cols=${t.cols}`);
  ws.binaryType = 'arraybuffer';
  CON.ws = ws;
  CON.state.textContent = tr('CONN_CONNECTING'); CON.state.className = 'conn-state';
  ws.onopen = () => { CON.state.textContent = tr('CONN_LIVE'); CON.state.className = 'conn-state ok'; };
  ws.onmessage = e => t.write(typeof e.data === 'string' ? e.data : new Uint8Array(e.data));
  ws.onclose = () => {
    CON.state.textContent = tr('CONN_DISCONNECTED'); CON.state.className = 'conn-state bad';
    if (CON.ws === ws) { CON.ws = null; setTimeout(() => { if (!CON.ws) conConnect(); }, 3000); }
  };
}
function conSend(line) {
  if (!CON.ws || CON.ws.readyState !== 1) { toast(tr('CONSOLE_NOT_CONNECTED'), true); return; }
  if (line.trim()) { CON.hist.push(line); if (CON.hist.length > 200) CON.hist.shift(); }
  CON.hi = -1;
  CON.term.follow = true;
  CON.ws.send(JSON.stringify({ t: 'line', v: line }));
}
// ======================================================================
// root: shell
// ======================================================================
const SH = { term: null, ws: null, ctrl: false, alt: false };
function buildShell() {
  const state = h('span', { class: 'conn-state' }, tr('CONN_CONNECTING'));
  const host = h('div', { class: 'term' });
  const enc = new TextEncoder();
  const keybar = h('div', { class: 'keybar' });
  const v = h('section', { class: 'view' },
    h('div', { class: 'vhead' }, backBtn(), h('div', { class: 'avatar xs tool' }, ic('terminal')),
      h('div', { class: 'tbox' }, h('div', { class: 'title', id: 'shTitle' }, tr('ROOT_SHELL')), h('div', { class: 'subtitle' }, tr('BASH_L_AS_ROOT_ON_THIS'))),
      state,
      iconBtn('fontDown', tr('SMALLER'), () => termFont(-1)), iconBtn('fontUp', tr('LARGER'), () => termFont(1)),
      iconBtn('paste', tr('PASTE'), async () => { try { SH.term.paste(await navigator.clipboard.readText()); } catch { toast(tr('CLIPBOARD_NOT_AVAILABLE'), true); } }),
      iconBtn('refresh', tr('NEW_SESSION'), () => { if (SH.ws) { SH.ws.onclose = null; SH.ws.close(); } shConnect(); })),
    host, keybar);
  SH.state = state;
  SH.term = new BiaTerm(host, {
    keyboard: true,
    onData: s => {
      if (!SH.ws || SH.ws.readyState !== 1) return;
      if ((SH.ctrl || SH.alt) && s.length === 1) {
        let c = s;
        if (SH.ctrl) { const k = s.toLowerCase(); if (k >= 'a' && k <= 'z') c = String.fromCharCode(k.charCodeAt(0) - 96); }
        if (SH.alt) c = '\x1b' + c;
        s = c; SH.ctrl = SH.alt = false; renderKeybar();
      }
      SH.ws.send(enc.encode(s));
    },
    onResize: (rows, cols) => { if (SH.ws && SH.ws.readyState === 1) SH.ws.send(JSON.stringify({ t: 'resize', rows, cols })); },
    onTitle: t => { const el = $('#shTitle'); if (el) el.textContent = t || tr('ROOT_SHELL'); },
  });
  SH.term.setFontSize(S.prefs.termFs);
  const keys = [['Esc', '\x1b'], ['Tab', '\t'], ['Ctrl', 'ctrl'], ['Alt', 'alt'], ['←', '\x1b[D'], ['↑', '\x1b[A'], ['↓', '\x1b[B'], ['→', '\x1b[C'], ['Home', '\x1b[H'], ['End', '\x1b[F'], ['PgUp', '\x1b[5~'], ['PgDn', '\x1b[6~'], ['|', '|'], ['~', '~'], ['/', '/'], ['-', '-']];
  function renderKeybar() {
    set(keybar, ...keys.map(([label, seq]) => h('button', {
      class: (seq === 'ctrl' && SH.ctrl) || (seq === 'alt' && SH.alt) ? 'on' : '',
      onmousedown: e => e.preventDefault(),
      onclick: () => {
        if (seq === 'ctrl') SH.ctrl = !SH.ctrl; else if (seq === 'alt') SH.alt = !SH.alt;
        else SH.term.opts.onData(seq);
        renderKeybar(); SH.term.focus();
      },
    }, label)));
  }
  renderKeybar();
  whenSized(SH.term, () => { shConnect(); SH.term.focus(); });
  return v;
}
function shConnect() {
  const t = SH.term;
  t.reset();
  const ws = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws/shell?rows=${t.rows}&cols=${t.cols}`);
  ws.binaryType = 'arraybuffer';
  SH.ws = ws;
  SH.state.textContent = tr('CONN_CONNECTING'); SH.state.className = 'conn-state';
  ws.onopen = () => { SH.state.textContent = tr('CONN_LIVE'); SH.state.className = 'conn-state ok'; t.focus(); };
  ws.onmessage = e => t.write(typeof e.data === 'string' ? e.data : new Uint8Array(e.data));
  ws.onclose = () => {
    SH.state.textContent = tr('CONN_CLOSED'); SH.state.className = 'conn-state bad';
    t.write('\r\n\x1b[90m[session closed — press the refresh button for a new shell]\x1b[0m\r\n');
  };
}

// ======================================================================
// root: files
// ======================================================================
const F = { path: null, home: '', entries: [], sel: new Set(), anchor: null, sort: 'name', asc: true, hidden: false, filter: '', clip: null, hist: [] };
function buildFiles() {
  const filter = h('input', { class: 'input ffilter', placeholder: tr('FILTER'), type: 'search' });
  filter.addEventListener('input', () => { F.filter = filter.value; renderFiles(); });
  const v = h('section', { class: 'view' },
    h('div', { class: 'vhead' }, backBtn(), h('div', { class: 'avatar xs tool' }, ic('folder')),
      h('div', { class: 'tbox' }, h('div', { class: 'title' }, tr('FILES')), h('div', { class: 'subtitle', id: 'fsub' }, '')),
      iconBtn('upload', tr('UPLOAD_FILES'), () => fsPickUpload(false)),
      iconBtn('folderPlus', tr('NEW_FOLDER'), fsMkdir),
      iconBtn('filePlus', tr('NEW_FILE'), fsTouch),
      iconBtn('more', tr('MORE'), e => {
        const r = e.currentTarget.getBoundingClientRect();
        menu(r.right - 230, r.bottom + 4, [
          { icon: 'upload', text: tr('UPLOAD_FOLDER'), onClick: () => fsPickUpload(true) },
          { icon: 'eye', text: F.hidden ? tr('HIDE_HIDDEN_FILES') : tr('SHOW_HIDDEN_FILES'), onClick: () => { F.hidden = !F.hidden; renderFiles(); } },
          { icon: 'download', text: tr('DOWNLOAD_THIS_FOLDER_TAR'), onClick: () => download(fsUrl(F.path, true)) },
          { icon: 'copy', text: tr('COPY_PATH'), onClick: () => copyText(F.path, tr('PATH')) },
          { icon: 'terminal', text: tr('OPEN_SHELL'), onClick: () => go('shell') },
        ]);
      })),
    h('div', { class: 'fbar' },
      iconBtn('back', tr('BACK'), () => { F.hist.pop(); const p = F.hist.pop(); if (p) filesLoad(p); }),
      iconBtn('up', tr('UP'), () => filesLoad(parentOf(F.path))),
      iconBtn('home', 'bia files', () => filesLoad(F.home || '/home/bia/files')),
      iconBtn('root', tr('ROOT_DIR'), () => filesLoad('/')),
      h('div', { class: 'crumbs', id: 'crumbs' }),
      filter,
      iconBtn('refresh', tr('REFRESH'), () => filesLoad(F.path))),
    h('div', { class: 'flist', id: 'flist', tabindex: 0 }),
    h('div', { class: 'fstatus', id: 'fstatus' }));
  const list = $('#flist', v);
  let depth = 0;
  list.addEventListener('dragenter', e => { if (hasFiles(e)) { e.preventDefault(); depth++; list.style.outline = '2px dashed var(--acc)'; } });
  list.addEventListener('dragover', e => { if (hasFiles(e)) e.preventDefault(); });
  list.addEventListener('dragleave', () => { if (--depth <= 0) { depth = 0; list.style.outline = ''; } });
  list.addEventListener('drop', async e => {
    if (!hasFiles(e)) return;
    e.preventDefault(); depth = 0; list.style.outline = '';
    const items = [...e.dataTransfer.items].map(i => i.webkitGetAsEntry && i.webkitGetAsEntry()).filter(Boolean);
    const files = items.length ? await walkEntries(items) : [...e.dataTransfer.files].map(f => ({ file: f, rel: f.name }));
    fsUpload(files);
  });
  list.addEventListener('contextmenu', e => { if (e.target === list || e.target.closest('.fempty')) { e.preventDefault(); bgMenu(e); } });
  list.addEventListener('click', e => { if (e.target === list) { F.sel.clear(); renderFiles(); } });
  list.addEventListener('keydown', fsKey);
  return v;
}
const parentOf = p => (p && p !== '/' ? p.replace(/\/[^/]+\/?$/, '') || '/' : '/');
const joinPath = (d, n) => (d === '/' ? '/' + n : d + '/' + n);
const fsUrl = (p, dl) => `/v1/fs/get?path=${encodeURIComponent(p)}${dl ? '&dl=1' : ''}`;

function filesNavigate(p) {
  if (p) { filesLoad(p); return; }
  if (!F.path) filesLoad(S.me.files || '/home/bia/files');
}
async function filesLoad(p) {
  try {
    const j = await GET('/v1/fs/list?path=' + encodeURIComponent(p));
    F.path = j.path; F.home = j.home; F.entries = j.entries; F.error = j.error;
    if (F.hist[F.hist.length - 1] !== F.path) F.hist.push(F.path);
    if (F.hist.length > 50) F.hist.shift();
    F.sel.clear();
    if (S.filesFocus) { F.sel.add(S.filesFocus); S.filesFocus = null; }
    const want = 'files=' + F.path;
    if (decodeURIComponent(location.hash.slice(1)) !== want && S.route.startsWith('files')) { history.replaceState(null, '', '#' + want); S.route = want; }
    renderFiles();
    const s = F.sel.size && $('#flist .frow.sel'); if (s) s.scrollIntoView({ block: 'center' });
  } catch (e) { toast(e.message, true); if (!F.path) { F.path = '/'; } }
}
function fsKind(e) {
  if (e.dir) return 'dir';
  const m = e.mime || '';
  if (m.startsWith('image/')) return 'img';
  if (m.startsWith('video/')) return 'vid';
  if (m.startsWith('audio/')) return 'aud';
  if (m.startsWith('text/') || m.includes('json')) return 'txt';
  if (/\.(zip|tar|gz|tgz|xz|bz2|7z|zst|deb)$/i.test(e.name)) return 'arc';
  return 'bin';
}
const KIND_ICON = { dir: 'folder', img: 'image', vid: 'video', aud: 'audio', txt: 'file', arc: 'archive', bin: 'file' };
function renderFiles() {
  const list = $('#flist');
  if (!list) return;
  const crumbs = $('#crumbs');
  const parts = F.path === '/' ? [] : F.path.split('/').filter(Boolean);
  const cr = [h('button', { onclick: () => filesLoad('/') }, '/')];
  parts.forEach((p, i) => {
    if (i) cr.push(h('span', { class: 'sep' }, '/'));
    const full = '/' + parts.slice(0, i + 1).join('/');
    cr.push(h('button', { onclick: () => filesLoad(full) }, p));
  });
  set(crumbs, ...cr);
  crumbs.scrollLeft = crumbs.scrollWidth;
  crumbs.ondblclick = () => {
    const inp = h('input', { class: 'input', value: F.path });
    inp.onkeydown = e => { if (e.key === 'Enter') filesLoad(inp.value.trim() || '/'); if (e.key === 'Escape') renderFiles(); };
    inp.onblur = () => renderFiles();
    set(crumbs, inp); inp.focus(); inp.select();
  };
  $('#fsub').textContent = F.path;
  let ents = F.entries.filter(e => (F.hidden || !e.name.startsWith('.')) && (!F.filter || e.name.toLowerCase().includes(F.filter.toLowerCase())));
  const key = F.sort, dir = F.asc ? 1 : -1;
  ents.sort((a, b) => (b.dir - a.dir) || dir * (key === 'size' ? a.size - b.size : key === 'mtime' ? a.mtime - b.mtime : a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' })));
  F.view = ents;
  const th = (k, t, cls) => h('th', { class: cls || '', onclick: () => { if (F.sort === k) F.asc = !F.asc; else { F.sort = k; F.asc = true; } renderFiles(); } }, t, F.sort === k ? (F.asc ? ' ▲' : ' ▼') : '');
  const rows = ents.map((e, idx) => {
    const full = joinPath(F.path, e.name);
    const kind = fsKind(e);
    const tr = h('tr', { class: 'frow' + (F.sel.has(e.name) ? ' sel' : ''), 'data-name': e.name, title: e.link ? `→ ${e.link}` : '' },
      h('td', { class: 'fname' }, h('div', { class: 'fn' }, h('div', { class: `ficon ${kind}${e.link ? ' link' : ''}` }, ic(KIND_ICON[kind])), h('span', null, e.name))),
      h('td', { class: 'num' }, e.dir ? '' : fmtBytes(e.size)),
      h('td', { class: 'num' }, e.mtime ? new Date(e.mtime * 1000).toLocaleString(I18N.locale(), { year: '2-digit', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' }) : ''),
      h('td', { class: 'dim' }, e.mode));
    tr.addEventListener('click', ev => {
      if (ev.pointerType === 'touch' && !F.sel.size) { fsOpen(e); return; }
      fsSelect(e.name, idx, ev);
    });
    tr.addEventListener('dblclick', () => fsOpen(e));
    tr.addEventListener('contextmenu', ev => {
      ev.preventDefault();
      if (!F.sel.has(e.name)) { F.sel.clear(); F.sel.add(e.name); renderFiles(); }
      fileMenu(ev.clientX, ev.clientY, e, full);
    });
    onLongPress(tr, ev => { if (!F.sel.has(e.name)) { F.sel.clear(); F.sel.add(e.name); renderFiles(); } fileMenu(ev.clientX, ev.clientY, e, full); });
    return tr;
  });
  const sc = list.scrollTop;
  set(list, 
    F.error ? h('div', { class: 'fempty', style: 'color:var(--err)' }, F.error) : null,
    h('table', { class: 'ftable' }, h('thead', null, h('tr', null, th('name', tr('NAME')), th('size', tr('SIZE'), 'num'), th('mtime', tr('MODIFIED'), 'num'), h('th', null, tr('MODE')))), h('tbody', null, rows)),
    !ents.length && !F.error ? h('div', { class: 'fempty' }, F.filter ? tr('NOTHING_MATCHES') : tr('EMPTY_FOLDER_DROP_FILES_HERE_TO')) : null,
    h('div', { id: 'uploads' }));
  list.scrollTop = sc;
  const selSize = ents.filter(e => F.sel.has(e.name)).reduce((a, e) => a + (e.size || 0), 0);
  set($('#fstatus'), 
    h('span', null, `${ents.length} items`),
    F.sel.size ? h('span', null, `${F.sel.size} selected${selSize ? ' · ' + fmtBytes(selSize) : ''}`) : null,
    F.clip ? h('span', null, `${F.clip.paths.length} in clipboard (${F.clip.op}) — `, h('a', { href: '#', onclick: e => { e.preventDefault(); fsPaste(); } }, tr('PASTE_HERE'))) : null);
  renderUploads();
}
function fsSelect(name, idx, ev) {
  if (ev.shiftKey && F.anchor !== null) {
    const [a, b] = [Math.min(F.anchor, idx), Math.max(F.anchor, idx)];
    if (!(ev.ctrlKey || ev.metaKey)) F.sel.clear();
    for (let i = a; i <= b; i++) F.sel.add(F.view[i].name);
  } else if (ev.ctrlKey || ev.metaKey) {
    if (F.sel.has(name)) F.sel.delete(name); else F.sel.add(name);
    F.anchor = idx;
  } else { F.sel.clear(); F.sel.add(name); F.anchor = idx; }
  renderFiles();
}
function fsKey(e) {
  const v = F.view || [];
  if ((e.ctrlKey || e.metaKey) && e.key === 'a') { e.preventDefault(); v.forEach(x => F.sel.add(x.name)); renderFiles(); return; }
  if ((e.ctrlKey || e.metaKey) && e.key === 'c' && F.sel.size) { F.clip = { op: 'copy', paths: selPaths() }; renderFiles(); toast(tr('COPIED')); return; }
  if ((e.ctrlKey || e.metaKey) && e.key === 'x' && F.sel.size) { F.clip = { op: 'cut', paths: selPaths() }; renderFiles(); toast(tr('CUT')); return; }
  if ((e.ctrlKey || e.metaKey) && e.key === 'v' && F.clip) { fsPaste(); return; }
  if (e.key === 'Delete' && F.sel.size) { fsDelete(selPaths()); return; }
  if (e.key === 'F2' && F.sel.size === 1) { fsRename(joinPath(F.path, [...F.sel][0])); return; }
  if (e.key === 'Backspace') { filesLoad(parentOf(F.path)); return; }
  if (e.key === 'Enter' && F.sel.size === 1) { const x = v.find(q => F.sel.has(q.name)); if (x) fsOpen(x); return; }
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    let i = v.findIndex(x => F.sel.has(x.name));
    i = Math.max(0, Math.min(v.length - 1, i + (e.key === 'ArrowDown' ? 1 : -1)));
    if (v[i]) { F.sel.clear(); F.sel.add(v[i].name); F.anchor = i; renderFiles(); const r = $(`#flist .frow[data-name="${CSS.escape(v[i].name)}"]`); if (r) r.scrollIntoView({ block: 'nearest' }); }
  }
}
const selPaths = () => [...F.sel].map(n => joinPath(F.path, n));

function fsOpen(e) {
  const full = joinPath(F.path, e.name);
  if (e.dir) { filesLoad(full); return; }
  const k = fsKind(e);
  if (k === 'txt' || (k === 'bin' && e.size < 256 * 1024 && !/\.(bin|img|iso|so|o|a|gguf|p12|der|db|sqlite)$/i.test(e.name))) { fsEdit(full, e); return; }
  if (k === 'img' || k === 'vid' || k === 'aud' || e.mime === 'application/pdf') {
    const media = (F.view || []).filter(x => ['img', 'vid'].includes(fsKind(x)));
    if (k !== 'aud' && e.mime !== 'application/pdf' && media.length > 1) {
      openViewer(media.map(x => ({ url: fsUrl(joinPath(F.path, x.name)), dl: fsUrl(joinPath(F.path, x.name), true), name: x.name, kind: fsKind(x) === 'img' ? 'photo' : 'video' })), media.findIndex(x => x.name === e.name));
    } else openViewer([{ url: fsUrl(full), dl: fsUrl(full, true), name: e.name, kind: k === 'img' ? 'photo' : k === 'vid' ? 'video' : k === 'aud' ? 'audio' : 'pdf' }], 0);
    return;
  }
  download(fsUrl(full, true), e.name);
}

function fileMenu(x, y, e, full) {
  const many = F.sel.size > 1;
  const paths = selPaths();
  menu(x, y, [
    !many ? { icon: e.dir ? 'folder' : 'eye', text: tr('OPEN'), onClick: () => fsOpen(e) } : null,
    !many && !e.dir ? { icon: 'edit', text: tr('EDIT_AS_TEXT'), onClick: () => fsEdit(full, e) } : null,
    { icon: 'download', text: many ? tr('DOWNLOAD_ITEMS', { n: paths.length }) : (e.dir ? tr('DOWNLOAD_TAR') : tr('DOWNLOAD')), onClick: () => paths.forEach((p, i) => setTimeout(() => download(fsUrl(p, true)), i * 400)) },
    paths.length && !(F.entries.filter(q => F.sel.has(q.name)).some(q => q.dir)) ? { icon: 'chat', text: tr('SEND_TO_CHAT'), onClick: () => fsSendToChat(paths) } : null,
    '-',
    !many ? { icon: 'edit', text: tr('RENAME'), onClick: () => fsRename(full) } : null,
    { icon: 'copy', text: tr('COPY'), onClick: () => { F.clip = { op: 'copy', paths }; renderFiles(); } },
    { icon: 'cut', text: tr('CUT'), onClick: () => { F.clip = { op: 'cut', paths }; renderFiles(); } },
    F.clip ? { icon: 'paste', text: tr('PASTE_HERE_MENU'), onClick: fsPaste } : null,
    { icon: 'link', text: tr('COPY_PATH'), onClick: () => copyText(paths.join('\n'), tr('PATH')) },
    !many ? { icon: 'info', text: tr('PROPERTIES'), onClick: () => fsProps(full, e) } : null,
    '-',
    { icon: 'trash', text: tr('DELETE'), danger: true, onClick: () => fsDelete(paths) },
  ]);
}
function bgMenu(e) {
  menu(e.clientX, e.clientY, [
    { icon: 'upload', text: tr('UPLOAD_FILES'), onClick: () => fsPickUpload(false) },
    { icon: 'folderPlus', text: tr('NEW_FOLDER'), onClick: fsMkdir },
    { icon: 'filePlus', text: tr('NEW_FILE'), onClick: fsTouch },
    F.clip ? { icon: 'paste', text: tr('PASTE_ITEM_S', { n: F.clip.paths.length }), onClick: fsPaste } : null,
    { icon: 'refresh', text: tr('REFRESH'), onClick: () => filesLoad(F.path) },
  ]);
}
async function fsOp(body, okMsg) {
  try { const r = await POST('/v1/fs/op', body); if (okMsg) toast(okMsg); return r; }
  catch (e) { toast(e.message, true); return null; }
  finally { filesLoad(F.path); }
}
async function fsMkdir() {
  const n = await promptBox(tr('NEW_FOLDER'), 'New folder');
  if (n) fsOp({ op: 'mkdir', path: joinPath(F.path, n) });
}
async function fsTouch() {
  const n = await promptBox(tr('NEW_FILE'), tr('UNTITLED_TXT'), { selectStem: true });
  if (!n) return;
  const p = joinPath(F.path, n);
  if (await fsOp({ op: 'touch', path: p })) fsEdit(p, { name: n, size: 0 });
}
async function fsRename(full) {
  const old = full.split('/').pop();
  const n = await promptBox(tr('RENAME'), old, { selectStem: true });
  if (n && n !== old) fsOp({ op: 'rename', paths: [full], to: joinPath(parentOf(full), n) });
}
async function fsDelete(paths) {
  const ok = await confirmBox({ title: paths.length > 1 ? tr('DELETE_ITEMS', { n: paths.length }) : `Delete ${paths[0].split('/').pop()}?`, body: tr('FOLDERS_ARE_DELETED_WITH_EVERYTHING_INSIDE') }, tr('DELETE'), true);
  if (ok) fsOp({ op: 'delete', paths }, tr('DELETED'));
}
async function fsPaste() {
  const c = F.clip;
  if (!c) return;
  const r = await fsOp({ op: c.op === 'cut' ? 'move' : 'copy', paths: c.paths, to: F.path }, c.op === 'cut' ? tr('MOVED') : tr('COPIED'));
  if (r && c.op === 'cut') F.clip = null;
}
async function fsProps(full, e) {
  const body = h('div', { class: 'card', style: 'margin:0' }, h('div', { class: 'kv' },
    h('div', null, tr('PATH')), h('div', { class: 'mono', style: 'word-break:break-all' }, full),
    h('div', null, tr('TYPE')), h('div', null, e.dir ? 'folder' : (e.mime || 'file')),
    e.link ? [h('div', null, tr('LINK_TO')), h('div', { class: 'mono' }, e.link)] : null,
    h('div', null, tr('SIZE')), h('div', { id: 'propSize' }, e.dir ? tr('COUNTING') : `${fmtBytes(e.size)} (${e.size} bytes)`),
    h('div', null, tr('MODIFIED')), h('div', null, fmtDate(e.mtime)),
    h('div', null, tr('MODE')), h('div', null, h('input', { class: 'input mono', id: 'propMode', value: e.mode, style: 'width:100px' }))));
  if (e.dir) POST('/v1/fs/op', { op: 'du', path: full }).then(r => { const el = $('#propSize'); if (el) el.textContent = `${fmtBytes(r.bytes)} in ${r.files} files`; }).catch(() => {});
  const ok = await modal({ title: e.name, body, buttons: [{ text: tr('CLOSE'), value: false }, { text: tr('APPLY_MODE'), value: true }] });
  const mode = $('#propMode') ? $('#propMode').value : e.mode;
  if (ok && mode !== e.mode) fsOp({ op: 'chmod', path: full, mode }, tr('MODE_CHANGED'));
}
async function fsSendToChat(paths) {
  try { await act('send', { text: '', paths }); toast(tr('SENT_TOAST')); go('chat/main'); }
  catch (e) { toast(e.message, true); }
}

async function fsEdit(full, e) {
  let text = '';
  try {
    const r = await fetch(fsUrl(full), { credentials: 'include' });
    if (!r.ok) throw new Error(await r.text());
    const buf = await r.arrayBuffer();
    if (buf.byteLength > 5 * 1024 * 1024) { toast(tr('TOO_LARGE_TO_EDIT_HERE_5'), true); return; }
    const u8 = new Uint8Array(buf);
    if (u8.slice(0, 8000).includes(0) && !(await confirmBox(tr('THIS_LOOKS_LIKE_A_BINARY_FILE'), tr('OPEN')))) return;
    text = new TextDecoder().decode(u8);
  } catch (er) { toast(er.message, true); return; }
  const ed = h('textarea', { class: 'editor', spellcheck: false });
  ed.value = text;
  let dirty = false;
  const status = h('span', { class: 'muted' }, '');
  ed.addEventListener('input', () => { dirty = true; status.textContent = tr('MODIFIED_SHORT'); });
  ed.addEventListener('keydown', ev => {
    if ((ev.ctrlKey || ev.metaKey) && ev.key === 's') { ev.preventDefault(); save(); }
    if (ev.key === 'Tab') { ev.preventDefault(); ed.setRangeText('\t', ed.selectionStart, ed.selectionEnd, 'end'); dirty = true; }
  });
  const save = async () => {
    try {
      const r = await fetch(`/v1/fs/put?path=${encodeURIComponent(full)}&overwrite=1`, { method: 'POST', credentials: 'include', body: new Blob([ed.value]) });
      if (!r.ok) throw new Error(await r.text());
      dirty = false; status.textContent = tr('SAVED_AT', { time: fmtTime(Date.now()) });
      return true;
    } catch (er) { toast(tr('SAVE_FAILED', { why: er.message }), true); return false; }
  };
  await modal({
    title: h('span', { class: 'row grow' }, ic('file'), h('span', { class: 'ellipsis grow' }, full), status),
    cls: 'full', body: ed, dismiss: false,
    buttons: [
      { text: tr('DOWNLOAD'), onClick: () => { download(fsUrl(full, true)); return false; } },
      { text: tr('CLOSE'), onClick: async () => !dirty || await confirmBox(tr('DISCARD_UNSAVED_CHANGES'), tr('DISCARD'), true) || false },
      { text: tr('SAVE'), primary: true, cls: '', onClick: async () => { await save(); return false; } },
    ],
  });
  filesLoad(F.path);
}

// ---- uploads ----
const UP = { queue: [], active: null, done: 0, policy: null };
function fsPickUpload(folder) {
  const inp = h('input', { type: 'file', multiple: true, style: 'display:none' });
  if (folder) inp.webkitdirectory = true;
  inp.onchange = () => { fsUpload([...inp.files].map(f => ({ file: f, rel: f.webkitRelativePath || f.name }))); inp.remove(); };
  document.body.appendChild(inp); inp.click();
}
async function walkEntries(entries, prefix = '') {
  const out = [];
  for (const en of entries) {
    if (en.isFile) out.push({ file: await new Promise((res, rej) => en.file(res, rej)), rel: prefix + en.name });
    else if (en.isDirectory) {
      const reader = en.createReader();
      let batch;
      const all = [];
      do { batch = await new Promise((res, rej) => reader.readEntries(res, rej)); all.push(...batch); } while (batch.length);
      out.push(...await walkEntries(all, prefix + en.name + '/'));
    }
  }
  return out;
}
function fsUpload(items) {
  const dir = F.path;
  for (const it of items) UP.queue.push({ ...it, dir, pct: 0 });
  UP.policy = null;
  renderUploads();
  if (!UP.active) uploadNext();
}
async function uploadNext() {
  const it = UP.queue.shift();
  if (!it) { UP.active = null; renderUploads(); filesLoad(F.path); return; }
  UP.active = it;
  const dest = joinPath(it.dir, it.rel);
  const put = (ow) => xhrUpload(`/v1/fs/put?path=${encodeURIComponent(dest)}${ow ? '&overwrite=1' : ''}`, it.file, (d, t, x) => { if (x) it.xhr = x; it.pct = t ? d / t : 0; renderUploads(); });
  try {
    await put(false);
  } catch (e) {
    if (e.status === 409) {
      let choice = UP.policy;
      if (!choice) {
        choice = await modal({
          title: tr('FILE_EXISTS'), body: h('div', null, h('span', { class: 'mono' }, dest), tr('ALREADY_EXISTS')),
          buttons: [{ text: tr('SKIP'), value: 'skip' }, { text: tr('SKIP_ALL'), value: 'skipall' }, { text: tr('REPLACE_ALL'), value: 'replaceall' }, { text: tr('REPLACE'), value: 'replace', primary: true }],
        }) || 'skip';
        if (choice.endsWith('all')) UP.policy = choice;
      }
      if (choice.startsWith('replace')) { try { await put(true); } catch (e2) { toast(`${it.rel}: ${e2.message}`, true); } }
    } else toast(`${it.rel}: ${e.message}`, true);
  }
  UP.done++;
  uploadNext();
}
function renderUploads() {
  const box = $('#uploads');
  if (!box) return;
  if (!UP.active && !UP.queue.length) { set(box); box.className = ''; UP.done = 0; return; }
  box.className = 'uploads';
  const a = UP.active;
  set(box, 
    h('div', { class: 'row' }, h('b', { class: 'grow' }, tr('UPLOADING_OF', { n: UP.done + 1, n2: UP.done + 1 + UP.queue.length })),
      h('button', { class: 'btn flat small', onclick: () => { UP.queue.length = 0; if (a && a.xhr) a.xhr.abort(); } }, tr('CANCEL'))),
    a ? h('div', { class: 'u' }, h('div', { class: 'ellipsis' }, a.rel), h('div', { class: 'ubar' }, h('i', { style: `width:${Math.round(a.pct * 100)}%` })), h('div', { class: 'muted' }, `${Math.round(a.pct * 100)}% of ${fmtBytes(a.file.size)}`)) : null);
}

// ======================================================================
// root: human tasks
// ======================================================================
async function pollTasks() {
  let j;
  try { j = await GET('/v1/hitl'); } catch { return; }
  const tasks = j.tasks || [];
  for (const t of tasks) {
    if (!S.taskSeen.has(t.id)) {
      S.taskSeen.add(t.id);
      toast(tr('BIA_NEEDS_YOU_TITLE', { title: t.title }));
      blip();
      if (!isActive() && !NOTIF.sub) showNote('bia needs you', t.title, 'hitl-' + t.id, 'task/' + t.id, true);
    }
  }
  const changed = JSON.stringify(tasks.map(t => t.id)) !== JSON.stringify(S.tasks.map(t => t.id));
  S.tasks = tasks;
  if (changed) { renderChatList(); renderTaskbar(); renderTasks(); updateTitle(); }
}
// ---------- login QRs (Telegram, WhatsApp): a popup while an MCP shows one ----------
// The same QR as the window on bia's screen; it follows the rotation and closes once the
// login is done (the MCP deletes its qr.png). Hide keeps it closed until the next login.
const QR = {};
async function pollQr() {
  let j;
  try { j = await GET('/v1/qr'); } catch { return; }
  const live = new Set();
  for (const q of j.qr || []) {
    live.add(q.bus);
    let p = QR[q.bus];
    if (!p) {
      const img = h('img', { class: 'qrimg', alt: q.title + tr('LOGIN_QR') });
      const back = h('div', { class: 'modal-back' }, h('div', { class: 'modal' },
        h('div', { class: 'mhead' }, ic('key'), q.bus === 'phone' ? tr('CONNECT_A_PHONE') : q.title + ' login'),
        h('div', { class: 'mbody qrbody' }, img, h('p', null, q.bus === 'phone' ? tr('PHONE_PAIR_STEPS') : q.hint), h('p', { class: 'muted' }, q.bus === 'phone' ? tr('PHONE_QR_ONCE') : tr('IT_CHANGES_EVERY_HALF_A_MINUTE'))),
        h('div', { class: 'mfoot' }, h('button', { class: 'btn flat', onclick: () => { p.hidden = true; back.remove(); } }, tr('HIDE')))));
      p = QR[q.bus] = { back, img, v: 0, hidden: false };
      document.body.appendChild(back);
      blip();
    }
    if (p.v !== q.v) { p.v = q.v; p.img.src = '/v1/qr/' + q.bus + '.png?v=' + q.v; }
  }
  for (const bus of Object.keys(QR)) {
    if (!live.has(bus)) { QR[bus].back.remove(); delete QR[bus]; }
  }
  showNotes(j.notes || []);
}
// ---------- notes for root (bia cloud's spare-key password): a popup like a login QR ----------
// It stays until root closes it with its button; closing deletes it on bia.
const NOTES = {};
function showNotes(list) {
  const live = new Set(list.map(n => n.id));
  for (const n of list) {
    if (NOTES[n.id]) continue;
    const copied = h('span', { class: 'muted' });
    const secret = n.secret ? h('div', { class: 'notesecret' },
      h('code', null, n.secret),
      h('button', { class: 'btn flat', onclick: async () => {
        try { await navigator.clipboard.writeText(n.secret); copied.textContent = tr('COPIED'); } catch {}
      } }, tr('COPY')), copied) : null;
    const back = h('div', { class: 'modal-back' }, h('div', { class: 'modal' },
      h('div', { class: 'mhead' }, ic('key'), n.title || tr('A_NOTE_FOR_YOU')),
      h('div', { class: 'mbody notebody' }, h('p', null, n.text), secret),
      h('div', { class: 'mfoot' }, h('button', { class: 'btn', onclick: async () => {
        try { await POST('/v1/notes/' + n.id + '/done', {}); } catch { return; }
        back.remove();
      } }, n.button || tr('DONE')))));
    NOTES[n.id] = back;
    document.body.appendChild(back);
    blip();
  }
  for (const id of Object.keys(NOTES)) {
    if (!live.has(id)) { NOTES[id].remove(); delete NOTES[id]; }
  }
}
async function pollStatus() {
  try {
    const st = await GET('/v1/status');
    const was = S.status && S.status.state;
    S.status = st;
    const phoneWas = JSON.stringify(S.phone);
    if (st.phone) S.phone = st.phone;
    if (was !== st.state || phoneWas !== JSON.stringify(S.phone)) { renderChatHead(); renderChatList(); }
  } catch {}
}
function buildTasks() {
  return h('section', { class: 'view' },
    h('div', { class: 'vhead' }, backBtn(), h('div', { class: 'avatar xs tool' }, ic('hand')),
      h('div', { class: 'tbox' }, h('div', { class: 'title' }, tr('HUMAN_TASKS')), h('div', { class: 'subtitle' }, tr('STEPS_BIA_ASKED_YOU_TO_DO'))),
      iconBtn('refresh', tr('REFRESH'), pollTasks)),
    h('div', { class: 'page' }, h('div', { class: 'page-inner', id: 'taskList' })));
}
function renderTasks() {
  const el = $('#taskList');
  if (!el) return;
  if (!S.tasks.length) { set(el, h('div', { class: 'fempty' }, tr('NOTHING_IS_WAITING_FOR_YOU'))); return; }
  set(el, ...S.tasks.map(t => h('div', { class: 'card task' },
    h('div', { class: 'avatar sm c2' }, ic('hand')),
    h('div', { class: 'tbody' },
      h('div', { class: 'ttitle' }, t.title),
      h('div', { class: 'muted', style: 'font-size:13px' }, t.created ? 'asked ' + fmtDate(t.created) : ''),
      t.message ? h('div', { class: 'tmsg' }, t.message) : null,
      h('div', { class: 'actions' },
        h('button', { class: 'btn', onclick: () => go('task/' + t.id) }, ic('display'), tr('OPEN')),
        h('button', { class: 'btn ghost', onclick: () => window.open('/#task/' + t.id, '_blank', 'noopener') }, ic('external'), tr('NEW_TAB')),
        // Login with ChatGPT is finished by picking a model on its page
        t.kind === 'chatgpt' ? null : h('button', { class: 'btn ghost', onclick: () => finishTask(t, true) }, ic('check'), tr('DONE')),
        h('button', { class: 'btn flat danger', onclick: () => finishTask(t, false) }, tr('CAN_T_DO_IT')))))));
}
async function finishTask(t, ok) {
  const note = await promptBox(ok ? tr('DONE_TITLE', { title: t.title }) : tr('FAILED_TITLE', { title: t.title }), '', { placeholder: tr('NOTE_FOR_BIA_OPTIONAL'), multiline: true, ok: ok ? tr('DONE') : tr('REPORT_FAILURE') });
  if (note === null || note === undefined) return;
  try {
    await POST(`/v1/hitl/${encodeURIComponent(t.id)}/finish`, { ok, note });
    toast(ok ? tr('TOLD_BIA_IT_IS_DONE') : tr('TOLD_BIA_IT_FAILED'));
    await pollTasks();
    if (S.route.startsWith('task/')) go('tasks');
  } catch (e) { toast(e.message, true); }
}
function buildTask() {
  return h('section', { class: 'view' },
    h('div', { class: 'vhead', id: 'taskHead' }),
    h('div', { class: 'task-info', id: 'taskInfo' }),
    h('div', { class: 'frame-wrap' }, h('iframe', { id: 'taskFrame', allow: 'clipboard-read; clipboard-write; fullscreen' })));
}
let taskTimer = null, taskShown = '';
function openTask(id) {
  taskShown = '';
  const f = $('#taskFrame');
  if (f.getAttribute('src') !== '/gui') f.src = '/gui';
  renderTask(S.tasks.find(t => t.id === id) || { id, title: tr('HUMAN_TASK') });
  pollTask(id);
}
async function pollTask(id) {
  clearTimeout(taskTimer);
  let t = null;
  try { t = await GET('/v1/hitl/' + encodeURIComponent(id)); }
  catch (e) { if (e.status === 404) t = { id, title: tr('HUMAN_TASK'), done: true }; }
  if (S.route !== 'task/' + id) return;
  if (t) renderTask(t);
  if (!t || !t.done) taskTimer = setTimeout(() => pollTask(id), 2000);
}
// drawn again only when the task changed: a model being picked stays picked
function renderTask(t) {
  const sig = JSON.stringify(t);
  if (sig === taskShown) return;
  taskShown = sig;
  const gpt = t.kind === 'chatgpt';
  set($('#taskHead'), iconBtn('back', tr('BACK'), () => go('tasks')), h('div', { class: 'avatar xs c2' }, ic('hand')),
    h('div', { class: 'tbox' }, h('div', { class: 'title ellipsis' }, t.title), h('div', { class: 'subtitle ellipsis' }, t.done ? tr('THIS_TASK_IS_CLOSED') : tr('DO_THE_STEP_ON_THE_MACHINE'))),
    // Login with ChatGPT is finished by picking a model below
    t.done || gpt ? null : h('button', { class: 'btn small', onclick: () => finishTask(t, true) }, ic('check'), tr('DONE')),
    t.done ? null : h('button', { class: 'btn flat danger small', onclick: () => finishTask(t, false) }, gpt ? tr('CANCEL') : tr('FAILED')),
    iconBtn('external', tr('NEW_TAB'), () => window.open('/#task/' + t.id, '_blank', 'noopener')));
  set($('#taskInfo'), t.message ? h('div', { class: 'tmsg' }, t.message) : null,
    gpt && !t.done ? chatgptStep(t) : null,
    t.error ? h('div', { class: 'err-line' }, t.error) : null);
}
// Login with ChatGPT (system_model_chatgpt): sign in on bia's screen, then choose the model
function chatgptStep(t) {
  if (t.stage === 'signing') return h('div', null, tr('FINISHING_THE_SIGN_IN'));
  if (t.stage !== 'model') return h('div', null, tr('IN_CHROME_ON_BIA_S_SCREEN'));
  const sel = h('select', { class: 'input', id: 'taskModel' }, (t.models || []).map(m => h('option', { value: m.id },
    m.id + (m.name && m.name !== m.id ? ' — ' + m.name : '') + (m.ctx ? ` (${Math.round(m.ctx / 1000)}k)` : ''))));
  if (t.model) sel.value = t.model;
  const use = h('button', { class: 'btn', onclick: async () => {
    use.disabled = true;
    try {
      await POST(`/v1/hitl/${encodeURIComponent(t.id)}/finish`, { ok: true, note: '', model: sel.value });
      toast(tr('BIA_IS_SWITCHING_TO', { model: sel.value }));
      await pollTasks();
      go('tasks');
    } catch (e) { use.disabled = false; toast(e.message, true); }
  } }, tr('CONTINUE'));
  return h('div', null,
    h('div', null, (t.email ? tr('SIGNED_IN_TO_CHATGPT_AS', { email: t.email }) : tr('SIGNED_IN_TO_CHATGPT')) + ' ' + tr('WHICH_MODEL_SHOULD_BIA_THINK_WITH')),
    h('div', { class: 'row', style: 'margin-top:8px' }, sel, use));
}

// ======================================================================
// root: display
// ======================================================================
function buildDisplay() {
  return h('section', { class: 'view' },
    h('div', { class: 'vhead' }, backBtn(), h('div', { class: 'avatar xs tool' }, ic('display')),
      h('div', { class: 'tbox' }, h('div', { class: 'title' }, tr('DISPLAY')), h('div', { class: 'subtitle' }, tr('BIA_S_SCREEN_LIVE'))),
      iconBtn('refresh', 'Reconnect', () => { const f = $('#displayFrame'); f.src = 'about:blank'; setTimeout(() => { f.src = '/gui'; }, 50); }),
      matchMedia('(pointer: coarse)').matches ? null : iconBtn('external', tr('NEW_TAB'), () => window.open('/gui', '_blank', 'noopener'))),
    h('div', { class: 'frame-wrap' }, h('iframe', { id: 'displayFrame', allow: 'clipboard-read; clipboard-write; fullscreen' })));
}

// ======================================================================
// settings
// ======================================================================
function buildSettings() {
  return h('section', { class: 'view' },
    h('div', { class: 'vhead' }, backBtn(), h('div', { class: 'tbox' }, h('div', { class: 'title' }, tr('SETTINGS')))),
    h('div', { class: 'page' }, h('div', { class: 'page-inner', id: 'settingsBody' })));
}
async function renderSettings() {
  const el = $('#settingsBody');
  if (!el) return;
  const me = S.me;
  const sw = (checked, on) => { const i = h('input', { type: 'checkbox', checked }); i.onchange = () => on(i.checked); return h('label', { class: 'switch' }, i, h('span')); };
  const seg = (opts, cur, on) => h('div', { class: 'seg' }, opts.map(([v, t]) => h('button', { class: v === cur ? 'on' : '', onclick: () => on(v) }, t)));

  const profile = h('div', { class: 'card' },
    h('div', { class: 'row', style: 'gap:14px' }, h('div', { class: 'avatar ' + colorOf(me.identity) }, initials(me.identity)),
      h('div', { class: 'grow' }, h('div', { style: 'font-size:18px;font-weight:600' }, me.identity),
        h('div', { class: 'muted' }, `${me.role} · ${tr('TRUST_WORD')} ${me.trust}${S.root ? tr('ROOT_SUFFIX') : ''}`))),
    h('div', { class: 'kv', style: 'margin-top:14px' },
      h('div', null, tr('CERTIFICATE')), h('div', { class: 'mono' }, me.serial || '—'),
      h('div', null, tr('EXPIRES')), h('div', null, fmtDate(me.not_after), ' ', h('span', { class: 'tag ' + (me.days_left < 30 ? 'bad' : 'ok') }, tr('DAYS_LEFT', { n: me.days_left })))),
    h('div', { class: 'row', style: 'margin-top:12px;flex-wrap:wrap' },
      h('button', { class: 'btn', onclick: renewCert }, ic('refresh'), tr('RENEW_MY_CERTIFICATE'))));

  const appearance = h('div', { class: 'card' }, h('h3', null, ic('moon'), tr('APPEARANCE')),
    h('div', { class: 'setrow' }, h('div', { class: 'grow' }, tr('THEME')), seg([['auto', tr('AUTO')], ['light', tr('DAY')], ['dark', tr('NIGHT')]], S.prefs.theme, v => { S.prefs.theme = v; savePrefs(); renderSettings(); })),
    h('div', { class: 'setrow' }, h('div', { class: 'grow' }, tr('MESSAGE_TEXT_SIZE_PX', { fs: S.prefs.fs })),
      h('input', { type: 'range', min: 12, max: 20, value: S.prefs.fs, oninput: e => { S.prefs.fs = +e.target.value; savePrefs(); e.target.parentElement.firstChild.textContent = tr('MESSAGE_TEXT_SIZE_PX', { fs: S.prefs.fs }); } })),
    h('div', { class: 'setrow' }, h('div', { class: 'grow' }, tr('SEND_WITH_ENTER_SHIFT_ENTER_FOR')), sw(S.prefs.enterSends, v => { S.prefs.enterSends = v; savePrefs(); })));

  const perm = canNotify() ? Notification.permission : '';
  const notifOn = S.prefs.notify && perm === 'granted';
  const notifState = !canNotify()
    ? (isIOS() && !isStandalone() && !inBiaApp() ? tr('ON_IPHONE_AND_IPAD_NOTIFICATIONS_NEED') : tr('NOT_SUPPORTED_BY_THIS_BROWSER'))
    : perm === 'denied' ? tr('BLOCKED_FOR_THIS_SITE_ALLOW_NOTIFICATIONS')
    : !notifOn ? tr('OFF')
    : NOTIF.sub ? tr('ON_ALSO_WHEN_NO_BIA_TAB')
    : tr('ON_WHILE_A_BIA_TAB_IS') + (NOTIF.err ? ` (push: ${NOTIF.err})` : '');
  const testPush = async () => {
    try { const r = await POST('/v1/push/test'); toast(r.sent === 1 ? tr('SENT_TO_1_BROWSER') : tr('SENT_TO_BROWSERS', { n: r.sent })); }
    catch (e) { toast(e.message, true); }
    loadPushSubs();
  };
  const notif = h('div', { class: 'card' }, h('h3', null, ic('bell'), tr('NOTIFICATIONS')),
    h('div', { class: 'setrow' }, h('div', { class: 'grow' }, tr('BROWSER_NOTIFICATIONS'), h('div', { class: 'muted', style: 'font-size:13px' }, notifState)),
      canNotify() && perm !== 'denied' ? sw(notifOn, async v => {
        if (v) return enableNotifications();
        S.prefs.notify = false; savePrefs(); await pushOff(); renderSettings(); notifDecided('off');
      }) : null),
    NOTIF.sub ? h('div', { class: 'setrow' }, h('div', { class: 'grow muted', style: 'font-size:13px' }, tr('NOTIFICATIONS_GO_THROUGH_YOUR_BROWSER_S')),
      h('button', { class: 'btn ghost small', onclick: testPush }, tr('SEND_A_TEST'))) : null,
    h('div', { class: 'setrow' }, h('div', { class: 'grow' }, tr('SOUND')), sw(S.prefs.sound, v => { S.prefs.sound = v; savePrefs(); if (v) blip(); })),
    h('h3', { style: 'margin-top:18px' }, tr('BROWSERS_WITH_PUSH_NOTIFICATIONS')), h('div', { id: 'pushSubs' }, tr('LOADING')));
  setTimeout(loadPushSubs, 0);

  // The agent CA is public (/v1/pki/ca): whoever connects to this bia trusts it, so anyone signed in may take it.
  const caFp = h('div', { class: 'copyline' }, h('code', null, tr('LOADING')));
  const caBox = [
    h('p', { class: 'muted', style: 'margin-top:0' }, tr('THE_CERTIFICATE_AUTHORITY_BEHIND_THIS_BIA')),
    h('div', { class: 'row' },
      h('button', { class: 'btn', id: 'caPem', onclick: () => download('/v1/pki/ca', 'bia-ca.crt') }, ic('download'), tr('DOWNLOAD_FILE', { file: 'bia-ca.crt' })),
      h('button', { class: 'btn ghost', id: 'caDer', title: tr('THE_SAME_CERTIFICATE_IN_BINARY_DER'), onclick: () => download('/v1/pki/ca?format=der', 'bia-ca.cer') }, ic('download'), '.cer (DER)')),
    caFp];
  GET('/.well-known/bia.json').then(d => {
    const hex = d.ca_sha256 || '';
    const fp = (hex.toUpperCase().match(/.{1,2}/g) || []).join(':');
    set(caFp, h('code', { id: 'caSha' }, fp || 'unknown'), fp ? iconBtn('copy', tr('COPY_THE_FINGERPRINT'), () => copyText(hex, tr('FINGERPRINT'))) : null);
  }).catch(e => set(caFp, h('div', { class: 'err-line' }, e.message)));

  const kind = installKind();
  const install = !kind ? null : h('div', { class: 'card', id: 'installCard' }, h('h3', null, ic('download'), kind === 'prompt' ? tr('INSTALL_NAME', { name: calledName() }) : tr('INSTALL_ON_THIS_PHONE', { name: calledName() })),
    h('p', { class: 'muted', style: 'margin-top:0' }, kind === 'prompt' ? tr('AS_AN_APP_OF_ITS_OWN')
      : tr('FROM_THE_HOME_SCREEN_IT_OPENS') + (kind === 'ios' ? tr('IPHONE_AND_IPAD_DELIVER_NONE') : tr('THEY_STOP_WHEN_THE_BROWSER_SLEEPS'))),
    h('ol', { class: 'install-steps' }, installSteps(kind).map(s => h('li', null, s))),
    INSTALL.ev ? h('button', { class: 'btn', onclick: installNow }, ic('download'), tr('INSTALL')) : null,
    kind === 'android' && !INSTALL.ev ? h('p', { class: 'muted', style: 'margin-bottom:0' }, tr('IF_ONLY_A_SHORTCUT_BELOW')) : null);

  const kids = [profile, appearance, notif, install].filter(Boolean);
  if (!S.root) kids.push(h('div', { class: 'card' }, h('h3', null, ic('shield'), tr('AGENT_CA')), ...caBox));
  if (S.root) {
    const issueId = h('input', { class: 'input', placeholder: tr('IDENTITY_E_G_ALICE_OR_MY') });
    const role = h('select', { class: 'input' }, h('option', { value: 'user' }, tr('USER_A_PERSON')), h('option', { value: 'agent' }, tr('AGENT_A_PROGRAM')));
    const trust = h('select', { class: 'input' }, h('option', { value: 'normal' }, tr('TRUST_NORMAL')), h('option', { value: 'root' }, tr('ROOT_FULL_CONTROL')));
    const out = h('div');
    const issue = async () => {
      set(out);
      try {
        const r = await POST('/v1/pki/issue', { identity: issueId.value.trim(), role: role.value, trust: trust.value });
        set(out, h('p', { class: 'muted' }, tr('ONE_TIME_PICKUP_LINK_FOR_VALID', { identity: r.identity })),
          ...(r.urls.length ? r.urls : [location.origin + r.path]).map(u => h('div', { class: 'copyline' }, h('code', null, u), iconBtn('copy', tr('COPY'), () => copyText(u, tr('LINK'))))));
        loadCerts();
      } catch (e) { set(out, h('div', { class: 'err-line' }, e.message)); }
    };
    const confAddr = h('input', { class: 'input', value: location.host });
    const confName = h('input', { class: 'input', placeholder: tr('OPTIONAL_WHAT_TO_CALL_THIS_BIA') });
    const confPass = h('input', { class: 'input', type: 'text', autocomplete: 'off', placeholder: tr('LEAVE_EMPTY_FOR_A_STRONG_ONE') });
    const confOut = h('div');
    const makeConfig = async () => {
      set(confOut);
      try {
        const r = await POST('/v1/pki/biaconfig', { identity: issueId.value.trim(), role: role.value, trust: trust.value, address: confAddr.value.trim(), name: confName.value.trim(), password: confPass.value });
        const bytes = Uint8Array.from(atob(r.file), c => c.charCodeAt(0));
        const blob = new Blob([bytes], { type: 'application/x-biaconfig' });
        saveBlob(blob, r.file_name);
        confPass.value = '';
        set(confOut, h('p', { class: 'muted' }, `${r.file_name} is downloaded, for ${r.identity} at ${r.addresses.join(', ')}. Send the file and the password by different channels: whoever has both is ${r.identity} on this machine. Revoke serial ${r.serial} below to end it.`),
          h('div', { class: 'copyline' }, h('code', null, r.password), iconBtn('copy', tr('COPY_THE_PASSWORD'), () => copyText(r.password, tr('COPIED')))),
          h('button', { class: 'btn', onclick: () => saveBlob(blob, r.file_name) }, ic('download'), tr('DOWNLOAD_AGAIN')));
        loadCerts();
      } catch (e) { set(confOut, h('div', { class: 'err-line' }, e.message)); }
    };
    const certs = h('div', { id: 'certList' }, tr('LOADING'));
    kids.push(h('div', { class: 'card' }, h('h3', null, ic('shield'), tr('CERTIFICATES')),
      h('p', { class: 'muted', style: 'margin-top:0' }, tr('GIVE_SOMEONE_OR_ANOTHER_AGENT_ACCESS')),
      h('div', { class: 'field' }, h('label', null, tr('IDENTITY')), issueId),
      h('div', { class: 'row' }, h('div', { class: 'field grow' }, h('label', null, tr('ROLE')), role), h('div', { class: 'field grow' }, h('label', null, tr('TRUST')), trust)),
      h('button', { class: 'btn', onclick: issue }, ic('key'), tr('ISSUE_CERTIFICATE')), out,
      h('h3', { style: 'margin-top:18px' }, tr('OR_AS_A_BIACONFIG_FILE')),
      h('p', { class: 'muted', style: 'margin-top:0' }, tr('ONE_PASSWORD_PROTECTED_FILE_WITH_A')),
      h('div', { class: 'field' }, h('label', null, tr('ADDRESS')), confAddr),
      h('div', { class: 'row' }, h('div', { class: 'field grow' }, h('label', null, tr('NAME')), confName), h('div', { class: 'field grow' }, h('label', null, tr('PASSWORD')), confPass)),
      h('button', { class: 'btn', onclick: makeConfig }, ic('download'), tr('MAKE_BIACONFIG')), confOut,
      h('h3', { style: 'margin-top:18px' }, tr('AGENT_CA')), ...caBox,
      h('h3', { style: 'margin-top:18px' }, tr('REQUESTS_FROM_OTHER_AGENTS')), h('div', { id: 'reqList' }, tr('LOADING')),
      h('h3', { style: 'margin-top:18px' }, tr('OTHER_BIAS')), h('div', { id: 'peerList' }, tr('LOADING')),
      h('h3', { style: 'margin-top:18px' }, tr('ISSUED')), certs));
    const st = h('div', { class: 'kv' }, tr('LOADING'));
    kids.push(h('div', { class: 'card' }, h('h3', null, ic('console'), tr('MACHINE')), st));
    GET('/v1/status').then(s => {
      const up = s.uptime || 0;
      set(st, 
        h('div', null, tr('VERSION')), h('div', null, s.version || me.version),
        h('div', null, tr('SYSTEM')), h('div', null, `${s.arch} · ${s.kernel}`),
        h('div', null, tr('MODEL')), h('div', null, `${s.model} ${s.model_detail || ''}`),
        h('div', null, tr('STATE')), h('div', null, s.state || 'idle'),
        h('div', null, tr('CONTEXT')), h('div', null, `${s.ctx_used} / ${s.ctx_total} tokens · ${s.messages} messages`),
        h('div', null, tr('SPEED')), h('div', null, `${(s.tps || 0).toFixed(1)} tok/s`),
        h('div', null, tr('TOOLS')), h('div', null, String(s.tools)),
        h('div', null, tr('UPTIME')), h('div', null, `${Math.floor(up / 86400)}d ${Math.floor(up % 86400 / 3600)}h ${Math.floor(up % 3600 / 60)}m`),
        h('div', null, tr('ADDRESSES')), h('div', { class: 'mono' }, (s.origins || []).join('  ') || '—'));
    }).catch(e => set(st, e.message));
    setTimeout(() => { loadCerts(); loadRequests(); loadPeers(); }, 0);
  }
  kids.push(h('div', { class: 'card' }, h('h3', null, ic('info'), tr('ABOUT')),
    h('p', { class: 'muted', style: 'margin:0' }, `bia ${me.version || ''} — a machine that boots into an agent. `,
      h('a', { href: '/openapi.yaml', target: '_blank' }, 'OpenAPI'), ' · ', h('a', { href: '/skills/web-console/SKILL.md', target: '_blank' }, 'Skill'), ' · ',
      h('a', { href: '/.well-known/bia.json', target: '_blank' }, 'Discovery'))));
  set(el, ...kids);
}
async function loadCerts() {
  const box = $('#certList');
  if (!box) return;
  try {
    const j = await GET('/v1/pki/certs');
    set(box, h('table', { class: 'certs' },
      h('thead', null, h('tr', null, h('th', null, tr('IDENTITY')), h('th', null, tr('ROLE')), h('th', null, tr('EXPIRES')), h('th', null, tr('STATUS')), h('th'))),
      h('tbody', null, j.certs.map(c => h('tr', null,
        h('td', null, h('b', null, c.identity), c.current ? h('span', { class: 'tag acc', style: 'margin-left:6px' }, tr('THIS_BROWSER')) : null, h('div', { class: 'muted mono', style: 'font-size:11px' }, c.serial),
          // where a certificate bia did not issue by hand came from
          c.via ? h('div', { class: 'muted', style: 'font-size:11px' }, c.via + (c.parent ? ' from ' + c.parent.slice(0, 8) : '') + (c.device ? ' · ' + c.device : '')) : null),
        h('td', null, `${c.role} · ${c.trust}`),
        h('td', null, c.not_after ? new Date(c.not_after * 1000).toLocaleDateString(I18N.locale()) : '—'),
        h('td', null, c.revoked ? h('span', { class: 'tag bad' }, tr('REVOKED')) : c.expired ? h('span', { class: 'tag bad' }, tr('EXPIRED')) : h('span', { class: 'tag ok' }, tr('ACTIVE'))),
        h('td', null, !c.revoked && !c.expired ? h('button', {
          class: 'btn flat danger small', onclick: async () => {
            if (!await confirmBox({ title: tr('REVOKE_IDENTITY', { identity: c.identity }), body: c.current ? tr('THIS_IS_THE_CERTIFICATE_THIS_BROWSER') : tr('THAT_CERTIFICATE_STOPS_WORKING_IMMEDIATELY') }, tr('REVOKE'), true)) return;
            try { await POST('/v1/pki/revoke', { serial: c.serial }); loadCerts(); } catch (e) { toast(e.message, true); }
          },
        }, tr('REVOKE')) : null))))));
  } catch (e) { set(box, e.message); }
}
async function loadRequests() {
  const box = $('#reqList');
  if (!box) return;
  try {
    const j = await GET('/v1/pki/requests');
    // new requests on/off: off refuses them at once (against a flood); waiting ones stay
    const cb = h('input', { type: 'checkbox', checked: j.open !== false });
    cb.onchange = async () => {
      try { await POST('/v1/pki/requests-open', { open: cb.checked }); } catch (e) { toast(e.message, true); }
      loadRequests();
    };
    const toggle = h('div', { class: 'setrow' },
      h('div', { class: 'grow' }, tr('TAKE_NEW_CERTIFICATE_REQUESTS'),
        h('div', { class: 'muted', style: 'font-size:12px' }, j.open === false ? tr('NEW_REQUESTS_ARE_REFUSED_AT_ONCE') : tr('TURN_OFF_TO_REFUSE_NEW_REQUESTS'))),
      h('label', { class: 'switch' }, cb, h('span')));
    const live = j.requests.filter(r => r.status === 'pending' || r.status === 'approved');
    const old = j.requests.filter(r => !live.includes(r)).slice(0, 10);
    if (!live.length && !old.length) { set(box, toggle, h('p', { class: 'muted' }, j.open === false ? tr('NO_CERTIFICATE_REQUESTS') : tr('NONE_ANOTHER_AGENT_CAN_ASK_WITH'))); return; }
    const tag = { pending: 'acc', approved: 'ok', issued: 'ok', denied: 'bad', expired: 'bad' };
    const decide = (r, verb) => async () => {
      if (verb === 'approve' && !await confirmBox({ title: tr('LET_IN', { identity: r.identity }), body: tr('IT_GETS_A_NORMAL_TRUST_CERTIFICATE') }, tr('APPROVE'))) return;
      try { await POST(`/v1/pki/requests/${r.id}/${verb}`, {}); loadRequests(); loadCerts(); } catch (e) { toast(e.message, true); }
    };
    set(box, toggle, h('table', { class: 'certs' },
      h('thead', null, h('tr', null, h('th', null, tr('IDENTITY')), h('th', null, tr('ASKED')), h('th', null, tr('STATUS')), h('th'))),
      h('tbody', null, [...live, ...old].map(r => h('tr', null,
        h('td', null, h('b', null, r.identity), tr('ROLE_SUFFIX', { role: r.role }), h('div', { class: 'muted mono', style: 'font-size:11px' }, `${r.id.slice(0, 8)} · from IP ${r.source || '?'}`),
          r.peer_url ? h('div', { class: 'muted', style: 'font-size:12px' }, h('span', { class: 'tag acc' }, tr('MUTUAL')), tr('A_BIA_AT_APPROVING_OPENS_A', { peer_url: r.peer_url })) : null,
          r.note ? h('div', { class: 'muted', style: 'font-size:12px' }, tr('QUOTED_NOTE', { note: r.note })) : null),
        h('td', null, new Date(r.created * 1000).toLocaleString(I18N.locale())),
        h('td', null, h('span', { class: 'tag ' + (tag[r.status] || '') }, r.status)),
        h('td', null, r.status === 'pending' ? h('div', { class: 'row' },
          h('button', { class: 'btn small', onclick: decide(r, 'approve') }, tr('APPROVE')),
          h('button', { class: 'btn flat danger small', onclick: decide(r, 'deny') }, tr('DENY'))) : null))))));
  } catch (e) { set(box, e.message); }
}
async function loadPeers() {
  const box = $('#peerList');
  if (!box) return;
  try {
    const j = await GET('/v1/peers');
    if (!j.peers.length) { set(box, h('p', { class: 'muted' }, tr('NONE_THIS_BIA_IS_TO_OTHERS', { me: j.me }))); return; }
    const act = (p, action) => async () => {
      if (action === 'ban' && !await confirmBox({ title: tr('BLOCK_PEER', { name: p.name }), body: tr('ITS_LINKS_AND_MESSAGES_ARE_REFUSED') }, tr('BLOCK'), true)) return;
      try { await POST('/v1/peers/action', { action, peer: p.name }); loadPeers(); } catch (e) { toast(e.message, true); }
    };
    set(box, h('table', { class: 'certs' },
      h('thead', null, h('tr', null, h('th', null, 'bia'), h('th', null, tr('LINK')), h('th'))),
      h('tbody', null, j.peers.map(p => {
        const l = p.link || {};
        const tag = p.status !== 'active' ? h('span', { class: 'tag' }, p.status)
          : l.online ? h('span', { class: 'tag ok' }, tr('PEER_ONLINE')) : l.banned_by ? h('span', { class: 'tag bad' }, tr('BLOCKED')) : h('span', { class: 'tag' }, tr('OFFLINE'));
        const btns = p.status !== 'active' ? null : l.banned_by
          ? h('button', { class: 'btn small', onclick: act(p, 'unban') }, tr('UNBLOCK'))
          : h('div', { class: 'row' },
            l.online ? h('button', { class: 'btn flat small', onclick: act(p, 'disconnect') }, tr('DISCONNECT')) : h('button', { class: 'btn small', onclick: act(p, 'connect') }, tr('CONNECT')),
            h('button', { class: 'btn flat danger small', onclick: act(p, 'ban') }, tr('BLOCK')));
        return h('tr', null,
          h('td', null, h('b', null, p.name), h('div', { class: 'muted mono', style: 'font-size:11px' }, p.url)),
          h('td', null, tag, h('div', { class: 'muted', style: 'font-size:12px' }, l.state || ''),
            ...(l.transfers || []).map(t => h('div', { class: 'muted', style: 'font-size:12px' }, t))),
          h('td', null, btns));
      }))));
  } catch (e) { set(box, e.message); }
}
async function renewCert() {
  if (!await confirmBox({ title: tr('RENEW_CERTIFICATE'), body: tr('THIS_BROWSER_MAKES_A_NEW_KEY') }, tr('RENEW'))) return;
  try {
    const { csr, key } = await BiaPki.makeCsr(S.me.identity, { extractable: false });
    const r = await http('POST', '/v1/pki/renew', { csr }, true);
    if (!r.ok) throw new Error(await r.text());
    const chain = BiaPki.pemCerts(await r.text()).map(BiaKeys.b64u);
    const old = await BiaKeys.current();
    await BiaKeys.save(Object.assign({}, old || {}, { key: key.privateKey, chain, identity: S.me.identity, serial: r.headers.get('X-Bia-Serial') || '', not_after: Number(r.headers.get('X-Bia-Not-After') || 0) }));
    await BiaKeys.signin();
    toast(tr('RENEWED_THIS_BROWSER_SIGNS_IN_WITH'));
    setTimeout(() => location.reload(), 1200);
  } catch (e) { toast(e.message, true); }
}

// global shortcuts
document.addEventListener('keydown', e => {
  if ((e.ctrlKey || e.metaKey) && e.key === 'k') { e.preventDefault(); const s = $('#gsearch'); if (s) { s.focus(); s.select(); } }
  if (e.key === 'Escape' && S.selecting && !document.querySelector('.modal-back')) setSelecting(false);
});

// ---- live calls (WebSocket /v1/call: 16 kHz s16 mono up, bia's speech down) ----
const CALL = { ws: null };
const CALL_WORKLETS = `
class Cap extends AudioWorkletProcessor {
  constructor() { super(); this.step = sampleRate / 16000; this.next = this.step; this.pos = 0; this.sum = 0; this.cnt = 0; this.buf = new Int16Array(320); this.n = 0; }
  process(inputs) {
    const ch = inputs[0] && inputs[0][0];
    if (!ch) return true;
    for (let k = 0; k < ch.length; k++) {
      this.sum += ch[k]; this.cnt++; this.pos++;
      if (this.pos >= this.next) {
        this.next += this.step;
        const v = this.sum / this.cnt; this.sum = 0; this.cnt = 0;
        this.buf[this.n++] = Math.max(-32768, Math.min(32767, Math.round(v * 32767)));
        if (this.n === 320) { this.port.postMessage(this.buf.buffer, [this.buf.buffer]); this.buf = new Int16Array(320); this.n = 0; }
      }
    }
    return true;
  }
}
registerProcessor('bia-cap', Cap);
class Play extends AudioWorkletProcessor {
  constructor() {
    super(); this.q = []; this.off = 0; this.busy = false;
    this.port.onmessage = e => {
      if (e.data === 'clear') { this.q = []; this.off = 0; this.busy = false; }
      else if (e.data === 'check') { if (!this.q.length) this.port.postMessage('drained'); }
      else { this.q.push(e.data); this.busy = true; }
    };
  }
  process(_, outputs) {
    const out = outputs[0][0]; let i = 0;
    while (i < out.length && this.q.length) {
      const b = this.q[0]; const n = Math.min(out.length - i, b.length - this.off);
      out.set(b.subarray(this.off, this.off + n), i); i += n; this.off += n;
      if (this.off >= b.length) { this.q.shift(); this.off = 0; }
    }
    for (; i < out.length; i++) out[i] = 0;
    if (this.busy && !this.q.length) { this.busy = false; this.port.postMessage('drained'); }
    return true;
  }
}
registerProcessor('bia-play', Play);`;

function pcmTo(rate, pcm, to) {
  const n = Math.max(1, Math.floor(pcm.length * to / rate));
  const out = new Float32Array(n);
  const r = rate / to;
  for (let i = 0; i < n; i++) {
    const p = i * r, j = Math.floor(p), f = p - j;
    const a = pcm[j] || 0, b = pcm[j + 1] !== undefined ? pcm[j + 1] : a;
    out[i] = (a + (b - a) * f) / 32768;
  }
  return out;
}

async function startCall(chat, ringId) {
  if (CALL.ws) { toast(tr('ALREADY_IN_A_CALL'), true); return; }
  if (!navigator.mediaDevices || !window.AudioWorkletNode) { toast(tr('CALLS_ARE_NOT_SUPPORTED_IN_THIS'), true); return; }
  let stream;
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true, channelCount: 1 } });
  } catch (e) {
    toast(tr('MICROPHONE', { why: e.message || e.name }), true);
    if (ringId) act('call_decline', { chat, id: ringId }).catch(() => {});
    return;
  }
  const ctx = new AudioContext();
  try {
    await ctx.audioWorklet.addModule(URL.createObjectURL(new Blob([CALL_WORKLETS], { type: 'text/javascript' })));
  } catch (e) {
    stream.getTracks().forEach(t => t.stop()); ctx.close();
    toast(tr('AUDIO', { why: e.message }), true); return;
  }
  const cap = new AudioWorkletNode(ctx, 'bia-cap');
  const play = new AudioWorkletNode(ctx, 'bia-play', { outputChannelCount: [1] });
  const sink = ctx.createGain(); sink.gain.value = 0;   // keeps the capture worklet running
  ctx.createMediaStreamSource(stream).connect(cap);
  cap.connect(sink).connect(ctx.destination);
  play.connect(ctx.destination);
  const proto = location.protocol === 'https:' ? 'wss' : 'ws';
  const ws = new WebSocket(`${proto}://${location.host}/v1/call?chat=${encodeURIComponent(chat)}${ringId ? '&ring=' + encodeURIComponent(ringId) : ''}`);
  ws.binaryType = 'arraybuffer';
  Object.assign(CALL, { ws, ctx, stream, cap, play, chat, gen: 0, sayEnd: -1, muted: false, t0: 0, state: 'connecting', lines: [] });
  cap.port.onmessage = e => {
    if (ws.readyState !== 1) return;
    // muted: keep the stream alive with silence
    ws.send(CALL.muted ? new Int16Array(320).buffer : e.data);
  };
  play.port.onmessage = e => {
    if (e.data === 'drained' && CALL.sayEnd === CALL.gen && CALL.ws === ws) {
      ws.send(JSON.stringify({ t: 'played', gen: CALL.gen }));
      CALL.sayEnd = -1; setCallState('listening');
    }
  };
  ws.onmessage = e => {
    if (typeof e.data !== 'string') {
      const dv = new DataView(e.data);
      const gen = dv.getUint32(0, true), rate = dv.getUint32(4, true);
      if (gen !== (CALL.gen >>> 0)) return;
      play.port.postMessage(pcmTo(rate, new Int16Array(e.data, 8), ctx.sampleRate));
      setCallState('speaking');
      return;
    }
    let v; try { v = JSON.parse(e.data); } catch { return; }
    switch (v.t) {
      // bia is getting ready (its speech loads) and answers: ringing until then
      case 'ringing': CALL.ringText = v.text || ''; setCallState('ringing'); break;
      case 'ready': CALL.t0 = Date.now(); setCallState('listening'); break;
      case 'say': CALL.gen = v.gen; CALL.sayEnd = -1; play.port.postMessage('clear'); addCaption('bia', v.text); break;
      case 'say_end': if (v.gen === CALL.gen) { CALL.sayEnd = v.gen; play.port.postMessage('check'); } break;
      case 'stop': CALL.gen = v.gen; CALL.sayEnd = -1; play.port.postMessage('clear'); setCallState('listening'); break;
      case 'caption': addCaption('you', v.text); break;
      case 'end': endCall(v.reason); break;
    }
  };
  ws.onclose = () => endCall();
  ws.onerror = () => endCall('connection failed');
  showCallUI(chat);
}

function endCall(reason) {
  if (!CALL.ws) return;
  const { ws, ctx, stream } = CALL;
  CALL.ws = null;
  try { if (ws.readyState === 1) ws.send(JSON.stringify({ t: 'hangup' })); ws.close(); } catch {}
  stream.getTracks().forEach(t => t.stop());
  ctx.close().catch(() => {});
  clearInterval(CALL.timer);
  if (CALL.el) CALL.el.remove();
  CALL.el = null;
  if (reason && reason !== 'they hung up') toast(tr('CALL_ENDED', { why: reason }));
}

function setCallState(s) {
  CALL.state = s;
  const el = CALL.el && CALL.el.querySelector('.call-state');
  if (el) el.textContent = { connecting: tr('CONNECTING_SHORT'), ringing: CALL.ringText || tr('RINGING'), listening: 'listening', speaking: tr('BIA_IS_SPEAKING') }[s] || s;
  if (CALL.el) CALL.el.classList.toggle('speaking', s === 'speaking');
}

function addCaption(who, text) {
  if (!CALL.el || !text) return;
  const box = CALL.el.querySelector('.call-caps');
  box.appendChild(h('div', { class: 'cap ' + (who === 'bia' ? 'bia' : 'me') }, h('b', {}, who === 'bia' ? 'bia' : tr('YOU')), ' ', text));
  while (box.children.length > 8) box.firstChild.remove();
  box.scrollTop = box.scrollHeight;
}

function showCallUI(chat) {
  const c = S.chats.get(chat) || { title: chatTitle(chat) };
  const time = h('span', { class: 'call-time' }, '0:00');
  const muteBtn = h('button', { class: 'call-btn', title: tr('MUTE') }, ic('mic'));
  muteBtn.onclick = () => {
    CALL.muted = !CALL.muted;
    set(muteBtn, ic(CALL.muted ? 'micOff' : 'mic'));
    muteBtn.classList.toggle('on', CALL.muted);
    if (CALL.ws && CALL.ws.readyState === 1) CALL.ws.send(JSON.stringify({ t: 'mute', on: CALL.muted }));
  };
  const hang = h('button', { class: 'call-btn hang', title: tr('HANG_UP'), onclick: () => endCall() }, ic('phoneOff'));
  CALL.el = h('div', { class: 'callbox' },
    h('div', { class: 'call-head' },
      biaImg({ class: 'call-ava' }),
      h('div', { class: 'grow' }, h('div', { class: 'call-title ellipsis' }, 'bia · ' + c.title), h('div', { class: 'call-sub' }, h('span', { class: 'call-state' }, tr('CONNECTING_SHORT')), ' · ', time))),
    h('div', { class: 'call-caps' }),
    h('div', { class: 'call-ctl' }, muteBtn, hang));
  document.body.appendChild(CALL.el);
  CALL.timer = setInterval(() => { if (CALL.t0) time.textContent = fmtDur((Date.now() - CALL.t0) / 1000); }, 500);
}

// bia calls you: incoming-call screen with a ringtone
const RING = { el: null, ctx: null, timer: null };
function ringTone() {
  try {
    const ctx = new AudioContext(); RING.ctx = ctx;
    const beep = () => {
      if (RING.ctx !== ctx) return;
      [440, 480].forEach(f => {
        const o = ctx.createOscillator(), g = ctx.createGain();
        o.frequency.value = f; g.gain.value = 0.06;
        o.connect(g).connect(ctx.destination); o.start(); o.stop(ctx.currentTime + 1.6);
      });
    };
    beep(); RING.timer = setInterval(beep, 4000);
  } catch {}
}
function stopRing() {
  clearInterval(RING.timer);
  if (RING.ctx) { RING.ctx.close().catch(() => {}); RING.ctx = null; }
  if (RING.el) { RING.el.remove(); RING.el = null; }
}
function showRing(v) {
  stopRing();
  if (CALL.ws) return;
  const c = S.chats.get(v.chat) || { title: chatTitle(v.chat) };
  RING.chat = v.chat;
  RING.el = h('div', { class: 'callbox ringing' },
    h('div', { class: 'call-head' },
      biaImg({ class: 'call-ava' }),
      h('div', { class: 'grow' }, h('div', { class: 'call-title' }, tr('BIA_IS_CALLING')), h('div', { class: 'call-sub' }, c.title))),
    h('div', { class: 'call-ctl' },
      h('button', { class: 'call-btn hang', title: tr('DECLINE'), onclick: () => { stopRing(); act('call_decline', { chat: v.chat, id: v.id }).catch(() => {}); } }, ic('phoneOff')),
      h('button', { class: 'call-btn accept', title: tr('ANSWER'), onclick: () => { stopRing(); go('chat/' + v.chat); startCall(v.chat, v.id); } }, ic('phone'))));
  document.body.appendChild(RING.el);
  ringTone();
  if (!isActive() && !NOTIF.sub) showNote(tr('BIA_IS_CALLING_TITLE'), tr('OPEN_THE_CHAT_TO_ANSWER'), 'ring-' + v.chat, 'chat/' + v.chat, true);
}
