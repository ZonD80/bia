<template>
  <main>
    <section class="page-hero">
      <div class="container">
        <nav class="crumbs" :aria-label="$t('studies:breadcrumb')">
          <NuxtLink :to="$lp('/')">{{ $t('studies:home') }}</NuxtLink><span aria-hidden="true">/</span><span>{{ $t('studies:studies') }}</span>
        </nav>
        <span class="eyebrow">{{ $t('studies:eyebrow') }}</span>
        <h1>{{ $t('studies:title') }}</h1>
        <p class="section-lead">{{ $t('studies:lead') }}</p>
        <nav class="jump" :aria-label="$t('studies:studies')">
          <a v-for="(s, i) in studies" :key="s.id" class="chip" :href="`#${s.id}`">{{ i + 1 }}. {{ s.title }}</a>
        </nav>
      </div>
    </section>

    <section v-for="(s, i) in studies" :id="s.id" :key="s.id" class="section study" :class="{ 'section--tint': i % 2 }">
      <div class="container">
        <h2 class="section-title">{{ i + 1 }}. {{ s.title }}</h2>
        <p class="section-lead">{{ s.lead }}</p>

        <div class="grid grid--3 study__stats">
          <div v-for="x in s.stats" :key="x.big" class="card study__stat">
            <strong>{{ x.big }}</strong>
            <p>{{ x.text }}</p>
          </div>
        </div>

        <div class="study__text">
          <h3>{{ $t('studies:question') }}</h3>
          <p>{{ s.question }}</p>
          <h3>{{ $t('studies:how') }}</h3>
          <!-- Static, trusted text from locales/<lng>/studies.json. -->
          <p v-for="p in s.how" :key="p" v-html="p" />
        </div>

        <h3>{{ $t('studies:results') }}</h3>
        <div class="grid grid--2 study__findings">
          <div v-for="f in s.findings" :key="f.title" class="card">
            <h4>{{ f.title }}</h4>
            <p>{{ f.text }}</p>
          </div>
        </div>

        <div class="study__table" tabindex="0" role="region" :aria-label="s.table.caption">
          <table>
            <caption>{{ s.table.caption }}</caption>
            <thead>
              <tr><th v-for="c in s.table.cols" :key="c" scope="col">{{ c }}</th></tr>
            </thead>
            <tbody>
              <tr v-for="r in s.table.rows" :key="r[0]">
                <th scope="row">{{ r[0] }}</th>
                <td v-for="(c, j) in r.slice(1)" :key="j">{{ c }}</td>
              </tr>
            </tbody>
          </table>
        </div>
        <p class="study__note">{{ s.table.note }}</p>

        <div class="study__text">
          <h3>{{ $t('studies:wrong') }}</h3>
          <p v-for="p in s.wrong" :key="p">{{ p }}</p>
          <h3>{{ $t('studies:takeaways') }}</h3>
          <ul><li v-for="p in s.takeaways" :key="p">{{ p }}</li></ul>
          <h3>{{ $t('studies:limits') }}</h3>
          <ul><li v-for="p in s.limits" :key="p">{{ p }}</li></ul>
        </div>

        <p class="study__note">{{ $t('studies:cite') }}: Aleksei Borodin, <em lang="en">{{ s.paper }}</em>, 2026. doi:{{ s.doi }}</p>
        <div class="btn-row">
          <a class="btn btn--primary" :href="`https://doi.org/${s.doi}`" target="_blank" rel="noopener">{{ $t('studies:read') }}</a>
          <a class="btn btn--ghost" :href="s.data" target="_blank" rel="noopener">{{ $t('studies:data') }}</a>
        </div>
      </div>
    </section>

    <CtaBand :title="$t('studies:cta_title')" :text="$t('studies:cta_text')" />
  </main>
</template>

<script setup lang="ts">
import { STUDIES } from '~/data/studies'

interface StudyText {
  title: string
  lead: string
  question: string
  stats: { big: string; text: string }[]
  how: string[]
  findings: { title: string; text: string }[]
  table: { caption: string; cols: string[]; rows: string[][]; note: string }
  wrong: string[]
  limits: string[]
  takeaways: string[]
}

const t = useT()
const tm = useTm()
const studies = STUDIES.map((s) => ({ ...s, ...tm<StudyText>(`studies:${s.id}`) }))

usePageSeo({ title: t('studies:seo_title'), description: t('studies:seo_description') })
</script>

<style scoped>
.jump { display: flex; flex-wrap: wrap; gap: 0.45rem; margin-top: 1.5rem; }
.study { scroll-margin-top: calc(4.5rem + var(--strip-h, 0px)); }
.study h3 { font-size: 1.5rem; margin: 2.5rem 0 0.7rem; }
.study__stats { margin-top: 2rem; }
.study__stat strong { display: block; font-family: var(--font-display); font-size: clamp(2rem, 4vw, 2.6rem); color: var(--accent); line-height: 1.05; margin-bottom: 0.5rem; }
.study__stat p { margin: 0; color: var(--ink-soft); }
.study__text { max-width: 48rem; font-size: 1.05rem; line-height: 1.65; }
.study__text p { margin: 0 0 0.9rem; }
.study__text ul { margin: 0; padding-left: 1.2rem; display: grid; gap: 0.45rem; }
.study__findings h4 { font-family: var(--font-display); font-size: 1.15rem; margin: 0 0 0.4rem; }
.study__findings p { margin: 0; color: var(--ink-soft); line-height: 1.55; }
.study__table { margin-top: 2rem; overflow-x: auto; border: 1px solid var(--line); border-radius: var(--radius); background: var(--card); }
.study__table table { width: 100%; min-width: 40rem; border-collapse: collapse; }
.study__table caption { padding: 1rem 1rem 0.6rem; text-align: left; font-weight: 700; }
.study__table th, .study__table td { padding: 0.75rem 1rem; border-top: 1px solid var(--line); text-align: left; vertical-align: top; }
.study__table thead th { font-size: 0.88rem; color: var(--mute); }
.study__note { max-width: 52rem; margin: 0.8rem 0 1.5rem; font-size: 0.9rem; color: var(--mute); }
.study__text + .study__note { margin-top: 2rem; }
</style>
