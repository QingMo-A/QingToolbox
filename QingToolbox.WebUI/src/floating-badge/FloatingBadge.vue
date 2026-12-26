<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import markUrl from '../assets/QingToolbox.Mark.svg'

import QIcon from '../design-system/components/QIcon.vue'

type Targets = { items: { id: string; name: string; platform: string; intimate: boolean }[]; total: number; first: number; up: boolean; hover: number | null }
const targets = ref<Targets | null>(null)
const transfer = ref<'sending' | 'success' | 'idle'>('idle')
let resetTransfer: ReturnType<typeof setTimeout> | undefined
function transferFeedback(phase: typeof transfer.value) {
  clearTimeout(resetTransfer)
  transfer.value = phase
  if (phase === 'success') resetTransfer = setTimeout(() => { transfer.value = 'idle' }, 1700)
}
function showTargets(next: Targets | null) { targets.value = next }

type PointerOrigin = { x: number; y: number }

const origin = ref<PointerOrigin | null>(null)
const dragging = ref(false)
const busy = ref(false)
const badgeButton = ref<HTMLButtonElement | null>(null)
const listeners: UnlistenFn[] = []
let disposed = false
let latestGeneration = 0
let arrival: Animation | undefined
const tilt = ref(0)
function motion(speed: number | null) {
  if (!dragging.value) return
  if (speed !== null) {
    tilt.value = tilt.value * .64 - speed * 4
    return
  }
  const angle = tilt.value
  tilt.value = 0
  dragging.value = false
  origin.value = null
  window.removeEventListener('pointerup', onPointerUp)
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return
  arrival?.cancel()
  arrival = badgeButton.value?.animate?.([
    { transform: `rotate(${angle}deg) scale(.94)` },
    { transform: `rotate(${-angle * .32}deg) scale(1.065)`, offset: .35 },
    { transform: 'scale(.985)', offset: .68 }, { transform: 'scale(1)' },
  ], { duration: 360, easing: 'cubic-bezier(.2,.72,.28,1)' })
}
let paintFrame = 0
let finishPaint: (() => void) | undefined

function nextPaint(): Promise<void> {
  return new Promise(resolve => {
    finishPaint = resolve
    paintFrame = requestAnimationFrame(() => {
      paintFrame = requestAnimationFrame(() => { finishPaint = undefined; resolve() })
    })
  })
}

async function prepare({ generation }: { generation: number }): Promise<void> {
  latestGeneration = generation
  arrival?.cancel()
  await nextTick()
  await nextPaint()
  if (disposed || generation !== latestGeneration) return
  const animate = !window.matchMedia('(prefers-reduced-motion: reduce)').matches
  await invoke('acknowledge_floating_badge_presentation', { generation, animate }).catch(() => undefined)
}

