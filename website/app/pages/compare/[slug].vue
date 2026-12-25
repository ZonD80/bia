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
        <div class="say">
          <h2>{{ $t('compare:promise_title', { name }) }}</h2>
          <p>{{ $t(`${k}.promise`) }}</p>
        </div>
        <div class="say say--bia">
          <h2>{{ $t('compare:answer_title') }}</h2>
          <p>{{ $t(`${k}.answer`) }}</p>
        </div>
      </div>
    </section>

    <section class="section section--tint">
      <div class="container">
        <h2 class="section-title">{{ $t('compare:table_title') }}</h2>
        <p class="section-lead">{{ $t('compare:table_lead', { name }) }}</p>
        <div class="side-wrap">
          <table class="side">
            <thead>
              <tr>
                <th scope="col">{{ $t('compare:feature') }}</th>
                <th scope="col">{{ name }}</th>
                <th scope="col" class="side__bia">bia</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="r in rows" :key="r.topic">
                <th scope="row">{{ r.topic }}</th>
                <td :data-who="name">{{ r.them }}</td>
                <td class="side__bia" data-who="bia">{{ r.bia }}</td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>
    </section>

    <section class="section">
      <div class="container">
        <div class="why">
          <h2>{{ $t('compare:why_title') }}</h2>
          <ul><li v-for="p in why" :key="p">{{ p }}</li></ul>
        </div>
        <p class="fits"><strong>{{ $t('compare:fits', { name }) }}</strong> {{ $t(`${k}.fit`) }}</p>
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
import { RIVALS, cloudFrom, compareSlug, rivalBySlug } from '~/data/compare'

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
const rows = tm<{ topic: string; them: string; bia: string }[]>(`${k}.rows`, vars)
const why = tm<string[]>(`${k}.why`)
const faq = tm<{ q: string; a: string }[]>(`${k}.faq`, vars)
const others = RIVALS.filter((r) => r.id !== rival.id)

usePageSeo({ title: t('compare:vs_meta_title', { name }), description: t(`${k}.tagline`) })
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
.vs-top { display: grid; gap: 1.2rem; grid-template-columns: 1fr 1fr; }
.say { padding: 1.6rem; border: 1px solid var(--line); border-radius: var(--radius); background: var(--card); }
.say--bia { background: var(--accent-soft); border-color: transparent; }
.say h2 { font-size: 1.4rem; margin: 0 0 0.6rem; }
.say--bia h2 { color: var(--accent-deep); }
.say p { margin: 0; font-size: 1.06rem; line-height: 1.6; color: var(--ink-soft); }
.say--bia p { color: var(--ink); }
.side-wrap { margin-top: 1.5rem; border: 1px solid var(--line); border-radius: var(--radius); background: var(--card); box-shadow: var(--shadow); overflow: hidden; }
.side { width: 100%; table-layout: fixed; border-collapse: collapse; font-size: 0.97rem; line-height: 1.5; }
.side th, .side td { padding: 1rem; border-bottom: 1px solid var(--line); text-align: left; vertical-align: top; }
.side thead th { font-size: 1.05rem; font-family: var(--font-display); }
.side thead th:first-child { width: 26%; }
.side tbody th { color: var(--ink); font-weight: 700; }
.side td { color: var(--ink-soft); }
.side .side__bia { background: rgba(230, 240, 220, 0.55); color: var(--ink); }
.side thead .side__bia { color: var(--accent-deep); }
.side tbody tr:last-child th, .side tbody tr:last-child td { border-bottom: 0; }
.cmp-note { margin-top: 0.9rem; font-size: 0.88rem; color: var(--mute); }
.why { padding: 1.6rem 1.8rem; border-radius: var(--radius); background: var(--accent); color: #fff; }
.why h2 { font-size: 1.4rem; margin: 0 0 0.8rem; color: #fff; }
.why ul { margin: 0; padding-left: 1.2rem; display: grid; gap: 0.5rem; }
.why li { line-height: 1.5; font-size: 1.05rem; }
.fits { margin: 1.1rem 0 0; color: var(--ink-soft); }
.vs-faq { border-bottom: 1px solid var(--line); padding: 0.9rem 0; }
.vs-faq summary { cursor: pointer; font-weight: 700; }
.vs-faq p { margin: 0.6rem 0 0; color: var(--ink-soft); }
.sources-h { margin-top: 2.4rem; font-size: 1.3rem; }
.sources { margin: 0; padding-left: 1.2rem; display: grid; gap: 0.3rem; }
.others { display: flex; flex-wrap: wrap; gap: 0.5rem; }
.others .chip { text-decoration: none; }
.chip--all { font-weight: 700; }
@media (max-width: 860px) {
  .vs-top { grid-template-columns: 1fr; }
}
@media (max-width: 720px) {
  .side thead { display: none; }
  .side, .side tbody, .side tr, .side th, .side td { display: block; width: auto; }
  .side tbody th { padding-bottom: 0.4rem; border-bottom: 0; font-size: 1.05rem; }
  .side td { border-bottom: 0; padding-top: 0.6rem; }
  .side tbody tr { border-bottom: 1px solid var(--line); }
  .side tbody tr:last-child { border-bottom: 0; }
  .side td::before { content: attr(data-who); display: block; font-size: 0.78rem; font-weight: 700; color: var(--mute); }
  .side td.side__bia::before { color: var(--accent-deep); }
}
</style>
