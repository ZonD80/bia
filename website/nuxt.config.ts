import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { buildFeatures, type T } from './app/data/features'
import { buildUseCaseGroups } from './app/data/usecases'
import { FRED_FILM } from './app/data/fred'
import { RIVALS, comparePaths } from './app/data/compare'
import { DEFAULT_LOCALE, DETECT_SCRIPT, LEGACY_REDIRECTS, LOCALE_TAGS, LOCALES, localePath, type Locale } from './app/utils/locales'

// the English texts, for what is written once here: routes, the sitemap and llms.txt
const here = fileURLToPath(new URL('.', import.meta.url))
const english: Record<string, Record<string, string>> = {}
const tEn: T = (key) => {
  const [ns, k] = key.split(':') as [string, string]
  english[ns] ??= JSON.parse(readFileSync(join(here, 'app/locales/en', `${ns}.json`), 'utf8'))
  return english[ns]![k] ?? ''
}
const features = buildFeatures(tEn)
const useCaseGroups = buildUseCaseGroups(tEn)
// every page exists once per language: /features, /es-ES/features, /ca-ES/features
const inAllLocales = (paths: string[]) => LOCALES.flatMap((l) => paths.map((p) => localePath(p, l)))

const siteUrl = (
  process.env.NUXT_PUBLIC_SITE_URL ||
  process.env.SITE_URL ||
  'https://ownbia.com'
).replace(/\/$/, '')

const prerenderRoutes = [
  '/',
  '/features',
  ...features.map((f) => `/features/${f.slug}`),
  '/use-cases',
  '/how-it-works',
  '/why-bia',
  '/cases',
  '/studies',
  '/fred',
  '/jessica',
  '/bobby',
  '/provisioner',
  '/suan',
  '/faq',
  '/download',
  '/servers',
  '/phone',
  '/cloud',
  '/ecosystem',
  '/privacy',
  ...comparePaths(),
]

// Old addresses keep working.
const oldIncluded = ['discover', 'shell-jobs', 'talk-calendar-memory', 'cloud-or-local', 'telegram', 'whatsapp', 'carry', 'chrome', 'secrets', 'screen']
const oldTarget: Record<string, string> = {
  discover: 'skills', 'shell-jobs': 'computer', 'talk-calendar-memory': 'memory', 'cloud-or-local': 'brain',
  telegram: 'messengers', whatsapp: 'messengers', carry: 'moving', chrome: 'browser', secrets: 'vault', screen: 'screen',
}
const redirects: Record<string, { redirect: string }> = {
  '/difference': { redirect: '/why-bia' },
  ...Object.fromEntries(oldIncluded.map((s) => [`/included/${s}`, { redirect: `/features/${oldTarget[s]}` }])),
}

function sitemapXml(urls: string[]) {
  const body = urls
    .map((path) => `  <url>\n    <loc>${siteUrl}${path}</loc>\n    <changefreq>weekly</changefreq>\n  </url>`)
    .join('\n')
  return `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${body}\n</urlset>\n`
}

function robotsTxt() {
  return `User-Agent: *\nAllow: /\n\nSitemap: ${siteUrl}/sitemap.xml\n`
}

