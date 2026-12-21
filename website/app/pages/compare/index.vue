<template>
  <main>
    <section class="page-hero cmp-hero">
      <div class="container">
        <nav class="crumbs" :aria-label="$t('compare:breadcrumb')">
          <NuxtLink :to="$lp('/')">{{ $t('compare:home') }}</NuxtLink><span aria-hidden="true">/</span><span>{{ $t('compare:comparisons') }}</span>
        </nav>
        <span class="eyebrow">{{ $t('compare:eyebrow') }}</span>
        <h1>{{ $t('compare:hub_title') }}</h1>
        <p class="section-lead">{{ $t('compare:hub_lead') }}</p>
        <div class="pillars">
          <div v-for="p in PILLARS" :key="p.id" class="pillar">
            <span class="pillar__ico"><AppIcon :name="p.icon" size="1.5rem" /></span>
            <h2>{{ $t(`compare:pillar_${p.id}_t`) }}</h2>
            <p>{{ $t(`compare:pillar_${p.id}_p`) }}</p>
          </div>
        </div>
      </div>
    </section>

    <section class="section">
      <div class="container">
        <h2 class="section-title">{{ $t('compare:matrix_title') }}</h2>
        <p class="section-lead">{{ $t('compare:matrix_lead') }}</p>
        <CompareMarks :rows="RIVALS" links />
        <p class="cmp-note">{{ $t('compare:matrix_note') }}</p>
      </div>
    </section>

    <section class="section section--tint">
      <div class="container">
        <h2 class="section-title">{{ $t('compare:cards_title') }}</h2>
        <div class="rivals">
          <NuxtLink v-for="r in RIVALS" :key="r.id" class="card rival" :to="$lp(`/compare/${compareSlug(r.id)}`)">
            <span class="rival__kind">{{ $t(`compare:items.${r.id}.kind`) }}</span>
            <h3>{{ $t('compare:vs', { name: $t(`compare:items.${r.id}.name`) }) }}</h3>
            <p>{{ $t(`compare:items.${r.id}.tagline`) }}</p>
            <span class="rival__more">{{ $t('compare:read') }} →</span>
          </NuxtLink>
        </div>
      </div>
    </section>

    <section class="section">
      <div class="narrow">
        <h2>{{ $t('compare:method_title') }}</h2>
        <p>{{ $t('compare:method_text') }}</p>
      </div>
    </section>

    <CtaBand :title="$t('compare:cta_title')" :text="$t('compare:cta_text')" />
  </main>
</template>

<script setup lang="ts">
import { RIVALS, compareSlug } from '~/data/compare'

const t = useT()
usePageSeo({ title: t('compare:meta_title'), description: t('compare:meta_desc') })

const PILLARS = [
  { id: 'own', icon: 'home' },
  { id: 'open', icon: 'book' },
  { id: 'any', icon: 'sparkle' },
]
</script>

<style scoped>
.cmp-hero h1 { max-width: 22ch; }
.cmp-hero h1:lang(zh) { max-width: 18em; }
.pillars { margin-top: 2.2rem; display: grid; gap: 1rem; grid-template-columns: repeat(3, minmax(0, 1fr)); }
.pillar { padding: 1.3rem 1.3rem 1.1rem; background: var(--card); border: 1px solid var(--line); border-radius: var(--radius); box-shadow: var(--shadow); }
.pillar__ico { display: inline-grid; place-items: center; width: 2.6rem; height: 2.6rem; border-radius: 50%; background: var(--accent-soft); color: var(--accent); margin-bottom: 0.6rem; }
.pillar h2 { font-size: 1.3rem; margin: 0 0 0.35rem; }
.pillar p { margin: 0; color: var(--ink-soft); font-size: 0.97rem; }
.cmp-note { margin-top: 0.9rem; font-size: 0.88rem; color: var(--mute); max-width: 60rem; }
.rivals { margin-top: 1.6rem; display: grid; gap: 1rem; grid-template-columns: repeat(auto-fill, minmax(17rem, 1fr)); }
.rival { display: flex; flex-direction: column; text-decoration: none; color: var(--ink); transition: transform 0.2s ease, box-shadow 0.2s ease; }
.rival:hover { transform: translateY(-3px); }
.rival__kind { font-size: 0.78rem; font-weight: 700; letter-spacing: 0.06em; text-transform: uppercase; color: var(--mute); }
.rival h3 { margin: 0.3rem 0 0.5rem; font-size: 1.25rem; }
.rival p { margin: 0 0 1rem; color: var(--ink-soft); font-size: 0.95rem; flex: 1; }
.rival__more { color: var(--accent); font-weight: 700; font-size: 0.92rem; }
@media (max-width: 860px) { .pillars { grid-template-columns: 1fr; } }
</style>
