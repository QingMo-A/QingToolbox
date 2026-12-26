<script setup lang="ts">
import { computed } from 'vue'
import type { Widget } from '../widgets'
import codex from '../icons/codex.svg?url'
import claude from '../icons/claude.svg?url'
import gemini from '../icons/gemini.svg?url'
import deepseek from '../icons/deepseek.svg?url'
const logos: Record<string,string> = { codex, claude, gemini, deepseek }
const props = defineProps<{ w: Widget; expanded?: boolean }>()
const card = computed(() => props.expanded && props.w.mode === 'card')
const icon = computed(() => props.w.mode === 'icon')
const diameter = computed(() => Math.min(props.expanded ? 80 : 22, props.w.size || (icon.value ? 16 : card.value ? 54 : 22)))
const stroke = computed(() => props.w.thickness ? Math.min(props.w.thickness, diameter.value / 5) : Math.max(1.7, diameter.value * .06))
const percent = computed(() => props.w.percent == null ? props.w.amount || '—' : props.w.percent + '%')
const logo = computed(() => logos[props.w.name] ? { maskImage: 'url("' + logos[props.w.name] + '")' } : {})
</script>
<template>
  <span class="metric" :class="{ card, icon }" :title="w.label + (icon ? '' : ' ' + percent + (w.stale ? '（缓存）' : ''))"
    :style="{ '--d': diameter + 'px', '--width': (card ? Math.max(72, diameter + 16) : diameter + (icon ? 2 : 10)) + 'px' }">
    <span class="dial">
      <svg v-if="!icon" :viewBox="`0 0 ${diameter} ${diameter}`" fill="none" :stroke-width="stroke">
        <g :transform="`translate(${diameter/2} ${diameter/2}) rotate(-90)`">
          <circle :r="(diameter-stroke)/2" stroke="currentColor" opacity=".21" />
          <circle v-if="w.percent" :r="(diameter-stroke)/2" pathLength="100" :stroke-dasharray="`${w.percent} 100`" stroke-linecap="round" :stroke="'#' + w.color.toString(16).padStart(6,'0')" :opacity="w.stale ? .55 : 1" />
        </g>
        <circle v-if="w.stale" cx="82%" cy="82%" r="2" fill="#ffb453" />
      </svg>
      <span v-if="!icon && (w.center === 'percent' || (card && w.center === 'auto'))">{{ percent }}</span>
      <i v-else :class="w.name" :style="logo" />
    </span>
    <span v-if="card" class="caption"><i :class="w.name" :style="logo" /><span>{{ w.label }}</span></span>
  </span>
</template>
<style scoped>
.metric { display:inline-flex; vertical-align:middle; align-items:center; flex-direction:column; width:calc(var(--width)*var(--s,1)); font-weight:400; line-height:1; }
.dial { position:relative; display:grid; place-items:center; width:calc(var(--d)*var(--s,1)); aspect-ratio:1; font-size:calc(var(--d)*var(--s,1)*.245); }
svg { position:absolute; inset:0; width:100%; height:100%; }
i { display:block; flex:none; width:2.08em; height:2.08em; background:currentColor; mask-size:contain; mask-repeat:no-repeat; }
.icon i { width:100%; height:100%; }
.caption { display:flex; max-width:96%; align-items:center; justify-content:center; gap:.3em; height:2.2em; font-size:calc(10px*var(--s,1)); }
.caption i { width:1.2em; height:1.2em; }
.caption span { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
i.phone { box-sizing:border-box; transform:scaleX(.65); border:1.4px solid; border-radius:22%; background:none; }
</style>
