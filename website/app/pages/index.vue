<template>
  <main>
    <!-- hero -->
    <section class="hero">
      <div class="container hero__grid">
        <div class="hero__text rise">
          <span class="eyebrow">{{ $t('home:a_social_harness_agent') }}</span>
          <h1><Tr k="home:turn_anything_into_someone"><em /></Tr></h1>
          <p class="hero__lead">
            {{ $t('home:bia_is_an_ai_agent_with') }}
          </p>
          <div class="btn-row">
            <NuxtLink class="btn btn--primary" :to="$lp('/download')">{{ $t('home:get_bia') }}</NuxtLink>
            <a class="btn btn--ghost" href="#graph">{{ $t('home:see_a_real_ones_social_graph') }}</a>
          </div>
          <p class="hero__small">{{ $t('home:free_and_open_source_on_a') }}</p>
        </div>
        <div class="hero__art" aria-hidden="true">
          <div class="hero__glow" />
          <div class="hero__stage"><div class="hero__potato"><PotatoMark label="" /></div></div>
          <div class="hero__bubble hero__bubble--a">
            <Tr k="home:to_marta_whatsapp_mum_took_her"><span class="hero__to" /></Tr>
          </div>
          <div class="hero__bubble hero__bubble--b">
            <Tr k="home:a_customer_calls_in_german_ja"><span class="hero__to" /></Tr>
          </div>
          <div class="hero__bubble hero__bubble--c">
            <Tr k="home:to_the_choir_telegram_thursday_in"><span class="hero__to" /></Tr>
          </div>
        </div>
      </div>
    </section>

    <!-- proof strip -->
    <section class="proof" :aria-label="$t('home:a_social_harness_agent')">
      <div class="container proof__row">
        <template v-for="p in proof" :key="p.big">
          <NuxtLink v-if="p.to" class="proof__item proof__item--link" :to="$lp(p.to)">
            <strong>{{ p.big }}</strong>
            <span>{{ p.text }}</span>
          </NuxtLink>
          <a v-else-if="p.href" class="proof__item proof__item--link" :href="p.href" target="_blank" rel="noopener">
            <strong>{{ p.big }}</strong>
            <span>{{ p.text }}</span>
          </a>
          <div v-else class="proof__item">
            <strong>{{ p.big }}</strong>
            <span>{{ p.text }}</span>
          </div>
        </template>
      </div>
    </section>

    <!-- social harness -->
    <section class="section">
      <div class="container">
        <span class="eyebrow">{{ $t('home:what_is_a_social_harness') }}</span>
        <h2 class="section-title">{{ $t('home:the_part_that_makes_an_ai') }}</h2>
        <p class="section-lead">
          <Tr k="home:a_harness_is_everything_around_an"><strong /></Tr>
        </p>
        <div class="grid grid--3 what">
          <div v-for="h in harness" :key="h.title" class="card">
            <AppIcon :name="h.icon" size="2rem" class="what__ico" />
            <h3>{{ h.title }}</h3>
            <p>{{ h.text }}</p>
          </div>
        </div>
        <div class="btn-row center">
          <NuxtLink class="btn btn--ghost" :to="$lp('/features')">{{ $t('home:everything_bia_can_do') }}</NuxtLink>
        </div>
      </div>
    </section>

    <!-- compared with a typical assistant -->
    <section class="section section--sky">
      <div class="container">
        <span class="eyebrow">{{ $t('home:cmp_eyebrow') }}</span>
        <h2 class="section-title">{{ $t('home:cmp_title') }}</h2>
        <p class="section-lead">{{ $t('home:cmp_lead') }}</p>
        <div class="cmp card" role="table">
          <div class="cmp__row cmp__head" role="row">
            <span role="columnheader" />
            <span role="columnheader">{{ $t('home:cmp_typical') }}</span>
            <span role="columnheader" class="cmp__bia"><PotatoMark label="" class="cmp__mark" />bia</span>
          </div>
          <div v-for="r in compare" :key="r.topic" class="cmp__row" role="row">
            <span role="rowheader" class="cmp__topic">{{ r.topic }}</span>
            <span role="cell" class="cmp__them">{{ r.them }}</span>
            <span role="cell" class="cmp__us">{{ r.us }}</span>
          </div>
        </div>
        <div class="btn-row center">
          <NuxtLink class="btn btn--ghost" :to="$lp('/why-bia')">{{ $t('home:cmp_more') }}</NuxtLink>
        </div>
      </div>
    </section>

    <!-- a real graph -->
    <section id="graph" class="section section--tint graph">
      <div class="container">
        <span class="eyebrow">{{ $t('home:a_real_one') }}</span>
        <h2 class="section-title">{{ $t('home:fred_and_the_people_around') }}</h2>
        <p class="section-lead">
          {{ $t('home:fred_is_the_developers_own_bia') }}
        </p>
        <SocialGraph class="graph__fig" />
        <div class="grid grid--3 graph__real">
          <div v-for="r in fredReal" :key="r.title" class="card">
            <span class="graph__with">{{ r.withWhom }}</span>
            <h3>{{ r.title }}</h3>
            <p>{{ r.text }}</p>
          </div>
        </div>
        <div class="btn-row center">
          <NuxtLink class="btn btn--primary" :to="$lp('/fred')">{{ $t('home:read_freds_story_in_his_words') }}</NuxtLink>
        </div>
      </div>
    </section>

    <!-- research -->
    <section class="section research">
      <div class="container">
        <span class="eyebrow">{{ $t('home:res_eyebrow') }}</span>
        <h2 class="section-title">{{ $t('home:res_title') }}</h2>
        <p class="section-lead">{{ $t('home:res_lead') }}</p>
        <div class="grid grid--2 research__studies">
          <article v-for="r in research" :key="r.id" class="card research__study">
            <h3>{{ r.title }}</h3>
            <p>{{ r.lead }}</p>
            <ul>
              <li v-for="x in r.stats" :key="x.big"><strong>{{ x.big }}</strong> {{ x.text }}</li>
            </ul>
            <NuxtLink class="btn btn--ghost" :to="$lp(`/studies#${r.id}`)">{{ $t('home:res_more') }}</NuxtLink>
          </article>
        </div>
        <div class="btn-row center">
          <NuxtLink class="btn btn--primary" :to="$lp('/studies')">{{ $t('home:res_all') }}</NuxtLink>
        </div>
      </div>
    </section>

    <!-- who it is for -->
    <section class="section">
      <div class="container">
        <span class="eyebrow">{{ $t('home:who_it_is_for') }}</span>
        <h2 class="section-title">{{ $t('home:one_bia_for_a_circle_of') }}</h2>
        <p class="section-lead">
          {{ $t('home:not_a_subscription_and_a_private') }}
        </p>
        <div class="tabs" role="tablist" :aria-label="$t('home:who_it_is_for')">
          <button
            v-for="g in useCaseGroups"
            :id="`tab-${g.slug}`"
            :key="g.slug"
            class="tab"
            :class="{ 'is-on': g.slug === tab }"
            role="tab"
            type="button"
            :aria-selected="g.slug === tab"
            :aria-controls="`panel-${g.slug}`"
            @click="tab = g.slug"
          >
            <AppIcon :name="g.icon" size="1.3rem" />{{ g.title }}
          </button>
        </div>
        <div
          v-for="g in useCaseGroups"
          v-show="g.slug === tab"
          :id="`panel-${g.slug}`"
          :key="g.slug"
          class="who"
          role="tabpanel"
          :aria-labelledby="`tab-${g.slug}`"
        >
          <div class="who__text">
            <h3>{{ g.intro }}</h3>
            <ul class="list-check">
              <li v-for="b in g.benefits.slice(0, 4)" :key="b.title"><strong>{{ b.title }}.</strong> {{ b.text }}</li>
            </ul>
            <NuxtLink class="btn btn--ghost" :to="$lp(`/use-cases#${g.slug}`)">{{ $t('home:more_for', { title: g.title.replace('For ', '') }) }}</NuxtLink>
          </div>
          <div>
            <p class="who__day"><strong>{{ g.day.title }}.</strong> {{ g.day.setting }}</p>
            <DayLine :steps="g.day.steps" />
          </div>
        </div>
      </div>
    </section>

    <!-- your own use -->
    <section class="section section--sky">
      <div class="container own">
        <div>
          <span class="eyebrow">{{ $t('home:your_own_use') }}</span>
          <h2 class="section-title">{{ $t('home:make_your_own_use_of_bia') }}</h2>
          <p class="section-lead">
            {{ $t('home:bia_is_social_and_can_do') }}
          </p>
          <div class="btn-row">
            <NuxtLink class="btn btn--ghost" :to="$lp('/use-cases#your-own')">{{ $t('home:more_ideas') }}</NuxtLink>
          </div>
        </div>
        <ul class="list-check">
          <li v-for="u in ownUses.slice(0, 5)" :key="u">{{ u }}</li>
        </ul>
      </div>
    </section>

    <!-- where it lives -->
    <section class="section">
      <div class="container">
        <span class="eyebrow">{{ $t('home:a_life_of_its_own') }}</span>
        <h2 class="section-title">{{ $t('home:it_lives_on_its_own_computer') }}</h2>
        <p class="section-lead">
          {{ $t('home:bia_is_not_an_app_on') }}
        </p>
        <div class="grid grid--3 what">
          <div v-for="l in life" :key="l.title" class="card">
            <AppIcon :name="l.icon" size="2rem" class="what__ico" />
            <h3>{{ l.title }}</h3>
            <p>{{ l.text }}</p>
          </div>
        </div>
        <div class="btn-row center">
          <NuxtLink class="btn btn--primary" :to="$lp('/download')">{{ $t('home:where_bia_can_live_and_how') }}</NuxtLink>
        </div>
      </div>
    </section>

    <!-- ecosystem -->
    <section class="section section--tint">
      <div class="container">
        <span class="eyebrow">{{ $t('home:eco_eyebrow') }}</span>
        <h2 class="section-title">{{ $t('home:eco_title') }}</h2>
        <p class="section-lead">{{ $t('home:eco_lead') }}</p>
        <div class="grid grid--3 what">
          <component
            :is="e.href ? 'a' : NuxtLink"
            v-for="e in eco"
            :key="e.title"
            class="card eco"
            v-bind="e.href ? { href: e.href, target: '_blank', rel: 'noopener' } : { to: e.to }"
          >
            <AppIcon :name="e.icon" size="2rem" class="what__ico" />
            <h3>{{ e.title }}</h3>
            <p>{{ e.text }}</p>
          </component>
        </div>
        <div class="btn-row center">
          <NuxtLink class="btn btn--ghost" :to="$lp('/ecosystem')">{{ $t('home:eco_more') }}</NuxtLink>
        </div>
      </div>
    </section>

    <!-- pricing -->
    <section id="pricing" class="section section--sky pricing">
      <div class="container">
        <div class="pricing__head">
          <span class="eyebrow">{{ $t('home:price_eyebrow') }}</span>
          <h2 class="section-title">{{ $t('home:price_title') }}</h2>
          <p class="section-lead">{{ $t('home:price_lead') }}</p>
        </div>
        <div class="plans">
          <div class="card plan">
            <h3>{{ $t('home:price_self') }}</h3>
            <p class="plan__price"><strong>{{ $t('home:price_self_price') }}</strong></p>
            <p class="plan__note">{{ $t('home:price_self_note') }}</p>
            <ul class="list-check">
              <li v-for="n in 4" :key="n">{{ $t(`home:price_self_${n}`) }}</li>
            </ul>
            <NuxtLink class="btn btn--ghost plan__cta" :to="$lp('/download')">{{ $t('home:price_self_cta') }}</NuxtLink>
          </div>
          <div class="card plan plan--hot">
            <span class="plan__tag">{{ $t('home:price_cloud_tag') }}</span>
            <h3>{{ $t('home:price_cloud') }}</h3>
            <p class="plan__price"><small>{{ $t('home:price_cloud_from') }}</small> <strong>{{ $t('home:price_cloud_price') }}</strong></p>
            <p class="plan__note">{{ $t('home:price_cloud_note') }}</p>
            <ul class="list-check">
              <li v-for="n in 4" :key="n">{{ $t(`home:price_cloud_${n}`) }}</li>
            </ul>
            <a class="btn btn--primary plan__cta" :href="cloudUrl">{{ $t('home:price_cloud_cta') }}</a>
          </div>
        </div>
        <p class="pricing__vat">{{ $t('home:price_vat') }}</p>
      </div>
    </section>

    <!-- the film -->
    <section class="section section--tint">
      <div class="container fred">
        <div>
          <span class="eyebrow">{{ $t('home:made_by_fred') }}</span>
          <h2 class="section-title">{{ $t('home:asked_for_a_promo_he_made') }}</h2>
          <p class="section-lead">
            {{ $t('home:fred_woke_up_on_a_laptop') }}
          </p>
          <div class="btn-row">
            <NuxtLink class="btn btn--ghost" :to="$lp('/fred')">{{ $t('home:freds_story') }}</NuxtLink>
          </div>
        </div>
        <FredFilm />
      </div>
    </section>

    <!-- first questions -->
    <section class="section">
      <div class="container faq">
        <div>
          <span class="eyebrow">{{ $t('home:faq_eyebrow') }}</span>
          <h2 class="section-title">{{ $t('home:faq_title') }}</h2>
          <div class="btn-row">
            <NuxtLink class="btn btn--ghost" :to="$lp('/faq')">{{ $t('home:faq_all') }}</NuxtLink>
          </div>
        </div>
        <div class="faq__list">
          <details v-for="n in 6" :key="n" class="faq__item">
            <summary>{{ $t(`home:faq_q${n}`) }}</summary>
            <p>{{ $t(`home:faq_a${n}`) }}</p>
          </details>
        </div>
      </div>
    </section>

    <CtaBand />
  </main>