function arrived({ generation, animate }: { generation: number; animate: boolean }): void {
  if (disposed || generation !== latestGeneration || !animate || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return
  arrival?.cancel()
  arrival = badgeButton.value?.animate([
    { transform: 'scale(.9)' }, { transform: 'scale(1.1)', offset: .45 }, { transform: 'scale(1)' },
  ], { duration: 280, easing: 'cubic-bezier(.2,.8,.2,1)' })
}

async function restoreMain() {
  if (busy.value) return
  busy.value = true
  try {
    await invoke('show_main_from_floating_badge')
  } finally {
    busy.value = false
  }
}

function onPointerDown(event: PointerEvent) {
  if (event.button !== 0) return
  origin.value = { x: event.screenX, y: event.screenY }
  dragging.value = false
  window.addEventListener('pointermove', onPointerMove)
  window.addEventListener('pointerup', onPointerUp, { once: true })
}

function onPointerMove(event: PointerEvent) {
  const start = origin.value
  if (!start || dragging.value) return
  if (Math.hypot(event.screenX - start.x, event.screenY - start.y) < 5) return
  dragging.value = true
  arrival?.cancel()
  tilt.value = -Math.sign(event.screenX - start.x) * 5
  window.removeEventListener('pointermove', onPointerMove)
  void invoke('start_floating_badge_drag')
    .catch(() => motion(null))
}

function onPointerUp() {
  window.removeEventListener('pointermove', onPointerMove)
  const shouldRestore = origin.value !== null && !dragging.value
  origin.value = null
  if (dragging.value) motion(null)
  if (shouldRestore) void restoreMain()
}

function onKeydown(event: KeyboardEvent) {
  if (event.key !== 'Enter' && event.key !== ' ') return
  event.preventDefault()
  void restoreMain()
}

onMounted(async () => {
  // Resize only after WebView2 has mounted the document. Doing this during
  // Rust setup can retain Windows' decorated minimum width or leave an empty
  // transparent composition surface on some DPI configurations.
  try {
    for (const [event, callback] of [
      ['badge:motion', motion],
      ['badge:targets', showTargets], ['badge:transfer', transferFeedback],
      ['floating-badge:prepare', prepare], ['floating-badge:arrived', arrived],
    ] as const) {
      const unlisten = await listen(event, message => { void callback(message.payload as never) }, event.startsWith('badge:') ? { target: 'floating-badge' } : undefined)
      if (disposed) { unlisten(); return }
      listeners.push(unlisten)
    }
    await invoke('prepare_floating_badge_window')
  } catch { /* The host keeps the main window if badge readiness fails. */ }
})

onBeforeUnmount(() => {
  disposed = true
  clearTimeout(resetTransfer)
  listeners.splice(0).forEach(unlisten => unlisten())
  cancelAnimationFrame(paintFrame)
  finishPaint?.()
  arrival?.cancel()
  window.removeEventListener('pointermove', onPointerMove)
  window.removeEventListener('pointerup', onPointerUp)
})
</script>

<template>
  <div v-if="targets" class="drop-tray" :class="{ up: targets.up }">
    <header><img :src="markUrl" alt="" /><div><strong>发送到设备</strong>
      <small>{{ targets.total > 4 ? '滚轮切换 · ' + (targets.first + 1) + '–' + (targets.first + targets.items.length) + ' / ' + targets.total : '拖到设备上松开发送' }}</small></div></header>
    <div class="drop-list">
      <div v-if="!targets.total" class="drop-empty">暂无在线的已配对设备</div>
      <div v-for="(device, i) of targets.items" :key="device.id" class="drop-row" :class="{ hot: targets.hover === targets.first + i }">
        <span><QIcon :name="device.platform === 'android' ? 'phoneDevice' : 'desktopDevice'" :size="20" /></span>
        <div><strong>{{ device.name }}</strong><small>{{ targets.hover === targets.first + i ? '松开发送' : device.intimate ? '亲密设备' : '连接设备' }}</small></div>
        <i />
      </div>
    </div>
  </div>
  <button v-else
    ref="badgeButton"
    class="floating-badge"
    :class="{ dragging }"
    :style="{ '--tilt': tilt + 'deg' }"
    type="button"
    aria-label="打开 QingToolbox"
    :title="transfer === 'sending' ? '正在发送 · 点击查看进度或取消' : transfer === 'success' ? '文件发送成功' : '点击打开 QingToolbox，拖动调整位置'"
    @pointerdown="onPointerDown"
    @keydown="onKeydown"
    @contextmenu.prevent
  >
    <span class="badge-face"><img :src="markUrl" alt="" draggable="false" /></span>
    <span v-if="transfer !== 'idle'" class="transfer-indicator" :class="transfer" role="status"
          :aria-label="transfer === 'success' ? '文件发送成功' : '正在发送'">
      <svg v-if="transfer === 'success'" viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <path d="M5 12.5 10 17.5 19.5 7" stroke="white" stroke-width="3" stroke-linecap="round" stroke-linejoin="round" pathLength="1" />
      </svg>
    </span>
  </button>
</template>

<style>
html.floating-badge-document,
html.floating-badge-document body,
html.floating-badge-document #app {
  width: 100%;
  height: 100%;
  min-width: 0;
  margin: 0;
  overflow: hidden;
  background: transparent !important;
}

