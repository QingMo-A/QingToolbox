<script setup lang="ts">
import { computed } from 'vue'

const props = defineProps<{
  deviceName: string
  appName: string
  title: string
  label: string
  closeLabel: string
  /** Relative arrival time, already worded for the reader ("刚刚"). */
  time?: string
  copyLabel?: string
  /** A one-time code the message carries gets its own copy button. */
  code?: string | null
  codeLabel?: string
  copiedLabel?: string
  copied?: boolean
  expanded?: boolean
  /** Display time the close ring drains over, in milliseconds. */
  countdownMs?: number
  /** The ring holds exactly when the card's timer does. */
  countdownPaused?: boolean
}>()
defineEmits<{ close: []; copy: [text: string] }>()

// Module messages read "模块 · id" as their app, so the sender is the module.
const source = computed(() => (props.appName.includes('·') ? props.deviceName : props.appName) || props.deviceName)
const mark = computed(() => Array.from(source.value.trim())[0]?.toUpperCase() ?? '•')
const hue = computed(() => {
  let hash = 0
  for (const char of source.value) hash = (hash * 31 + (char.codePointAt(0) ?? 0)) % 360
  return hash
})
const whole = computed(() => `${props.title}\n${props.label}`)
</script>

<template>
  <section class="q-info-popup" :class="{ 'is-expanded': expanded }" :style="{ '--q-info-hue': hue }" role="status" aria-live="polite">
    <span class="q-info-popup-mark" aria-hidden="true">{{ mark }}</span>
    <div class="q-info-popup-content">
      <div class="q-info-popup-source">
        <strong class="q-info-popup-device">{{ deviceName }}</strong>
        <span class="q-info-popup-app">{{ appName }}</span>
        <time v-if="time" class="q-info-popup-time">{{ time }}</time>
      </div>
      <h2 class="q-info-popup-title">{{ title }}</h2>
      <p v-if="label" class="q-info-popup-label">{{ label }}</p>
      <button v-if="code" type="button" class="q-info-popup-code" :class="{ 'is-copied': copied }" @click.stop="$emit('copy', code)">
        <span>{{ copied ? copiedLabel : codeLabel }}</span><b>{{ code }}</b>
      </button>
    </div>
    <div class="q-info-popup-tools">
      <button type="button" class="q-info-popup-close" :aria-label="closeLabel" :title="closeLabel" @click.stop="$emit('close')">
        <svg v-if="countdownMs && countdownMs > 0" class="q-info-popup-ring" viewBox="0 0 28 28" aria-hidden="true">
          <circle class="q-info-popup-ring-track" cx="14" cy="14" r="12.5" />
          <circle class="q-info-popup-ring-fill" cx="14" cy="14" r="12.5" pathLength="100"
            :style="{ animationDuration: `${countdownMs}ms`, animationPlayState: countdownPaused ? 'paused' : 'running' }" />
        </svg>
        <svg class="q-info-popup-glyph" viewBox="0 0 12 12" aria-hidden="true"><path d="m3 3 6 6M9 3 3 9" /></svg>
      </button>
      <button v-if="copyLabel" type="button" class="q-info-popup-copy" :class="{ 'is-copied': copied && !code }" :aria-label="copyLabel" :title="copyLabel" @click.stop="$emit('copy', whole)">
        <svg v-if="copied && !code" viewBox="0 0 16 16" aria-hidden="true"><path d="m3.5 8.5 3 3 6-7" /></svg>
        <svg v-else viewBox="0 0 16 16" aria-hidden="true"><rect x="5.5" y="5.5" width="7.5" height="8" rx="2" /><path d="M10.5 3.5V3a1.5 1.5 0 0 0-1.5-1.5H4.5A1.5 1.5 0 0 0 3 3v5.5A1.5 1.5 0 0 0 4.5 10H5" /></svg>
      </button>
    </div>
  </section>
</template>