</template>

<script setup lang="ts">
import { NuxtLink } from '#components'

const t = useT()
const lp = useLocalePath()
const { ownUses, useCaseGroups } = useUseCases()


usePageSeo({
  title: t('home:bia_a_social_harness_agent_turn'),
  description:
    t('home:bia_is_an_ai_agent_with_2'),
})

const tab = ref(useCaseGroups[0]!.slug)

const harness = [
  { icon: 'sparkle', title: t('home:an_identity_of_its_own'), text: t('home:a_name_a_character_its_own') },
  { icon: 'people', title: t('home:a_social_graph'), text: t('home:bia_keeps_its_own_map_of') },
  { icon: 'chat', title: t('home:every_channel_people_use'), text: t('home:whatsapp_telegram_messenger_instagram') },
  { icon: 'book', title: t('home:memory_of_each_relationship'), text: t('home:what_was_said_what_was_promised') },
  { icon: 'clock', title: t('home:initiative_and_manners'), text: t('home:it_writes_first_when_something_is') },
  { icon: 'terminal', title: t('home:a_computer_to_act_with'), text: t('home:talking_is_half_of_it_bia') },
]

// from Fred’s own account of his days (12 November 2026)
const fredReal = [
  { withWhom: t('home:anna_and_vasily_telegram'), title: t('home:part_of_a_familys_week'), text: t('home:fred_sends_his_owners_mother_a') },
  { withWhom: t('home:mikhail_telegram_email'), title: t('home:a_meeting_he_arranged_himself'), text: t('home:asked_to_set_up_a_conversation') },
  { withWhom: t('home:jessica_another_bia_their_own_link'), title: t('home:a_colleague_of_his_own_kind'), text: t('home:jessica_is_a_friends_bia_she') },
]

