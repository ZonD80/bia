<template>
  <div class="copyblock">
    <pre class="copyblock__pre"><slot>{{ text }}</slot></pre>
    <button
      type="button"
      class="copyblock__btn"
      :class="{ 'is-done': done }"
      :aria-label="done ? $t('common:copied') : $t('common:copy')"
      @click="copy"
    >
      <svg v-if="!done" viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
        <rect x="9" y="9" width="11" height="11" rx="2" fill="none" stroke="currentColor" stroke-width="2" />
        <path d="M5 15V5a2 2 0 0 1 2-2h8" fill="none" stroke="currentColor" stroke-width="2" />
      </svg>
      <svg v-else viewBox="0 0 24 24" width="14" height="14" aria-hidden="true">
        <path d="M5 12l5 5L20 7" fill="none" stroke="currentColor" stroke-width="2.5" />
      </svg>
      <span>{{ done ? $t('common:copied') : $t('common:copy') }}</span>
    </button>
  </div>
</template>

<script setup lang="ts">
// A <pre> with a copy button. The copied text is `text` as is (line continuations included).
// The caller's class (e.g. `screen`) lands on the outer box: a page's scoped styles reach a child
// component's root element only, never the <pre> inside it.
const props = defineProps<{ text: string }>()
const done = ref(false)
let timer: ReturnType<typeof setTimeout> | undefined

async function copy() {
  try {
    await navigator.clipboard.writeText(props.text)
  } catch {
    // older browsers / non-secure contexts
    const ta = document.createElement('textarea')
    ta.value = props.text
    ta.setAttribute('readonly', '')
    ta.style.position = 'fixed'
    ta.style.opacity = '0'
    document.body.appendChild(ta)
    ta.select()
    document.execCommand('copy')
    ta.remove()
  }
  done.value = true
  clearTimeout(timer)
  timer = setTimeout(() => (done.value = false), 1800)
}
</script>

<style scoped>
.copyblock { position: relative; }
.copyblock__pre {
  margin: 0;
  padding: 0 5.5rem 0 0;
  background: none;
  color: inherit;
  font-size: inherit;
  line-height: inherit;
  overflow-x: auto;
}
.copyblock__btn {
  position: absolute;
  top: 0.45rem;
  right: 0.45rem;
  display: inline-flex;
  align-items: center;
  gap: 0.3rem;
  padding: 0.25rem 0.55rem;
  border: 1px solid rgba(255, 255, 255, 0.2);
  border-radius: 0.35rem;
  background: rgba(255, 255, 255, 0.08);
  color: #e8ece4;
  font: inherit;
  font-size: 0.75rem;
  line-height: 1.2;
  cursor: pointer;
}
.copyblock__btn:hover { background: rgba(255, 255, 255, 0.16); }
.copyblock__btn:focus-visible { outline: 2px solid #9fd36b; outline-offset: 1px; }
.copyblock__btn.is-done { color: #9fd36b; border-color: rgba(159, 211, 107, 0.5); }
</style>
