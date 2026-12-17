// The web app's languages: English, Spanish, Catalan. Texts are looked up by key:
// tr('OPEN') is "Open" (i18n-en.js), "Abrir" (i18n-es.js), "Obre" (i18n-ca.js); a key missing in a
// language falls back to English. Values go in {name} placeholders: tr('SIGNED_IN_AS', { id }).
//
// Which language: signed in, the person's own from bia's addressbook (whoami.lang), else this
// browser's, else bia's own; not signed in, the one chosen in the page's selector, else the
// browser's, else bia's own (bootstrap.lang).
'use strict';
(function () {
  const LANGS = { en: 'English', es: 'Español', ca: 'Català' };
  const TAGS = { en: 'en-US', es: 'es-ES', ca: 'ca-ES' };
  const KEY = 'bia.lang';
  const D = (window.BIA_I18N = window.BIA_I18N || {}); // i18n-es.js and i18n-ca.js fill it
  let lang = 'en';

  const known = l => { const c = String(l || '').toLowerCase().split(/[-_]/)[0]; return LANGS[c] ? c : ''; };
  const browser = () => { for (const l of navigator.languages || [navigator.language]) { const k = known(l); if (k) return k; } return ''; };
  const chosen = () => { try { return known(localStorage.getItem(KEY)); } catch { return ''; } };

  // the language now in use, for the app's other pages in this tab (the display frame)
  const NOW = 'bia.lang.now';
  const now = () => { try { return known(sessionStorage.getItem(NOW)); } catch { return ''; } };
  function use(l) {
    lang = known(l) || 'en';
    document.documentElement.lang = TAGS[lang] || lang; // the BCP 47 tag, as bia and its sites use
    try { sessionStorage.setItem(NOW, lang); } catch {}
  }

  function t(text, vars) {
    let s = (D[lang] && D[lang][text]) || (D.en && D.en[text]) || text;
    if (vars) s = s.replace(/\{(\w+)\}/g, (m, k) => (vars[k] === undefined ? m : String(vars[k])));
    return s;
  }

  window.tr = t; // tr('KEY'): `t` is a common local name in the app
  window.I18N = {
    LANGS,
    get lang() { return lang; },
    /** Not signed in: the selector's choice, the browser's, bia's own. */
    guest(biaLang) { use(chosen() || browser() || known(biaLang) || 'en'); },
    /** Signed in: the person's own (addressbook), the browser's, bia's own. */
    person(own, biaLang) { use(known(own) || browser() || known(biaLang) || 'en'); },
    /** The language menu for the sign-in page: the choice is kept for the next visits. */
    selector(onChange) {
      const sel = document.createElement('select');
      sel.className = 'lang-select';
      sel.setAttribute('aria-label', t('LANGUAGE'));
      for (const [code, name] of Object.entries(LANGS)) {
        const o = document.createElement('option');
        o.value = code; o.textContent = name; o.selected = code === lang;
        sel.appendChild(o);
      }
      sel.onchange = () => {
        try { localStorage.setItem(KEY, sel.value); } catch {}
        use(sel.value);
        if (onChange) onChange(sel.value);
      };
      return sel;
    },
    /** A date/time in the app's language. */
    locale() { return { es: 'es-ES', ca: 'ca-ES' }[lang]; },
  };
  use(now() || chosen() || browser() || 'en');
})();