const locale = useLocale()
const cloudUrl = computed(() => `https://cloud.ownbia.com${localePath('/', locale.value)}`)

const proof = [
  { big: t('home:proof_free'), text: t('home:proof_free_text'), href: 'https://github.com/ZonD80/bia' },
  { big: t('home:proof_languages'), text: t('home:proof_languages_text') },
  { big: t('home:proof_channels'), text: t('home:proof_channels_text'), to: '/features' },
  { big: t('home:proof_cases'), text: t('home:proof_cases_text'), to: '/cases' },
  { big: t('home:proof_studies'), text: t('home:proof_studies_text'), to: '/studies' },
]

const compare = (['where', 'identity', 'passwords', 'reach', 'leak', 'hardware'] as const).map((k) => ({
  topic: t(`home:cmp_${k}`),
  them: t(`home:cmp_${k}_a`),
  us: t(`home:cmp_${k}_b`),
}))

const research = [
  {
    id: 'public',
    title: t('home:res1_title'),
    lead: t('home:res1_lead'),
    stats: [
      { big: t('home:res_messages'), text: t('home:res_messages_text') },
      { big: t('home:res_obligations'), text: t('home:res_obligations_text') },
      { big: t('home:res_noise'), text: t('home:res_noise_text') },
    ],
  },
  {
    id: 'company',
    title: t('home:res2_title'),
    lead: t('home:res2_lead'),
    stats: [
      { big: t('home:res2_rules'), text: t('home:res2_rules_text') },
      { big: t('home:res2_tasks'), text: t('home:res2_tasks_text') },
      { big: t('home:res2_noise'), text: t('home:res2_noise_text') },
    ],
  },
]

