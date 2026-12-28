<template>
  <main>
    <section class="page-hero">
      <div class="container hero">
        <div>
          <nav class="crumbs" :aria-label="$t('phone:breadcrumb')">
            <NuxtLink :to="$lp('/')">{{ $t('phone:home') }}</NuxtLink><span aria-hidden="true">/</span>
            <NuxtLink :to="$lp('/download')">{{ $t('phone:get_bia') }}</NuxtLink><span aria-hidden="true">/</span><span>bia phone connect</span>
          </nav>
          <span class="eyebrow">bia phone connect</span>
          <h1>{{ $t('phone:title') }}</h1>
          <p class="section-lead">{{ $t('phone:lead') }}</p>
          <div class="btn-row">
            <a class="btn btn--primary" :class="{ 'is-busy': loading }" :href="appDownloads.phone.url" :aria-busy="loading">{{ buttonText }}</a>
            <a class="btn btn--ghost" href="#needs">{{ $t('phone:needs_title') }}</a>
          </div>
          <p class="meta">
            <template v-if="appDownloads.phone.available">{{ $t('phone:version', { version: appDownloads.phone.version }) }}<template v-if="appDownloads.phone.size"> · {{ Math.round(appDownloads.phone.size / (1 << 20)) }} MB</template> · </template>{{ $t('phone:not_in_play') }}
          </p>
        </div>
        <img class="hero__icon" src="/phone-connect.png" width="192" height="192" alt="" />
      </div>
    </section>

    <section class="section section--tint">
      <div class="container">
        <h2 class="h2">{{ $t('phone:does_title') }}</h2>
        <div class="grid grid--3">
          <div v-for="c in does" :key="c.title" class="card">
            <h3>{{ c.title }}</h3>
            <p>{{ c.text }}</p>
          </div>
        </div>
      </div>
    </section>

    <section id="needs" class="section anchor">
      <div class="container">
        <h2 class="h2">{{ $t('phone:needs_title') }}</h2>
        <ul class="list-check">
          <li v-for="k in needs" :key="k"><Tr :k="`phone:${k}`"><strong /></Tr></li>
        </ul>
        <div class="note-box tip"><p><Tr k="phone:root_warning"><strong /></Tr></p></div>
      </div>
    </section>

    <section id="steps" class="section section--tint anchor">
      <div class="container">
        <h2 class="h2">{{ $t('phone:steps_title') }}</h2>
        <ol class="flow">
          <li v-for="(s, i) in steps" :key="i" class="flow__item">
            <span class="flow__n">{{ i + 1 }}</span>
            <div>
              <h3>{{ s.title }}</h3>
              <p>{{ s.text }}</p>
            </div>
          </li>
        </ol>
      </div>
    </section>

    <section class="section">
      <div class="container">
        <h2 class="h2">{{ $t('phone:models_title') }}</h2>
        <p><Tr k="phone:models_text"><strong /></Tr></p>
        <h2 class="h2">{{ $t('phone:safe_title') }}</h2>
        <ul class="list-check">
          <li v-for="k in safe" :key="k"><Tr :k="`phone:${k}`"><strong /></Tr></li>
        </ul>
      </div>
    </section>

    <CtaBand :title="$t('phone:cta_title')" :text="$t('phone:cta_text')" />
  </main>
</template>

<script setup lang="ts">
const t = useT()

usePageSeo({ title: t('phone:seo_title'), description: t('phone:seo_description') })

const does = ['sms', 'calls', 'codes'].map((k) => ({ title: t(`phone:does_${k}`), text: t(`phone:does_${k}_text`) }))
const needs = ['need_root', 'need_alone', 'need_sim', 'need_wifi', 'need_lock', 'need_bia']
const steps = ['root', 'install', 'allow', 'scan', 'leave'].map((k) => ({ title: t(`phone:step_${k}`), text: t(`phone:step_${k}_text`) }))
const safe = ['safe_link', 'safe_unlink', 'safe_numbers', 'safe_restart']

const { appDownloads, loading, fetched } = useLatestRelease()
const buttonText = computed(() => {
  if (loading.value) return t('common:checking_latest')
  if (fetched.value && !appDownloads.value.phone.available) return t('common:see_releases')
  return t('phone:download')
})
</script>

<style scoped>
.hero { display: grid; grid-template-columns: 1fr auto; gap: 2rem; align-items: center; }
.hero > div { min-width: 0; }
.hero__icon { width: 12rem; height: 12rem; }
.hero .btn-row { margin-top: 1.5rem; }
.h2 { font-size: clamp(1.4rem, 3vw, 1.9rem); margin: 2.5rem 0 1rem; }
.h2:first-child { margin-top: 0; }
.anchor { scroll-margin-top: calc(4.5rem + var(--strip-h, 0px)); }
.meta { margin: 0.75rem 0 0; font-size: 0.9rem; color: var(--mute); }
.is-busy { opacity: 0.7; pointer-events: none; }
.card h3 { font-size: 1.25rem; margin-bottom: 0.3rem; }
.card p { margin: 0; color: var(--ink-soft); }
.tip { margin-top: 1.25rem; }
.tip p { margin: 0; }
.flow { list-style: none; margin: 1rem 0 0; padding: 0; display: grid; gap: 1.25rem; }
.flow__item {
  display: grid; grid-template-columns: 3.2rem 1fr; gap: 1rem; align-items: start; padding: 1.25rem;
  background: var(--card); border: 1px solid var(--line); border-radius: var(--radius); min-width: 0;
}
.flow__item > div { min-width: 0; }
.flow__item h3 { font-size: 1.2rem; margin-bottom: 0.3rem; }
.flow__item p { margin: 0; color: var(--ink-soft); }
.flow__n {
  display: inline-flex; align-items: center; justify-content: center; width: 3rem; height: 3rem; border-radius: 50%;
  background: var(--accent); color: #fff; font-family: var(--font-display); font-weight: 700; font-size: 1.3rem;
}
@media (max-width: 640px) {
  .hero { grid-template-columns: 1fr; }
  .hero__icon { width: 7rem; height: 7rem; order: -1; }
  .flow__item { grid-template-columns: 1fr; }
}
</style>
