<template>
  <div class="marks-wrap" tabindex="0" role="region" :aria-label="$t('compare:matrix_title')">
    <table class="marks">
      <thead>
        <tr>
          <th scope="col"><span class="sr-only">{{ $t('compare:comparisons') }}</span></th>
          <th v-for="c in MATRIX_COLS" :key="c" scope="col">{{ $t(`compare:m_${c}`) }}</th>
        </tr>
      </thead>
      <tbody>
        <tr class="marks__bia">
          <th scope="row"><span class="marks__name">bia</span></th>
          <td v-for="c in MATRIX_COLS" :key="c"><span class="mark mark--yes">{{ $t('compare:v_yes') }}</span></td>
        </tr>
        <tr v-for="r in rows" :key="r.id">
          <th scope="row">
            <NuxtLink v-if="links" :to="$lp(`/compare/${compareSlug(r.id)}`)" class="marks__name">{{ $t(`compare:items.${r.id}.name`) }}</NuxtLink>
            <span v-else class="marks__name">{{ $t(`compare:items.${r.id}.name`) }}</span>
          </th>
          <td v-for="c in MATRIX_COLS" :key="c"><span class="mark" :class="`mark--${r.marks[c]}`">{{ $t(`compare:v_${r.marks[c]}`) }}</span></td>
        </tr>
      </tbody>
    </table>
  </div>
</template>

<script setup lang="ts">
import { MATRIX_COLS, compareSlug, type Rival } from '~/data/compare'

defineProps<{ rows: Rival[]; links?: boolean }>()
</script>

<style scoped>
.marks-wrap { overflow-x: auto; border: 1px solid var(--line); border-radius: var(--radius); background: var(--card); box-shadow: var(--shadow); }
.marks { width: 100%; border-collapse: collapse; min-width: 46rem; font-size: 0.92rem; }
.marks th, .marks td { padding: 0.7rem 0.6rem; border-bottom: 1px solid var(--line); text-align: center; vertical-align: middle; }
.marks thead th { font-size: 0.8rem; font-weight: 700; color: var(--ink-soft); line-height: 1.25; vertical-align: bottom; }
.marks tbody th { text-align: left; white-space: nowrap; position: sticky; left: 0; background: var(--card); }
.marks tbody tr:last-child th, .marks tbody tr:last-child td { border-bottom: 0; }
.marks__name { font-weight: 700; color: var(--ink); text-decoration: none; }
a.marks__name:hover { color: var(--accent); text-decoration: underline; }
.marks__bia th, .marks__bia td { background: var(--accent-soft); }
.marks__bia .marks__name { font-family: var(--font-display); font-size: 1.15rem; color: var(--accent-deep); }
.mark { display: inline-block; min-width: 4.6rem; padding: 0.2rem 0.55rem; border-radius: 999px; font-size: 0.8rem; font-weight: 700; white-space: nowrap; }
.mark--yes { background: var(--accent); color: #fff; }
.mark--part { background: var(--tan-soft); color: #7a5524; }
.mark--no { background: #f1e3e3; color: #8a3a3a; }
.mark--unk { background: transparent; color: var(--mute); font-weight: 600; }
</style>