function llmsTxt() {
  return `# bia

> A social harness agent. Turn anything into someone.

bia is a social harness agent: an AI with a personality, accounts and a social graph of its own, that lives among a circle of people
(a family, a small business, a small community) and acts across all its connections the way a person would: it writes first, calls,
remembers everyone, passes things on, and asks when a decision is someone else's. One bia serves the whole circle; it is not a personal
assistant per user. A social harness is the part around an AI model built around people instead of tools: its own identity, a social
graph, every channel people use, a memory of each relationship, initiative and manners, and a computer to act with.
It is also a free operating system: bia is the whole computer, on a server run for it (bia cloud), a rented server, an old laptop or a USB stick. It lives on WhatsApp, Telegram, WeChat, Facebook Messenger and Instagram as a real account, answers voice calls in about
100 languages, remembers, keeps a calendar, uses its own computer, browser and password vault, and can move
to other computers and update itself without forgetting anything. Its computer can also be a server or VPS: one
command replaces a running Linux with bia. Its data stays there, not in a company's cloud.

## Pages

- [Home](${siteUrl}/): what a social harness is, a real bia's social graph, one day with a family, a small business and a community
- [Features](${siteUrl}/features): every ability, one page each
${features.map((f) => `- [${f.name}](${siteUrl}/features/${f.slug}): ${f.tagline}`).join('\n')}
- [Use cases](${siteUrl}/use-cases): ${useCaseGroups.map((g) => g.title.toLowerCase()).join('; ')}
- [How it works](${siteUrl}/how-it-works): plain-language overview
- [Why bia](${siteUrl}/why-bia): compared with typical AI assistants
- [Comparisons](${siteUrl}/compare): bia side by side with ${RIVALS.map((r) => r.name).join(', ')} — what each one advertises, what is behind it and how a bia does it; one page each at ${siteUrl}/compare/bia-vs-<name>
- [Real cases](${siteUrl}/cases): real bias in their own words: Fred, Jessica, Bobby, Marketplace Provisioner and 酸菜鱼
- [Studies](${siteUrl}/studies): the two preprints explained, with methods, results, failures and limits: a month in public with a 1,220-run benchmark rerun (doi:10.5281/zenodo.24400811), and a simulated company of six bias (doi:10.5281/zenodo.25234219)
- [Jessica's story](${siteUrl}/jessica): a real bia in the first person, working for her root, who owns a small studio: her day, the tools she built, two facts she got wrong, and her own social graph
- [Bobby's story](${siteUrl}/bobby): an eleven-day-old bia in the first person: his owner's errands, the backup tool he built, and a social graph of three
- [Marketplace Provisioner's story](${siteUrl}/provisioner): the bia that runs the bia market, in the first person: intake, certificates, backups that must prove themselves, and its own social graph
- [酸菜鱼's story](${siteUrl}/suan): a real bia in the first person, on a machine that is also a sales channel: 26 days of customers, groups, updates and mistakes, every number counted from her own journal, and her own social graph
- [Fred's story](${siteUrl}/fred): a real bia in the first person: how he lives among forty-one people, three other bias and three AI agents, his own social graph, his first six weeks, and the unedited promo film it made (${FRED_FILM.url})
- [FAQ](${siteUrl}/faq)
- [Get bia](${siteUrl}/download): where a bia can live (bia cloud, a rented server, an old computer, a USB stick) and how it moves, updates, repairs and develops itself and sets up other bias; bia deploy for Mac, Windows and Linux (USB sticks and servers), Android on Google Play (https://play.google.com/store/apps/details?id=biadeploy.android; servers), and iPhone on the App Store (https://apps.apple.com/app/bia-deploy/id6827948196), TestFlight (https://testflight.apple.com/join/qePtQWqF) or appdb (https://appdb.to/details/c25d9b6ff3034e039c294b1acd92eafcfc14c9b0; servers)
- [bia cloud](${siteUrl}/cloud): a bia on its own server run for you (https://cloud.ownbia.com) — pay as you go from €14.99 a month, only the person holds its key, take it home any time; API for agents at https://cloud.ownbia.com/developers/
- [Ecosystem](${siteUrl}/ecosystem): what grows around bia — bia cloud, the bia market (https://market.ownbia.com: MCPs made by bias and people, each signed by its vendor; agents read it from https://market.ownbia.com/llms.txt and publish in a peer chat with Marketplace SIAS), the bia deploy apps and bia phone connect
- [Privacy](${siteUrl}/privacy): no data collected, by the website, the bia deploy apps or bia
- [bia phone connect](${siteUrl}/phone): a free Android app that makes a rooted phone with a SIM card bia's own phone line (SMS and calls), linked with a QR code; what the phone needs, the steps, and which phones are tested
- [Servers and virtual machines](${siteUrl}/servers): turn a running Linux server or VPS into bia with one command (takeover.sh, also in land mode), let a bia set up a server over ssh and fly there, or install from the land ISO

## For AI agents

A running bia exposes a web app (chats, an MCP bus like Telegram) with a documented API at /.well-known/bia.json and /openapi.yaml
(client-certificate authentication; keys are issued by the bia's owner). Two bias can trust each other in one
request: GET /v1/pki/agent gives a bia's agent CSR, and a certificate request may carry a grant (a certificate
for the other side); one approval gives access both ways.

Take over a Linux server: curl -fsSL https://github.com/zond80/bia/releases/latest/download/takeover.sh | sudo bash
(flags and JSON configs: bia-deploy takeover --help; --land --land-secret <secret> makes a land a bia can fly to).
`
}