.floating-badge {
  position: relative;
  display: block;
  width: calc(100% - 8px);
  height: calc(100% - 8px);
  margin: 4px;
  padding: 0;
  border: 0;
  background: transparent;
  box-shadow: none;
  cursor: grab;
  user-select: none;
  touch-action: none;
  transform-origin: 50% 38%;
  transition: transform 110ms ease-out;
}
.badge-face {
  display:block; position:absolute; inset:0;
  border-radius:26%; transition: transform 230ms cubic-bezier(.2,.82,.26,1.35), filter 200ms;
}
.badge-face::after {
  content:""; position:absolute; inset:4.7%; border-radius:23%;
  background:linear-gradient(140deg,#ffffff54,transparent 52%,#5cf5ff38);
  box-shadow:inset 0 0 0 1px #ffffff87,0 2px 5px #1858d743;
  opacity:0; transition:opacity 180ms;
}
.floating-badge:not(.dragging):is(:hover,:focus-visible) .badge-face { transform:translateY(-1px) scale(1.045); filter:saturate(1.15) }
.floating-badge:not(.dragging):is(:hover,:focus-visible) .badge-face::after { opacity:1 }
.floating-badge:focus-visible { outline:2px solid #79caff; border-radius:26% }
.floating-badge:active { cursor:grabbing; transform:scale(.94) }
.floating-badge.dragging { cursor:grabbing; transform:rotate(var(--tilt)) scale(.94); transition-duration:65ms }
@media(prefers-reduced-motion:reduce) {
  .floating-badge,.floating-badge .badge-face,.badge-face::after { transition:none!important; transform:none!important }
}

.floating-badge img {
  display: block;
  width: 100%;
  height: 100%;
  pointer-events: none;
}
.transfer-indicator {
  position:absolute; pointer-events:none; box-sizing:border-box; border-radius:50%;
  right:-2px; bottom:-2px; width:38%; height:38%; background:#2563eb;
  border:2px solid white; box-shadow:0 1px 4px #12265833;
}
.transfer-indicator.sending::after {
  content:""; position:absolute; inset:3px; border:2px solid #ffffff60;
  border-top-color:white; border-radius:50%; animation:badge-send 900ms linear infinite;
}
.transfer-indicator.success {
  inset:0; margin:auto; width:80%; height:80%; background:#079b68;
  animation:badge-done 1700ms ease both;
}
.transfer-indicator svg { display:block; width:100%; height:100% }
.transfer-indicator path { stroke-dasharray:1; animation:badge-check 340ms 120ms ease-out both }
@keyframes badge-send { to { transform:rotate(360deg) } }
@keyframes badge-check { from { stroke-dashoffset:1 } to { stroke-dashoffset:0 } }
@keyframes badge-done {
  0%,100% { opacity:0; transform:scale(.72) }
  14% { opacity:1; transform:scale(1.06) }
  23%,82% { opacity:1; transform:scale(1) }
}
@media (prefers-reduced-motion:reduce) {
  .transfer-indicator.success, .transfer-indicator path, .transfer-indicator.sending::after { animation:none }
}
.drop-tray {
  box-sizing:border-box; display:flex; flex-direction:column; height:100%; padding:4px 6px;
  border-radius:19px; color:#152542; background:#f6f9ff; box-shadow:inset 0 0 0 1px #abc8ef;
  font:13px/1.4 "Segoe UI","Microsoft YaHei",sans-serif; user-select:none;
}
.drop-tray.up { flex-direction:column-reverse }
.drop-tray header,.drop-row { display:flex; align-items:center; gap:10px; padding:0 10px }
.drop-tray header { height:60px; flex:none }
.drop-tray img,.drop-row span { width:32px; height:32px; flex:none }
.drop-tray strong,.drop-tray small { display:block; white-space:nowrap; text-overflow:ellipsis; overflow:hidden }
.drop-tray small { font-size:11px; opacity:.74 }
.drop-tray div { min-width:0 }
.drop-row { height:51px; margin-bottom:3px; border-radius:13px; background:white; transition:background .14s,color .14s }
.drop-row span { display:grid; place-items:center; border-radius:10px; background:#eaf1ff; color:#2362ec }
.drop-row i { margin-left:auto; width:7px; height:7px; background:#13b78b; border-radius:50%; flex:none }
.drop-row.hot { color:white; background:#225ee9 }
.drop-row.hot i { background:white }
.drop-empty { text-align:center; line-height:51px; font-size:12px }
@media(prefers-color-scheme:dark) {
  .drop-tray { background:#131e32; color:#ecf4ff; box-shadow:inset 0 0 0 1px #475d7c }
  .drop-row { background:#213047 }
}
@media(prefers-reduced-motion:no-preference) {
  .drop-list { animation:badge-reveal 150ms ease-out }
}
@keyframes badge-reveal { from {opacity:.5} to {opacity:1} }
</style>
