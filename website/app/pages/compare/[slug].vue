<template>
  <main v-if="rival">
    <section class="page-hero">
      <div class="container">
        <nav class="crumbs" :aria-label="$t('compare:breadcrumb')">
          <NuxtLink :to="$lp('/')">{{ $t('compare:home') }}</NuxtLink><span aria-hidden="true">/</span>
          <NuxtLink :to="$lp('/compare')">{{ $t('compare:comparisons') }}</NuxtLink><span aria-hidden="true">/</span>
          <span>{{ name }}</span>
        </nav>
        <span class="eyebrow">{{ $t(`${k}.kind`) }}<template v-if="maker !== name"> · {{ maker }}</template></span>
        <h1 class="vs-title"><span class="vs-title__bia">bia</span> <span class="vs-title__vs">vs</span> {{ name }}</h1>
        <p class="section-lead">{{ $t(`${k}.tagline`) }}</p>
      </div>
    </section>

    <section class="section">
      <div class="container vs-top">
        <div>
          <h2 class="section-title">{{ $t('compare:honest') }}</h2>
          <p class="vs-summary">{{ $t(`${k}.summary`) }}</p>
        </div>
        <aside class="vs-edges" :aria-label="$t('compare:why_title')">
          <h2>{{ $t('compare:why_title') }}</h2>
          <div v-for="e in EDGES" :key="e.id" class="edge">
            <span class="edge__ico"><AppIcon :name="e.icon" size="1.25rem" /></span>
            <div>
              <h3>{{ $t(`compare:pillar_${e.id}_t`) }}</h3>
              <p>{{ $t(`${k}.${e.id}`) }}</p>
            </div>
          </div>
        </aside>
      </div>
    </section>

    <section class="section section--tint">
      <div class="container">
        <h2 class="section-title">{{ $t('compare:table_title') }}</h2>
        <p class="section-lead">{{ $t('compare:table_lead', { name }) }}</p>
        <div class="side-wrap" tabindex="0" role="region" :aria-label="$t('compare:table_title')">
          <table class="side">
            <thead>
              <tr>
                <th scope="col">{{ $t('compare:feature') }}</th>
                <th scope="col" class="side__bia">bia</th>
                <th scope="col">{{ name }}</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="row in ROWS" :key="row">
                <th scope="row">{{ $t(`compare:row_${row}`) }}</th>
                <td class="side__bia">{{ $t(`compare:bia_${row}`, vars) }}</td>
                <td>{{ $t(`${k}.c_${row}`, vars) }}</td>
              </tr>
            </tbody>
          </table>
        </div>
        <h3 class="glance">{{ $t('compare:matrix_title') }}</h3>
        <CompareMarks :rows="[rival]" />
        <p class="cmp-note">{{ $t('compare:matrix_note') }}</p>
      </div>
    </section>

    <section class="section">
      <div class="container picks">
        <div class="pick pick--bia">
          <h2>{{ $t('compare:pick_bia') }}</h2>
          <ul><li v-for="p in biaIf" :key="p">{{ p }}</li></ul>
        </div>
        <div class="pick">
          <h2>{{ $t('compare:pick_them', { name }) }}</h2>
          <ul><li v-for="p in themIf" :key="p">{{ p }}</li></ul>
        </div>
      </div>
    </section>

    <section class="section section--tint">
      <div class="narrow">
        <h2>{{ $t('compare:faq_title') }}</h2>
        <details v-for="f in faq" :key="f.q" class="vs-faq">
          <summary>{{ f.q }}</summary>
          <p>{{ f.a }}</p>
        </details>

        <h2 class="sources-h">{{ $t('compare:sources_title') }}</h2>
        <ul class="sources">
          <li v-for="s in rival.sources" :key="s.url"><a :href="s.url" target="_blank" rel="noopener nofollow">{{ s.label }} ↗</a></li>
        </ul>
        <p class="cmp-note">{{ $t('compare:sources_note', { name }) }}</p>

        <h2 class="sources-h">{{ $t('compare:others') }}</h2>
        <p class="others">
          <NuxtLink v-for="o in others" :key="o.id" class="chip" :to="$lp(`/compare/${compareSlug(o.id)}`)">{{ $t('compare:vs', { name: $t(`compare:items.${o.id}.name`) }) }}</NuxtLink>
          <NuxtLink class="chip chip--all" :to="$lp('/compare')">{{ $t('compare:all') }}</NuxtLink>
        </p>
      </div>
    </section>

    <CtaBand :title="$t('compare:cta_title')" :text="$t('compare:cta_text')" />
  </main>
</template>

<script setup lang="ts">
import { RIVALS, ROWS, cloudFrom, compareSlug, rivalBySlug } from '~/data/compare'

const t = useT()
const tm = useTm()
const route = useRoute()
const { siteUrl } = useRuntimeConfig().public
const lp = useLocalePath()
const rival = rivalBySlug(String(route.params.slug))
if (!rival) {
  throw createError({ statusCode: 404, statusMessage: 'Not found', fatal: true })
}
const k = `compare:items.${rival.id}`
const vars = { price: cloudFrom(useLocale().value) }
const name = t(`${k}.name`)
const maker = t(`${k}.maker`)
const biaIf = tm<string[]>(`${k}.bia_if`)
const themIf = tm<string[]>(`${k}.them_if`)
const faq = tm<{ q: string; a: string }[]>(`${k}.faq`, vars)
const others = RIVALS.filter((r) => r.id !== rival.id)