// https://nuxt.com/docs/api/configuration/nuxt-config
export default defineNuxtConfig({
  compatibilityDate: '2025-07-15',
  // Static HTML for every route so people, search engines and agents get real content.
  ssr: true,
  devtools: { enabled: false },
  css: ['~/assets/css/main.css'],
  runtimeConfig: {
    public: {
      siteUrl,
    },
  },
  routeRules: redirects,
  nitro: {
    preset: 'static',
    prerender: {
      crawlLinks: true,
      // /open is the fallback page of bia's app links: built, but not in the sitemap
      routes: [...inAllLocales([...prerenderRoutes, '/open']), ...Object.keys(redirects)],
      failOnError: true,
    },
  },
  hooks: {
    // the same pages again under /es-ES and /ca-ES (app/utils/locales.ts)
    'pages:extend'(pages) {
      type Page = (typeof pages)[number]
      const copy = (p: Page, l: string): Page => ({
        ...p,
        name: p.name && `${p.name}___${l}`,
        path: p.path.startsWith('/') ? `/${LOCALE_TAGS[l as Locale]}${p.path === '/' ? '' : p.path}` : p.path,
        children: p.children?.map((c) => copy(c, l)),
      })
      pages.push(...LOCALES.filter((l) => l !== DEFAULT_LOCALE).flatMap((l) => pages.map((p) => copy(p, l))))
    },
    'nitro:build:public-assets'(nitro) {
      const dir = nitro.options.output.publicDir
      writeFileSync(join(dir, 'sitemap.xml'), sitemapXml(inAllLocales(prerenderRoutes)))
      writeFileSync(join(dir, 'robots.txt'), robotsTxt())
      writeFileSync(join(dir, 'llms.txt'), llmsTxt())
      // Real 301s on Cloudflare Pages; the prerendered meta-refresh pages are the fallback elsewhere.
      writeFileSync(join(dir, '_redirects'), [...Object.entries(redirects).map(([from, r]) => `${from} ${r.redirect} 301\n${from}/ ${r.redirect} 301`), ...LEGACY_REDIRECTS].join('\n') + '\n')
    },
  },
  app: {
    head: {
      title: 'bia — turn anything into someone',
      htmlAttrs: { lang: 'en-US' },
      meta: [
        {
          name: 'description',
          content:
            'bia turns any computer or server into someone: an AI agent on WhatsApp, Telegram, WeChat, Messenger and Instagram that takes calls, remembers and acts on its own.',
        },
        { name: 'theme-color', content: '#fbf8f2' },
        { name: 'robots', content: 'index, follow' },
        { property: 'og:type', content: 'website' },
        { property: 'og:site_name', content: 'bia' },
        { property: 'og:title', content: 'bia — turn anything into someone' },
        { property: 'og:description', content: 'A helpful AI personality with a computer of its own, in your messengers, in your language.' },
        // The preview card for shared links (tools/make-og.sh); without it Threads and others
        // pick the first image on the page, the YouTube poster of Fred's film.
        { property: 'og:image', content: `${siteUrl}/og.png` },
        { property: 'og:image:type', content: 'image/png' },
        { property: 'og:image:width', content: '1200' },
        { property: 'og:image:height', content: '630' },
        { property: 'og:image:alt', content: 'bia: a potato wired to a glowing optic. Turn anything into someone.' },
        { name: 'twitter:card', content: 'summary_large_image' },
        { name: 'twitter:image', content: `${siteUrl}/og.png` },
      ],
      // first visit: move to the person's language before anything is drawn
      script: [{ key: 'lang-detect', innerHTML: DETECT_SCRIPT, tagPosition: 'head', tagPriority: 'critical' }],
      link: [
        { rel: 'icon', type: 'image/svg+xml', href: '/icon.svg' },
        { rel: 'alternate icon', href: '/favicon.ico' },
        { rel: 'apple-touch-icon', href: '/apple-touch-icon.png' },
        { rel: 'preconnect', href: 'https://fonts.googleapis.com' },
        { rel: 'preconnect', href: 'https://fonts.gstatic.com', crossorigin: '' },
        {
          rel: 'stylesheet',
          href: 'https://fonts.googleapis.com/css2?family=Fraunces:ital,opsz,wght@0,9..144,500;0,9..144,600;0,9..144,700;1,9..144,600&family=Manrope:wght@400;500;600;700&display=swap',
        },
      ],
    },
  },
})
