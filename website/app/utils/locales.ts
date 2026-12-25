// The site's languages. English lives at the root (/pricing); the others under their BCP 47 tag (/es-ES/pricing),
// the same tags bia and bia cloud store. Old addresses (/es/pricing) are moved there by _redirects (LEGACY_REDIRECTS).
// Texts are i18next JSON files in app/locales/<language>/<namespace>.json (see app/plugins/i18n.ts).

export const LOCALES = ['en', 'es', 'ca', 'zh'] as const
export type Locale = (typeof LOCALES)[number]
export const DEFAULT_LOCALE: Locale = 'en'
export const LOCALE_NAMES: Record<Locale, string> = { en: 'English', es: 'Español', ca: 'Català', zh: '简体中文' }
export const OG_LOCALES: Record<Locale, string> = { en: 'en_US', es: 'es_ES', ca: 'ca_ES', zh: 'zh_CN' }
// each language as the BCP 47 tag the cloud stores and the page declares (<html lang>): written for this country
export const LOCALE_TAGS: Record<Locale, string> = { en: 'en-US', es: 'es-ES', ca: 'ca-ES', zh: 'zh-CN' }
// Spanish and Catalan write 17,99 where English and Chinese write 17.99
export const decimalComma = (locale: string) => locale === 'es' || locale === 'ca'
// where a person's own choice of language is kept (localStorage)
export const LOCALE_KEY = 'lang'

// the address prefix of each language but the default: its tag (es-ES)
const TAGGED = LOCALES.filter((l) => l !== DEFAULT_LOCALE)
const PREFIX = new RegExp(`^/(${TAGGED.map((l) => LOCALE_TAGS[l]).join('|')})(?=/|$)`)

/** Lines for Cloudflare's _redirects: the addresses of before the tags (/es/…, /ca/…) and /en-US/… (English
 *  lives at the root) move to where the page is now, for links already out there. */
// The three Claude comparisons became one page (December 2026).
const CLAUDE_PAGES = ['', ...LOCALES.filter((l) => l !== DEFAULT_LOCALE).map((l) => `/${LOCALE_TAGS[l]}`)].flatMap((p) =>
  ['claude-chat', 'claude-cowork', 'claude-tag'].flatMap((id) => ['', '/'].map((end) => `${p}/compare/bia-vs-${id}${end} ${p}/compare/bia-vs-claude/ 301`)),
)

export const LEGACY_REDIRECTS: string[] = [
  ...CLAUDE_PAGES,
  ...TAGGED.flatMap((l) => [`/${l} /${LOCALE_TAGS[l]}/ 301`, `/${l}/* /${LOCALE_TAGS[l]}/:splat 301`]),
  `/${LOCALE_TAGS[DEFAULT_LOCALE]} / 301`,
  `/${LOCALE_TAGS[DEFAULT_LOCALE]}/* /:splat 301`,
]

/** The language a path is written in: /es-ES/pricing → es, /pricing → en. */
export function localeOf(path: string): Locale {
  const tag = PREFIX.exec(path)?.[1]
  return TAGGED.find((l) => LOCALE_TAGS[l] === tag) || DEFAULT_LOCALE
}

/** The path without its language: /es-ES/pricing → /pricing, /es-ES → /. */
export function stripLocale(path: string): string {
  return path.replace(PREFIX, '').replace(/^(?=$|[?#])/, '/')
}

/** A site path in a language: ('/pricing#byok', 'es') → /es-ES/pricing#byok. Other addresses pass through. */
export function localePath(path: string, locale: Locale): string {
  if (!path.startsWith('/') || path.startsWith('//')) return path
  const bare = stripLocale(path)
  return locale === DEFAULT_LOCALE ? bare : `/${LOCALE_TAGS[locale]}${bare}`
}

// Runs in the <head> before anything is drawn: a first visit to an English address moves to the
// person's language, when the site has it. Their own choice (the language menu) wins over the
// browser's languages; an address that already names a language is left alone.
export const DETECT_SCRIPT = `(function(){try{var M=${JSON.stringify(Object.fromEntries(TAGGED.map((l) => [l, LOCALE_TAGS[l]])))},T=[],p=location.pathname;for(var k in M)T.push(M[k]);if(/\\.[a-z0-9]+$/i.test(p)||new RegExp('^/('+T.join('|')+')(/|$)').test(p))return;var s=localStorage.getItem('${LOCALE_KEY}'),c=s?[s]:(navigator.languages||[navigator.language||'']);for(var i=0;i<c.length;i++){var l=String(c[i]).toLowerCase().split('-')[0];if(l==='${DEFAULT_LOCALE}')return;if(M[l]){location.replace('/'+M[l]+p+location.search+location.hash);return}}}catch(e){}})()`

/** A date as the language writes it: ('2026-10-28', 'es') → 28 de octubre de 2026. */
export function longDate(iso: string, locale: Locale): string {
  return new Intl.DateTimeFormat(locale === 'en' ? 'en-GB' : locale, { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' }).format(new Date(iso))
}