const EDGES = [
  { id: 'own', icon: 'home' },
  { id: 'open', icon: 'book' },
  { id: 'any', icon: 'sparkle' },
]

usePageSeo({ title: t('compare:vs_meta_title', { name }), description: t('compare:vs_meta_desc', { name }) })
const abs = (p: string) => `${siteUrl}${lp(p).replace(/\/$/, '')}/`
useHead({
  script: [
    {
      type: 'application/ld+json',
      innerHTML: JSON.stringify({
        '@context': 'https://schema.org',
        '@type': 'FAQPage',
        mainEntity: faq.map((f) => ({ '@type': 'Question', name: f.q, acceptedAnswer: { '@type': 'Answer', text: f.a } })),
      }),
    },
    {
      type: 'application/ld+json',
      innerHTML: JSON.stringify({
        '@context': 'https://schema.org',
        '@type': 'BreadcrumbList',
        itemListElement: [
          { '@type': 'ListItem', position: 1, name: t('compare:comparisons'), item: abs('/compare') },
          { '@type': 'ListItem', position: 2, name: t('compare:vs', { name }), item: abs(`/compare/${compareSlug(rival.id)}`) },
        ],
      }),
    },
  ],
})
</script>

<style scoped>
.vs-title { max-width: none; }
.vs-title__bia { color: var(--accent); }
.vs-title__vs { font-style: italic; font-weight: 500; color: var(--mute); font-size: 0.7em; }
.vs-top { display: grid; gap: 2.5rem; grid-template-columns: 1.25fr 1fr; align-items: start; }
.vs-summary { font-size: 1.12rem; line-height: 1.65; color: var(--ink-soft); }
.vs-edges { padding: 1.5rem; border-radius: var(--radius); background: var(--accent-soft); }
.vs-edges h2 { font-size: 1.25rem; margin: 0 0 1rem; color: var(--accent-deep); }
.edge { display: grid; grid-template-columns: auto 1fr; gap: 0.8rem; margin-top: 1rem; }
.edge__ico { display: grid; place-items: center; width: 2.3rem; height: 2.3rem; border-radius: 50%; background: #fff; color: var(--accent); }
.edge h3 { font-size: 1.02rem; margin: 0.2rem 0 0.2rem; }
.edge p { margin: 0; font-size: 0.95rem; color: var(--ink-soft); }
.side-wrap { margin-top: 1.5rem; overflow-x: auto; border: 1px solid var(--line); border-radius: var(--radius); background: var(--card); box-shadow: var(--shadow); }
.side { width: 100%; min-width: 42rem; table-layout: fixed; border-collapse: collapse; font-size: 0.95rem; line-height: 1.5; }
.side th, .side td { padding: 0.9rem 1rem; border-bottom: 1px solid var(--line); text-align: left; vertical-align: top; }
.side thead th { font-size: 1.05rem; font-family: var(--font-display); }
.side thead th:first-child { width: 11rem; }
.side tbody th { color: var(--ink); font-weight: 700; }
.side td { color: var(--ink-soft); }
.side .side__bia { background: rgba(230, 240, 220, 0.55); color: var(--ink); }
.side thead .side__bia { color: var(--accent-deep); }
.side tbody tr:last-child th, .side tbody tr:last-child td { border-bottom: 0; }
.glance { margin: 2.2rem 0 0.9rem; font-size: 1.25rem; }
.cmp-note { margin-top: 0.9rem; font-size: 0.88rem; color: var(--mute); }
.picks { display: grid; gap: 1.2rem; grid-template-columns: 1fr 1fr; }
.pick { padding: 1.6rem; border-radius: var(--radius); border: 1px solid var(--line); background: var(--card); }
.pick--bia { background: var(--accent); color: #fff; border-color: transparent; }
.pick h2 { font-size: 1.4rem; margin: 0 0 0.8rem; }
.pick--bia h2 { color: #fff; }
.pick ul { margin: 0; padding-left: 1.2rem; display: grid; gap: 0.5rem; }
.pick li { line-height: 1.5; }
.vs-faq { border-bottom: 1px solid var(--line); padding: 0.9rem 0; }
.vs-faq summary { cursor: pointer; font-weight: 700; }
.vs-faq p { margin: 0.6rem 0 0; color: var(--ink-soft); }
.sources-h { margin-top: 2.4rem; font-size: 1.3rem; }
.sources { margin: 0; padding-left: 1.2rem; display: grid; gap: 0.3rem; }
.others { display: flex; flex-wrap: wrap; gap: 0.5rem; }
.others .chip { text-decoration: none; }
.chip--all { font-weight: 700; }
@media (max-width: 860px) {
  .vs-top, .picks { grid-template-columns: 1fr; }
}
</style>
