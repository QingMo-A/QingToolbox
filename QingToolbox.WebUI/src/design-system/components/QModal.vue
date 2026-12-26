<script setup lang="ts">
import { nextTick, ref, useId, watch } from 'vue'

const props = withDefaults(defineProps<{ open: boolean; title: string; busy?: boolean; closeLabel?: string; panelClass?: string; layerClass?: string; backdropClose?: boolean }>(), { busy: false, closeLabel: 'Close dialog', backdropClose: true })
const emit = defineEmits<{ close: [] }>()
const titleId = useId()
const panel = ref<HTMLElement | null>(null)
const nudged = ref(false)
let previousFocus: HTMLElement | null = null
let nudgeTimer: ReturnType<typeof setTimeout> | undefined

watch(() => props.open, async open => {
  if (open) {
    previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null
    await nextTick()
    // Start where typing is expected; dialogs without a field keep focus on the
    // panel so Enter cannot fire an action the reader has not looked at yet.
    const field = panel.value?.querySelector<HTMLInputElement | HTMLTextAreaElement>('.q-modal-content :is(input, textarea):not([disabled])')
    if (field) { field.focus(); field.select?.() } else panel.value?.focus()
  } else {
    previousFocus?.focus()
    previousFocus = null
  }
}, { immediate: true })

function requestClose() {
  if (!props.busy) emit('close')
}

/** A dialog that must be answered points back at itself instead of closing. */
function backdrop() {
  if (props.backdropClose) { requestClose(); return }
  nudged.value = false
  if (nudgeTimer) clearTimeout(nudgeTimer)
  requestAnimationFrame(() => { nudged.value = true; nudgeTimer = setTimeout(() => { nudged.value = false }, 420) })
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); requestClose(); return }
  if (event.key !== 'Tab' || !panel.value) return
  const focusable = [...panel.value.querySelectorAll<HTMLElement>('button:not([disabled]),input:not([disabled]),textarea:not([disabled]),select:not([disabled]),a[href],[tabindex]:not([tabindex="-1"])')]
    .filter(element => element.getClientRects().length > 0)
  if (focusable.length === 0) { event.preventDefault(); panel.value.focus(); return }
  const first = focusable[0]
  const last = focusable[focusable.length - 1]
  if (event.shiftKey && (document.activeElement === first || document.activeElement === panel.value)) { event.preventDefault(); last.focus() }
  else if (!event.shiftKey && (document.activeElement === last || document.activeElement === panel.value)) { event.preventDefault(); first.focus() }
}
</script>

<template>
  <Teleport to="body">
    <Transition name="q-modal">
      <div v-if="open" class="q-modal-layer" :class="layerClass" @click.self="backdrop" @keydown="onKeydown">
        <section ref="panel" class="q-modal-card" :class="[panelClass, { 'is-nudged': nudged }]" tabindex="-1" role="dialog" aria-modal="true" :aria-labelledby="titleId" :aria-busy="busy || undefined">
          <header class="q-modal-header">
            <div class="q-modal-heading"><slot name="eyebrow" /><h2 :id="titleId">{{ title }}</h2></div>
            <button type="button" class="q-modal-close" :disabled="busy" :aria-label="closeLabel" :title="closeLabel" @click="requestClose">
              <svg viewBox="0 0 12 12" aria-hidden="true"><path d="m3 3 6 6M9 3 3 9" /></svg>
            </button>
          </header>
          <div class="q-modal-content"><slot /></div>
          <footer v-if="$slots.actions" class="q-modal-actions"><slot name="actions" /></footer>
        </section>
      </div>
    </Transition>
  </Teleport>
</template>

<style scoped>
.q-modal-layer{position:fixed;inset:0;z-index:1200;display:grid;place-items:center;padding:22px;background:color-mix(in srgb,var(--q-text) 26%,transparent);backdrop-filter:blur(5px)}
.q-modal-card{width:min(100%,440px);max-height:min(82vh,640px);overflow:auto;border:1px solid color-mix(in srgb,var(--q-border) 85%,transparent);border-radius:min(var(--q-radius-lg,18px),20px);background:var(--q-surface);color:var(--q-text);box-shadow:inset 0 1px 0 color-mix(in srgb,var(--q-surface) 82%,white),0 1px 3px rgba(10,18,34,.08),0 12px 28px -10px rgba(10,18,34,.22),0 32px 72px -20px rgba(10,18,34,.34);outline:none;scrollbar-width:thin}
.q-modal-card:focus,.q-modal-card:focus-visible{outline:none}
.q-modal-header{display:flex;align-items:flex-start;justify-content:space-between;gap:14px;padding:20px 16px 0 22px}.q-modal-heading{display:grid;gap:6px;min-width:0;padding-top:2px}.q-modal-header h2{margin:0;font-size:18px;font-weight:700;letter-spacing:-.02em;line-height:1.3}
.q-modal-close{display:grid;flex:none;place-items:center;width:30px;height:30px;padding:0;border:1px solid transparent;border-radius:50%;background:transparent;color:var(--q-text-2);cursor:pointer;transition:background 140ms ease,color 140ms ease,transform 140ms ease}.q-modal-close svg{width:12px;height:12px;fill:none;stroke:currentColor;stroke-width:1.7;stroke-linecap:round}.q-modal-close:hover:not(:disabled){background:color-mix(in srgb,var(--q-text) 8%,transparent);color:var(--q-text)}.q-modal-close:active:not(:disabled){transform:scale(.92)}.q-modal-close:disabled{opacity:.45;cursor:default}
.q-modal-content{display:grid;gap:12px;padding:14px 22px 20px}.q-modal-actions{display:flex;justify-content:flex-end;flex-wrap:wrap;gap:9px;padding:14px 22px 20px;border-top:1px solid color-mix(in srgb,var(--q-border) 70%,transparent);background:color-mix(in srgb,var(--q-surface-soft) 55%,transparent)}
.q-modal-enter-active{transition:opacity 200ms ease}.q-modal-leave-active{transition:opacity 170ms ease 30ms}
.q-modal-enter-active .q-modal-card{transition:opacity 200ms ease,transform 420ms linear(0,0.043,0.147,0.278,0.415,0.545,0.661,0.758,0.836,0.897,0.942,0.974,0.996,1.009,1.016,1.02,1.02,1.019,1.016,1.013,1.011,1.008,1.006,1.004,1.003,1.002,1.001,1,1,1,1,1,1)}
.q-modal-leave-active .q-modal-card{transition:opacity 160ms ease,transform 180ms cubic-bezier(.4,0,1,1)}
.q-modal-enter-from,.q-modal-leave-to{opacity:0}.q-modal-enter-from .q-modal-card{opacity:0;transform:translateY(10px) scale(.965)}.q-modal-leave-to .q-modal-card{opacity:0;transform:translateY(4px) scale(.985)}
.q-modal-card.is-nudged{animation:q-modal-nudge 380ms cubic-bezier(.3,.7,.3,1)}
@keyframes q-modal-nudge{0%{transform:scale(1)}30%{transform:scale(1.025)}60%{transform:scale(.995)}100%{transform:scale(1)}}
@media(prefers-reduced-motion:reduce){.q-modal-enter-active,.q-modal-leave-active,.q-modal-enter-active .q-modal-card,.q-modal-leave-active .q-modal-card{transition:none}.q-modal-card.is-nudged{animation:none}}
</style>
