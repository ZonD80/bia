<template>
  <main>
    <section class="page-hero">
      <div class="container">
        <nav class="crumbs" :aria-label="$t('ecosystem:breadcrumb')">
          <NuxtLink :to="$lp('/')">{{ $t('ecosystem:home') }}</NuxtLink><span aria-hidden="true">/</span><span>{{ $t('ecosystem:eyebrow') }}</span>
        </nav>
        <span class="eyebrow">{{ $t('ecosystem:eyebrow') }}</span>
        <h1>{{ $t('ecosystem:title') }}</h1>
        <p class="section-lead">{{ $t('ecosystem:lead') }}</p>
      </div>
    </section>

    <section class="section">
      <div class="container">
        <div class="grid eco">
          <component
            :is="p.external ? 'a' : NuxtLink"
            v-for="p in parts"
            :key="p.key"
            class="card eco__card"
            v-bind="p.external ? { href: p.to, target: '_blank', rel: 'noopener' } : { to: p.to }"
          >
            <AppIcon :name="p.icon" size="2rem" class="eco__ico" />
            <h3>{{ $t(`ecosystem:${p.key}_name`) }}</h3>
            <p class="eco__what">{{ $t(`ecosystem:${p.key}_what`) }}</p>
            <p>{{ $t(`ecosystem:${p.key}_text`) }}</p>
            <span class="eco__go">{{ $t(`ecosystem:${p.key}_go`) }} →</span>
          </component>
        </div>
      </div>
    </section>

    <section id="market" class="section section--tint anchor">
      <div class="container">
        <span class="eyebrow">{{ $t('ecosystem:market_name') }}</span>
        <h2 class="section-title">{{ $t('ecosystem:m_title') }}</h2>
        <p class="section-lead">{{ $t('ecosystem:m_lead') }}</p>
        <ul class="list-check eco__list">
          <li v-for="n in 5" :key="n"><Tr :k="`ecosystem:m_${n}`"><strong /><NuxtLink :to="$lp('/provisioner')" /></Tr></li>
        </ul>
        <div class="btn-row">
          <a class="btn btn--primary" :href="MARKET" target="_blank" rel="noopener">{{ $t('ecosystem:m_browse') }}</a>
          <a class="btn btn--ghost" :href="`${MARKET}/publish`" target="_blank" rel="noopener">{{ $t('ecosystem:m_publish') }}</a>
        </div>
      </div>
    </section>

    <section id="cloud" class="section anchor">
      <div class="container">
        <span class="eyebrow">{{ $t('ecosystem:cloud_name') }}</span>
        <h2 class="section-title">{{ $t('ecosystem:c_title') }}</h2>
        <p class="section-lead">{{ $t('ecosystem:c_lead') }}</p>
        <ul class="list-check eco__list">
          <li v-for="n in 4" :key="n"><Tr :k="`ecosystem:c_${n}`"><strong /></Tr></li>
        </ul>
        <div class="btn-row">
          <a class="btn btn--primary" :href="`${CLOUD}${$lp('/')}`">{{ $t('ecosystem:c_try') }}</a>
          <NuxtLink class="btn btn--ghost" :to="$lp('/cloud')">{{ $t('ecosystem:c_more') }}</NuxtLink>
        </div>
      </div>
    </section>

    <CtaBand :title="$t('ecosystem:cta_title')" :text="$t('ecosystem:cta_text')" />
  </main>
</template>

<script setup lang="ts">
import { NuxtLink } from '#components'

const t = useT()
const CLOUD = 'https://cloud.ownbia.com'
const MARKET = 'https://market.ownbia.com'
const lp = useLocalePath()

usePageSeo({ title: t('ecosystem:seo_title'), description: t('ecosystem:seo_description') })

const parts = computed(() => [
  { key: 'bia', icon: 'power', to: lp('/download'), external: false },
  { key: 'cloud', icon: 'cloud', to: lp('/cloud'), external: false },
  { key: 'market', icon: 'shop', to: MARKET, external: true },
  { key: 'deploy', icon: 'usb', to: lp('/download'), external: false },
  { key: 'phone', icon: 'phone', to: lp('/phone'), external: false },
])
</script>

<style scoped>
/* five cards: three and two, then two by two with the last one full width */
.eco { grid-template-columns: repeat(6, minmax(0, 1fr)); }
.eco__card { grid-column: span 2; }
.eco__card:nth-child(n + 4) { grid-column: span 3; }
@media (max-width: 1080px) {
  .eco { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .eco__card, .eco__card:nth-child(n + 4) { grid-column: auto; }
  .eco__card:last-child { grid-column: 1 / -1; }
}
@media (max-width: 600px) { .eco { grid-template-columns: minmax(0, 1fr); } }
.eco__card { display: flex; flex-direction: column; gap: 0.2rem; color: inherit; text-decoration: none; transition: transform 0.15s ease, box-shadow 0.15s ease; }
.eco__card:hover { transform: translateY(-2px); box-shadow: 0 10px 24px rgba(29, 33, 38, 0.08); }
.eco__ico { color: var(--accent); margin-bottom: 0.4rem; }
.eco__what { color: var(--accent-deep); font-weight: 700; margin: 0; }
.eco__go { margin-top: auto; padding-top: 0.6rem; font-weight: 700; color: var(--accent); }
.eco__list { max-width: 48rem; margin-bottom: 1.5rem; }
.anchor { scroll-margin-top: 4.5rem; }
</style>