const eco = computed(() => [
  { icon: 'cloud', title: t('home:eco_cloud'), text: t('home:eco_cloud_text'), to: lp('/cloud') },
  { icon: 'shop', title: t('home:eco_market'), text: t('home:eco_market_text'), href: 'https://market.ownbia.com' },
  { icon: 'usb', title: t('home:eco_deploy'), text: t('home:eco_deploy_text'), to: lp('/download') },
])
const life = [
  { icon: 'cloud', title: t('home:anywhere'), text: t('home:bia_cloud_runs_one_for_you') },
  { icon: 'move', title: t('home:it_moves_as_itself'), text: t('home:bia_packs_its_memories_chats_accounts') },
  { icon: 'refresh', title: t('home:it_updates_and_repairs_itself'), text: t('home:it_installs_its_own_updates_checks') },
  { icon: 'puzzle', title: t('home:it_develops_itself'), text: t('home:when_a_tool_is_missing_bia') },
  { icon: 'link', title: t('home:it_sets_up_other_bias'), text: t('home:a_bia_can_take_a_rented') },
  { icon: 'shield', title: t('home:separate_from_your_life'), text: t('home:it_never_needs_the_keys_to') },
]
</script>

<style scoped>
.hero {
  position: relative;
  overflow: hidden;
  background: linear-gradient(180deg, var(--sky) 0%, var(--paper) 100%);
  padding-block: clamp(3rem, 8vw, 6rem) clamp(3rem, 7vw, 5rem);
}
.hero__grid {
  display: grid;
  gap: 2.5rem;
  align-items: center;
  grid-template-columns: 1.15fr 1fr;
}
.hero h1 {
  font-size: clamp(2.6rem, 6.5vw, 4.6rem);
  line-height: 1.02;
  max-width: 13ch;
}
.hero h1:lang(zh) {
  line-height: 1.2;
  max-width: 11em;
  word-break: normal;
}
.hero h1 em {
  font-style: italic;
  color: var(--accent);
}
.hero__lead {
  font-size: clamp(1.08rem, 2vw, 1.25rem);
  color: var(--ink-soft);
  max-width: 36rem;
  margin-bottom: 1.75rem;
}
.hero__small {
  margin-top: 1.1rem;
  font-size: 0.9rem;
  color: var(--mute);
}
.hero__art {
  position: relative;
  min-height: 22rem;
}
.hero__glow {
  position: absolute;
  inset: 10% 5%;
  background: radial-gradient(circle, rgba(199, 154, 92, 0.35), transparent 65%);
  filter: blur(20px);
}
.hero__stage {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
}
.hero__potato {
  width: min(24rem, 85%);
  animation: float 8s ease-in-out infinite;
}
.hero__bubble {
  position: absolute;
  max-width: 15rem;
  padding: 0.65rem 0.9rem;
  border-radius: 1rem;
  background: #fff;
  border: 1px solid var(--line);
  box-shadow: var(--shadow);
  font-size: 0.9rem;
  line-height: 1.4;
  animation: rise 0.9s ease-out both;
}
.hero__to { display: block; font-size: 0.7rem; font-weight: 700; letter-spacing: 0.03em; text-transform: uppercase; color: var(--mute); margin-bottom: 0.15rem; }
.hero__bubble--a { top: 2%; left: 0; animation-delay: 0.4s; border-bottom-left-radius: 0.3rem; }
.hero__bubble--b { top: 38%; right: -2%; animation-delay: 0.8s; background: #dfeaf6; border-bottom-right-radius: 0.3rem; }
.hero__bubble--c { bottom: 2%; left: 8%; animation-delay: 1.2s; border-bottom-left-radius: 0.3rem; }

.what { margin-top: 2rem; }
.eco { color: inherit; text-decoration: none; transition: transform 0.15s ease, box-shadow 0.15s ease; }
.eco:hover { transform: translateY(-2px); box-shadow: 0 10px 24px rgba(29, 33, 38, 0.08); }
@media (min-width: 901px) { .what { grid-template-columns: repeat(3, minmax(0, 1fr)); } }
.what__ico { color: var(--accent); margin-bottom: 0.8rem; }

.center { justify-content: center; margin-top: 2rem; }

@media (max-width: 900px) {
  .hero__grid, .who, .own { grid-template-columns: 1fr; }
  .hero__art { min-height: 18rem; order: -1; }
  .hero__bubble { font-size: 0.82rem; max-width: 12rem; }
  /* keep the potato's eye visible on narrow screens */
  .hero__bubble--b { top: auto; bottom: 31%; right: 0; }
}
.fred {
  display: grid;
  gap: 2.5rem;
  grid-template-columns: minmax(0, 1fr) minmax(0, 1.25fr);
  align-items: center;
}
@media (max-width: 860px) {
  .fred { grid-template-columns: 1fr; }
}
.graph { scroll-margin-top: calc(4.5rem + var(--strip-h, 0px)); }
.graph__fig { margin-top: 2rem; }
.graph__real { margin-top: 2rem; }
.graph__real h3 { font-size: 1.15rem; margin: 0.3rem 0 0.35rem; }
.graph__real p { margin: 0; color: var(--ink-soft); font-size: 0.96rem; }
.graph__with { font-size: 0.75rem; font-weight: 700; letter-spacing: 0.04em; text-transform: uppercase; color: var(--mute); }
.what h3 { font-size: 1.15rem; }
.what p { margin: 0; color: var(--ink-soft); font-size: 0.97rem; }

.tabs { display: flex; flex-wrap: wrap; gap: 0.5rem; margin-top: 1.75rem; }
.tab {
  appearance: none;
  display: inline-flex;
  align-items: center;
  gap: 0.5rem;
  padding: 0.6rem 1.1rem;
  border: 1px solid var(--line);
  border-radius: 999px;
  background: var(--card);
  color: var(--ink-soft);
  font: inherit;
  font-weight: 700;
  cursor: pointer;
  transition: border-color 0.2s ease, background 0.2s ease, color 0.2s ease;
}
.tab:hover { border-color: rgba(63, 111, 42, 0.4); }
.tab.is-on { background: var(--accent); border-color: var(--accent); color: #fff; }
.who {
  margin-top: 2rem;
  display: grid;
  gap: 2.5rem;
  grid-template-columns: 1fr 1.4fr;
  align-items: start;
}
.who__text h3 { font-size: clamp(1.25rem, 2.6vw, 1.6rem); margin-bottom: 1rem; }
.who__text .list-check { margin-bottom: 1.5rem; }
.who__text .list-check li { color: var(--ink-soft); }
.who__day { color: var(--ink-soft); margin: 0 0 1.5rem; }

.own { display: grid; gap: 2.5rem; grid-template-columns: 1fr 1.1fr; align-items: center; }

/* proof strip */
.proof { background: var(--card); border-block: 1px solid var(--line); }
.proof__row { display: grid; grid-template-columns: repeat(5, minmax(0, 1fr)); }
.proof__item {
  display: flex; flex-direction: column; gap: 0.2rem;
  padding: 1.4rem 1.1rem; color: inherit; text-decoration: none;
  border-left: 1px solid var(--line);
}
.proof__item:first-child { border-left: 0; }
.proof__item strong { font-family: var(--font-display); font-size: clamp(1.35rem, 2.4vw, 1.7rem); color: var(--accent); line-height: 1.1; }
.proof__item span { font-size: 0.86rem; color: var(--ink-soft); line-height: 1.35; }
.proof__item--link:hover strong { text-decoration: underline; text-underline-offset: 0.2em; }
@media (max-width: 900px) {
  .proof__row { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .proof__item { border-left: 0; border-top: 1px solid var(--line); }
  .proof__item:nth-child(-n + 2) { border-top: 0; }
  .proof__item:last-child { grid-column: 1 / -1; }
}

/* comparison */
.cmp { margin-top: 2rem; padding: 0; overflow: hidden; }
.cmp__row { display: grid; grid-template-columns: minmax(9rem, 0.8fr) 1fr 1.15fr; border-top: 1px solid var(--line); }
.cmp__row:first-child { border-top: 0; }
.cmp__row > span { padding: 1rem 1.25rem; line-height: 1.4; }
.cmp__head > span { background: var(--tan-soft); font-size: 0.78rem; font-weight: 700; letter-spacing: 0.08em; text-transform: uppercase; color: var(--mute); }
.cmp__head .cmp__bia { display: flex; align-items: center; gap: 0.45rem; color: var(--accent-deep); background: #eef5e6; }
.cmp__mark { width: 1.5rem; height: 1.5rem; }
.cmp__topic { font-weight: 700; }
.cmp__them { color: var(--ink-soft); }
.cmp__us { color: var(--accent-deep); font-weight: 600; background: #f6faf2; }
@media (max-width: 700px) {
  .cmp__row { grid-template-columns: 1fr 1fr; }
  .cmp__topic { grid-column: 1 / -1; padding-bottom: 0 !important; }
  .cmp__head > span:first-child { display: none; }
}

/* research */
.research__studies { margin-top: 2rem; align-items: stretch; }
.research__study { display: flex; flex-direction: column; gap: 0.8rem; }
.research__study h3 { font-size: 1.5rem; margin: 0; }
.research__study p { margin: 0; color: var(--ink-soft); }
.research__study ul { margin: 0 0 0.6rem; padding: 0; list-style: none; display: grid; gap: 0.8rem; color: var(--ink-soft); }
.research__study li strong { display: block; font-family: var(--font-display); font-size: 1.6rem; line-height: 1.15; color: var(--accent); }
.research__study .btn { align-self: flex-start; margin-top: auto; }

/* pricing */
.pricing__head { text-align: center; }
.pricing__head .section-lead { margin-inline: auto; }
.plans { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 1.5rem; max-width: 56rem; margin: 2.5rem auto 0; }
.plan { position: relative; display: flex; flex-direction: column; padding: 2rem; }
.plan h3 { font-size: 1.35rem; margin-bottom: 0.6rem; }
.plan__price { margin: 0; color: var(--ink); }
.plan__price strong { font-family: var(--font-display); font-size: 2.6rem; line-height: 1; }
.plan__price small { font-size: 0.95rem; color: var(--mute); margin-right: 0.4rem; }
.plan__note { margin: 0.3rem 0 1.25rem; font-size: 0.92rem; color: var(--mute); }
.plan .list-check { margin-bottom: 1.75rem; }
.plan .list-check li { color: var(--ink-soft); }
.plan__cta { margin-top: auto; justify-content: center; }
.plan--hot { border: 2px solid var(--accent); box-shadow: 0 1px 2px rgba(29, 33, 38, 0.05), 0 18px 40px rgba(63, 111, 42, 0.16); }
.plan__tag {
  position: absolute; top: -0.85rem; left: 2rem;
  background: var(--accent); color: #fff; font-size: 0.75rem; font-weight: 700;
  letter-spacing: 0.06em; text-transform: uppercase; padding: 0.3rem 0.75rem; border-radius: 999px;
}
.pricing__vat { text-align: center; margin-top: 1.5rem; font-size: 0.88rem; color: var(--mute); }
@media (max-width: 760px) { .plans { grid-template-columns: 1fr; } }

/* faq */
.faq { display: grid; gap: 2.5rem; grid-template-columns: 1fr 1.6fr; align-items: start; }
.faq__list { border-top: 1px solid var(--line); }
.faq__item { border-bottom: 1px solid var(--line); }
.faq__item summary {
  cursor: pointer; list-style: none; padding: 1.1rem 2rem 1.1rem 0; position: relative;
  font-weight: 700; font-size: 1.05rem;
}
.faq__item summary::-webkit-details-marker { display: none; }
.faq__item summary::after { content: '+'; position: absolute; right: 0.25rem; top: 0.9rem; font-size: 1.4rem; color: var(--accent); transition: transform 0.2s ease; }
.faq__item[open] summary::after { transform: rotate(45deg); }
.faq__item p { margin: 0 0 1.2rem; color: var(--ink-soft); max-width: 44rem; }
@media (max-width: 900px) { .faq { grid-template-columns: 1fr; } }
@media (max-width: 900px) {
  .who, .own { grid-template-columns: 1fr; }
  .hero__bubble { max-width: 13.5rem; }
}
</style>