<style scoped>
.q-info-popup {
  --q-info-accent: color-mix(in oklab, hsl(var(--q-info-hue) 68% 50%) 58%, var(--q-brand));
  --q-info-card: var(--q-card, var(--q-surface));
  --q-info-radius: min(var(--q-radius-lg, 18px), 20px);
  --q-info-glow: 0 0 0 transparent;
  position: relative; display: grid; grid-template-columns: 38px minmax(0, 1fr) auto; gap: 12px; align-items: start;
  box-sizing: border-box; width: 100%; padding: 13px 10px 13px 13px; overflow: hidden;
  border: 1px solid color-mix(in srgb, var(--q-border) 80%, transparent); border-radius: var(--q-info-radius);
  /* Translucent theme cards sit on their own page colour, never on the desktop. */
  background:
    radial-gradient(120% 90% at 0 0, color-mix(in srgb, var(--q-info-accent) 9%, transparent), transparent 60%),
    linear-gradient(var(--q-info-card), var(--q-info-card)), var(--q-bg, var(--q-surface));
  color: var(--q-text); cursor: default; user-select: none;
  box-shadow:
    inset 0 1px 0 color-mix(in srgb, var(--q-info-card) 82%, white),
    0 1px 2px rgba(10, 18, 34, .07),
    0 8px 18px -6px rgba(10, 18, 34, .16),
    0 22px 40px -16px rgba(10, 18, 34, .28),
    var(--q-info-glow);
}
/* Each skin keeps its own character: gold hairline, neon bloom, hard offset. */
:root[data-appearance-preset='neon-circuit'] .q-info-popup { --q-info-glow: 0 0 26px -6px rgba(212, 175, 55, .22); }
:root[data-appearance-preset='aurora-flow'] .q-info-popup { --q-info-glow: 0 0 28px -8px rgba(255, 43, 214, .32); }
:root[data-appearance-preset='qing-nova'] .q-info-popup { border-width: 2px; box-shadow: 5px 5px 0 var(--q-border); }
.q-info-popup-mark {
  display: grid; place-items: center; width: 38px; height: 38px; border-radius: calc(var(--q-info-radius) * .62);
  background: linear-gradient(150deg, color-mix(in oklab, var(--q-info-accent) 82%, white), var(--q-info-accent));
  color: #fff; font-size: 17px; font-weight: 750; line-height: 1;
  box-shadow: inset 0 1px 0 rgba(255, 255, 255, .35), 0 4px 10px -3px color-mix(in srgb, var(--q-info-accent) 60%, transparent);
}
.q-info-popup-content { display: grid; min-width: 0; padding-top: 1px; }
.q-info-popup-source { display: flex; align-items: baseline; gap: 6px; min-width: 0; color: var(--q-text-2); font-size: 12px; line-height: 1.35; }
.q-info-popup-device { overflow: hidden; flex: 0 1 auto; color: var(--q-text); font-weight: 650; text-overflow: ellipsis; white-space: nowrap; }
.q-info-popup-app { overflow: hidden; flex: 0 1 auto; min-width: 0; color: var(--q-text-2); text-overflow: ellipsis; white-space: nowrap; }
.q-info-popup-app::before { content: '·'; margin-right: 6px; color: var(--q-text-3); }
.q-info-popup-time { flex: none; margin-left: auto; color: var(--q-text-3); font-size: 11px; font-variant-numeric: tabular-nums; white-space: nowrap; }
.q-info-popup-title { overflow: hidden; margin: 4px 0 0; font-size: 14.5px; font-weight: 700; line-height: 1.35; letter-spacing: -.005em; text-overflow: ellipsis; white-space: nowrap; }
.q-info-popup-label {
  display: -webkit-box; overflow: hidden; max-height: calc(2 * 1.45em); margin: 3px 0 0;
  color: var(--q-text-2); font-size: 13px; line-height: 1.45; white-space: pre-wrap; overflow-wrap: anywhere;
  -webkit-box-orient: vertical; -webkit-line-clamp: 2; transition: max-height 260ms cubic-bezier(.2, .8, .2, 1);
}
.is-expanded .q-info-popup-title { white-space: normal; overflow-wrap: anywhere; }
.is-expanded .q-info-popup-label { display: block; max-height: 220px; overflow-y: auto; -webkit-line-clamp: unset; user-select: text; scrollbar-width: thin; }
.q-info-popup-code {
  display: inline-flex; align-items: baseline; gap: 8px; justify-self: start; max-width: 100%; margin-top: 9px; padding: 6px 11px;
  border: 1px solid color-mix(in srgb, var(--q-info-accent) 30%, transparent); border-radius: 10px;
  background: color-mix(in srgb, var(--q-info-accent) 10%, var(--q-info-card)); color: var(--q-text-2);
  font: inherit; font-size: 12px; cursor: pointer; transition: background 160ms ease, border-color 160ms ease, transform 160ms ease;
}
.q-info-popup-code b { color: var(--q-text); font-size: 14px; font-variant-numeric: tabular-nums; letter-spacing: .14em; }
.q-info-popup-code:hover { border-color: color-mix(in srgb, var(--q-info-accent) 55%, transparent); background: color-mix(in srgb, var(--q-info-accent) 16%, var(--q-info-card)); }
.q-info-popup-code:active { transform: scale(.97); }
.q-info-popup-code.is-copied { border-color: color-mix(in srgb, var(--q-success) 50%, transparent); background: color-mix(in srgb, var(--q-success) 12%, var(--q-info-card)); color: var(--q-success); }
.q-info-popup-tools { display: grid; justify-items: center; gap: 4px; margin: -3px 0 -3px; }
.q-info-popup-tools button {
  position: relative; display: grid; place-items: center; width: 28px; height: 28px; padding: 0; border: 0; border-radius: 50%;
  background: transparent; color: var(--q-text-3); cursor: pointer; transition: background 140ms ease, color 140ms ease, opacity 160ms ease, transform 140ms ease;
}
.q-info-popup-tools button:hover { background: color-mix(in srgb, var(--q-text) 8%, transparent); color: var(--q-text); }
.q-info-popup-tools button:active { transform: scale(.92); }
.q-info-popup-glyph { width: 11px; height: 11px; fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; }
.q-info-popup-copy svg { width: 15px; height: 15px; fill: none; stroke: currentColor; stroke-width: 1.4; stroke-linecap: round; stroke-linejoin: round; }
.q-info-popup-copy { opacity: 0; }
.q-info-popup:hover .q-info-popup-copy, .is-expanded .q-info-popup-copy, .q-info-popup-copy:focus-visible, .q-info-popup-copy.is-copied { opacity: 1; }
.q-info-popup-copy.is-copied { color: var(--q-success); }
.q-info-popup-ring { position: absolute; inset: 0; width: 28px; height: 28px; transform: rotate(-90deg); pointer-events: none; }
.q-info-popup-ring circle { fill: none; stroke-width: 2; }
.q-info-popup-ring-track { stroke: color-mix(in srgb, var(--q-text) 9%, transparent); }
.q-info-popup-ring-fill {
  stroke: var(--q-info-accent); stroke-linecap: round; stroke-dasharray: 100; stroke-dashoffset: 0;
  animation-name: q-info-popup-drain; animation-timing-function: linear; animation-fill-mode: forwards;
}
@keyframes q-info-popup-drain { to { stroke-dashoffset: 100; } }
@media (prefers-reduced-motion: reduce) { .q-info-popup-label, .q-info-popup-code { transition: none; } }
</style>
