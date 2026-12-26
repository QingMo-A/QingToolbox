<script setup lang="ts">
import { computed, markRaw, nextTick, onBeforeUnmount, onMounted, reactive, ref, watch, watchEffect } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import QInfoPopup from '../design-system/components/QInfoPopup.vue'
import { applyAppearancePreset, readAppearancePreset } from '../design-system/tokens/appearancePresets'
import { applyAppearance } from '../design-system/module/hostAppearance'
import { applyFontPresentation } from '../presentation/fontPresentation'
import type { SettingsFont } from '../contracts/settings'
import { PopupCountdown } from './countdown'
import { verificationCode } from './code'
import { ARRIVE, DEPART, FLING, GLIDE } from './motion'

type Notification = { id: string; deviceName: string; appName: string; title: string; body: string; sourceDevice?: string }
type Stack = { items: Notification[]; corner: string; dismissSeconds: number; animation: boolean; durationMs: number; insetX: number; insetY: number; cardWidth: number }
type Rect = { x: number; y: number; width: number; height: number }
type Countdown = Pick<PopupCountdown, 'start' | 'pause' | 'resume' | 'stop'>
type Card = {
  item: Notification
  code: string | null
  arrived: number
  phase: 'enter' | 'idle' | 'leave'
  /** Arrival springs; later moves glide. */
  arriving: boolean
  flung: boolean
  /** It left from behind the stack, unseen, so it stays unseen. */
  faded: boolean
  /** Staggered start when several cards leave together. */
  delay: number
  /** The host already dropped it: leave without dismissing. */
  gone: boolean
  /** Last laid-out top, so a leaving card exits from where it was. */
  top: number
  height: number
  /** Distance dragged towards the anchored screen edge. */
  drag: number
  dragging: boolean
  expanded: boolean
  copied: boolean
  counting: boolean
  clock: { timer: Countdown; started: boolean; running: boolean }
}

const GAP = 10, PEEK = 8, MAX_FULL = 3, FALLBACK_HEIGHT = 92, FOOTER = 28, FOOTER_GAP = 8

const stack = ref<Stack | null>(null)
const cards = ref<Card[]>([]) // Newest first.
const english = ref(navigator.language.toLowerCase().startsWith('en'))
const viewport = reactive({ width: window.innerWidth, height: window.innerHeight })
const now = ref(Date.now())
const hovered = ref(false)
const showAll = ref(false)
const reducedMotion = ref(window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false)
let unlisten: UnlistenFn | null = null
let request = 0
let disposed = false
let clockTimer: ReturnType<typeof setInterval> | undefined
let hoverTimer: ReturnType<typeof setTimeout> | undefined
let collapseTimer: ReturnType<typeof setTimeout> | undefined
let shrinkTimer: ReturnType<typeof setTimeout> | undefined
const hovering = new Set<string>()
const timers = new Set<ReturnType<typeof setTimeout>>()

const words = computed(() => english.value
  ? { close: 'Dismiss', copy: 'Copy message', code: 'Copy code', copied: 'Copied', now: 'now', minutes: (n: number) => `${n} min ago`, more: (n: number) => `${n} more`, clear: 'Clear all' }
  : { close: '关闭', copy: '复制内容', code: '复制验证码', copied: '已复制', now: '刚刚', minutes: (n: number) => `${n} 分钟前`, more: (n: number) => `还有 ${n} 条`, clear: '全部清除' })

const motion = computed(() => (stack.value?.animation ?? true) && !reducedMotion.value)
const duration = computed(() => stack.value?.durationMs ?? 380)
const arriveMs = computed(() => Math.round(duration.value * 1.6))
const glideMs = computed(() => Math.round(duration.value * 1.25))
const leaveMs = computed(() => motion.value ? Math.round(duration.value * 0.8) : 140)
const bottom = computed(() => stack.value?.corner.endsWith('Bottom') ?? false)
const left = computed(() => stack.value?.corner.startsWith('left') ?? false)
const edge = computed(() => (left.value ? -1 : 1))
const insetY = computed(() => stack.value?.insetY ?? 16)
const width = computed(() => stack.value?.cardWidth ?? 360)
const cardLeft = computed(() => (left.value ? stack.value?.insetX ?? 16 : viewport.width - (stack.value?.insetX ?? 16) - width.value))
const offscreen = computed(() => (stack.value?.insetX ?? 16) + width.value + 40)
const live = computed(() => cards.value.filter(card => card.phase !== 'leave'))
const menu = ref<{item: Notification; y:number} | null>(null)
const saving = ref(false)
const saveFailed = ref(false)
const menuBounds = computed(() => {
  const height = Math.min(viewport.height - 8, 184)
  return {x:cardLeft.value, y:Math.max(4, Math.min((menu.value?.y ?? 0) - 26, viewport.height-height-4)), width:width.value, height}
})
function closeMenu(){
  menu.value=null
  hoverOut('menu')
}
function openMenu(card:Card, e:MouseEvent){
  if(!card.item.sourceDevice || card.phase==='leave'||saving.value)return
  saveFailed.value=false
  menu.value={item:card.item,y:e.clientY}
}
async function filter(mode:'app'|'hour'|'content'){
  const item=menu.value?.item
  if(!item||saving.value)return
  saving.value=true
  try {
    await invoke('filter_popup',{id:item.id,mode})
    closeMenu()
    await refresh()
  } catch {saveFailed.value=true}
  finally {saving.value=false}
}
watch(hovered,inside=>{if(!inside&&menu.value&&!saving.value)closeMenu()})

/** Newest cards show in full; older ones wait, tucked behind the last. */
const layout = computed(() => {
  const available = viewport.height - 2 * insetY.value - FOOTER - FOOTER_GAP
  const full: Card[] = []
  let used = 0
  for (const card of live.value) {
    const next = used + (full.length ? GAP : 0) + (card.height || FALLBACK_HEIGHT)
    if (full.length && (next > available || (!showAll.value && full.length >= MAX_FULL))) break
    full.push(card)
    used = next
  }
  const tops = new Map<string, number>()
  let offset = 0
  for (const card of full) {
    const height = card.height || FALLBACK_HEIGHT
    tops.set(card.item.id, bottom.value ? viewport.height - insetY.value - offset - height : insetY.value + offset)
    offset += height + GAP
  }
  const last = full.at(-1)
  const lastTop = last ? tops.get(last.item.id)! : insetY.value
  const lastHeight = last ? last.height || FALLBACK_HEIGHT : FALLBACK_HEIGHT
  const tucked = live.value.length - full.length
  const plates = Math.min(2, tucked)
  // The stack's far edge, past any tucked plates; the footer row sits beyond it.
  const far = bottom.value ? lastTop - plates * PEEK : lastTop + lastHeight + plates * PEEK
  const footerTop = bottom.value ? far - FOOTER_GAP - FOOTER : far + FOOTER_GAP
  return { full: new Set(full.map(card => card.item.id)), tops, lastTop, lastHeight, tucked, plates, footerTop }
})
const canClear = computed(() => live.value.length >= 2)
const footer = computed(() => layout.value.tucked > 0 || (canClear.value && hovered.value))

function topOf(card: Card): number {
  const l = layout.value
  const top = l.tops.get(card.item.id)
  if (top !== undefined) return top
  // Tucked: waits behind the first plate, so promotion rises out of it.
  const height = card.height || FALLBACK_HEIGHT
  return bottom.value ? l.lastTop - PEEK : l.lastTop + l.lastHeight + PEEK - height
}

function slotStyle(card: Card, index: number): Record<string, string | number> {
  const full = layout.value.full.has(card.item.id)
  const leaving = card.phase === 'leave'
  const top = leaving ? card.top : topOf(card)
  let x = cardLeft.value + edge.value * card.drag
  let opacity = 1
  let scale = 1
  if (card.phase === 'enter' || leaving) {
    if (motion.value) x = cardLeft.value + edge.value * offscreen.value
    if (!motion.value || card.faded) opacity = 0
    if (card.faded) scale = 0.95
  } else if (!full) {
    scale = 0.95
    opacity = 0
  }
  let transition = 'none'
  if (card.dragging || card.phase === 'enter') transition = 'none'
  else if (leaving) transition = `transform ${leaveMs.value}ms ${card.flung ? FLING : DEPART} ${card.delay}ms, opacity ${leaveMs.value}ms ease ${card.delay}ms`
  else if (motion.value) {
    const ms = card.arriving ? arriveMs.value : glideMs.value
    transition = `transform ${ms}ms ${card.arriving ? ARRIVE : GLIDE}, opacity 220ms ease`
  } else transition = 'opacity 160ms ease'
  return {
    width: `${width.value}px`,
    transform: `translate3d(${x}px, ${top}px, 0) scale(${scale})`,
    transformOrigin: bottom.value ? '50% 0' : '50% 100%',
    opacity,
    transition,
    zIndex: leaving ? 300 : full ? 200 - index : 10,
    pointerEvents: full && !leaving ? 'auto' : 'none',
  }
}

function plateStyle(depth: number): Record<string, string | number> {
  const l = layout.value
  return {
    width: `${width.value}px`,
    height: `${l.lastHeight}px`,
    transform: `translate3d(${cardLeft.value}px, ${l.lastTop + (bottom.value ? -1 : 1) * depth * PEEK}px, 0) scale(${1 - depth * 0.05})`,
    transformOrigin: bottom.value ? '50% 0' : '50% 100%',
    opacity: 1 - depth * 0.22,
    zIndex: 150 - depth,
    transition: motion.value ? `transform ${glideMs.value}ms ${GLIDE}, height ${glideMs.value}ms ${GLIDE}, opacity 220ms ease` : 'none',
  }
}

const footerStyle = computed(() => ({
  width: `${width.value}px`,
  transform: `translate3d(${cardLeft.value}px, ${layout.value.footerTop}px, 0)`,
  // The count chip sits nearest the screen edge; "clear all" opens beside it.
  flexDirection: left.value ? 'row-reverse' as const : 'row' as const,
  transition: motion.value ? `transform ${glideMs.value}ms ${GLIDE}` : 'none',
}))

function ago(card: Card): string {
  const minutes = Math.floor((now.value - card.arrived) / 60_000)
  return minutes < 1 ? words.value.now : words.value.minutes(minutes)
}

function later(callback: () => void, ms: number) {
  const timer = setTimeout(() => { timers.delete(timer); if (!disposed) callback() }, ms)
  timers.add(timer)
}

function create(item: Notification): Card {
  const card = reactive({
    item, code: verificationCode(`${item.title}\n${item.body}`), arrived: Date.now(),
    phase: motion.value ? 'enter' : 'idle', arriving: motion.value, flung: false, faded: false, delay: 0, gone: false,
    top: 0, height: 0, drag: 0, dragging: false, expanded: false, copied: false, counting: false,
    clock: markRaw({ timer: null as unknown as Countdown, started: false, running: false }),
  }) as Card
  card.clock.timer = markRaw(new PopupCountdown(() => leave(card)))
  return card
}

function reconcile(next: Stack | null) {
  if (!next) {
    menu.value=null
    hovering.clear()
    hovered.value=false
    showAll.value=false
    for (const card of cards.value) card.clock.timer.stop()
    cards.value = []
    stack.value = null
    return
  }
  stack.value = next
  const listed = new Set(next.items.map(item => item.id))
  if(menu.value&&!listed.has(menu.value.item.id))closeMenu()
  for (const card of cards.value) {
    if (!listed.has(card.item.id) && card.phase !== 'leave') { card.gone = true; leave(card) }
  }
  const known = new Set(cards.value.map(card => card.item.id))
  const fresh = [...next.items].reverse().filter(item => !known.has(item.id)).map(create)
  if (!fresh.length) return
  cards.value = [...fresh, ...cards.value]
  // Paint each new card beyond the screen edge once, then let it spring in.
  void nextTick(() => requestAnimationFrame(() => requestAnimationFrame(() => {
    for (const card of fresh) {
      if (card.phase === 'enter') card.phase = 'idle'
      later(() => { card.arriving = false }, arriveMs.value)
    }
  })))
}

function leave(card: Card, flung = false, delay = 0, top = topOf(card), faded = !layout.value.full.has(card.item.id)) {
  if (card.phase === 'leave') return
  card.top = top
  card.flung = flung
  card.faded = faded
  card.delay = delay
  card.dragging = false
  card.phase = 'leave'
  hoverOut(card.item.id)
  if(menu.value?.item.id===card.item.id)closeMenu()
  card.clock.timer.stop()
  card.counting = false
  later(() => {
    cards.value = cards.value.filter(other => other !== card)
    if (!card.gone) void invoke('dismiss_info_popup_item', { id: card.item.id }).catch(() => {})
  }, leaveMs.value + delay + 30)
}

/** Everything leaves from where it is, nearest the edge first, no reflow in between. */
function clearAll() {
  const leaving = live.value.map(card => ({ card, top: topOf(card), faded: !layout.value.full.has(card.item.id) }))
  leaving.forEach(({ card, top, faded }, index) => leave(card, false, faded ? 0 : index * 45, top, faded))
}

async function copy(card: Card, text: string) {
  try {
    await invoke('copy_info_popup_text', { id: card.item.id, text })
    card.copied = true
    later(() => { card.copied = false }, 1600)
  } catch { /* The card stays as it was; nothing was copied. */ }
}

// Only the cards in full view count down; hovering or dragging holds them all.
watchEffect(() => {
  const hold = hovered.value || !!menu.value || cards.value.some(card => card.dragging)
  const ms = (stack.value?.dismissSeconds ?? 15) * 1000
  for (const card of cards.value) {
    const run = card.phase !== 'leave' && layout.value.full.has(card.item.id) && !hold
    const clock = card.clock
    if (run && !clock.started) { clock.timer.start(ms); clock.started = true; clock.running = true }
    else if (run && !clock.running) { clock.timer.resume(); clock.running = true }
    else if (!run && clock.running) { clock.timer.pause(); clock.running = false }
    card.counting = clock.running
  }
})

function hoverIn(key: string) {
  hovering.add(key)
  if (hoverTimer) clearTimeout(hoverTimer)
  if (collapseTimer) clearTimeout(collapseTimer)
  hovered.value = true
}
function hoverOut(key: string) {
  hovering.delete(key)
  if (hovering.size) return
  // Bridge the gaps between cards so moving across them does not restart timers.
  if (hoverTimer) clearTimeout(hoverTimer)
  hoverTimer = setTimeout(() => { if (!hovering.size) hovered.value = false }, 160)
  if (collapseTimer) clearTimeout(collapseTimer)
  collapseTimer = setTimeout(() => { if (!hovering.size) showAll.value = false }, 900)
}

// Pointer: a press that does not travel toggles the full text; a horizontal
// drag towards the screen edge throws the card away.
let gesture: { card: Card; id: number; x: number; y: number; moved: boolean; last: number; at: number; speed: number } | null = null
function down(card: Card, event: PointerEvent) {
  const target = event.target as HTMLElement
  if(menu.value){closeMenu();return}
  if (event.button !== 0 || card.phase === 'leave' || target.closest('button')) return
  if (card.expanded && target.closest('.q-info-popup-label')) return // Selecting text.
  gesture = { card, id: event.pointerId, x: event.clientX, y: event.clientY, moved: false, last: event.clientX, at: event.timeStamp, speed: 0 }
  ;(event.currentTarget as HTMLElement).setPointerCapture?.(event.pointerId)
}
function move(event: PointerEvent) {
  if (!gesture || event.pointerId !== gesture.id) return
  const dx = event.clientX - gesture.x
  if (!gesture.moved) {
    if (Math.abs(dx) < 6 || Math.abs(dx) < Math.abs(event.clientY - gesture.y)) return
    gesture.moved = true
    gesture.card.dragging = true
    report(true)
  }
  const toward = edge.value * dx
  gesture.card.drag = toward > 0 ? toward : toward * 0.22
  const elapsed = Math.max(1, event.timeStamp - gesture.at)
  gesture.speed = (edge.value * (event.clientX - gesture.last)) / elapsed
  gesture.last = event.clientX
  gesture.at = event.timeStamp
}
function up(event: PointerEvent) {
  if (!gesture || event.pointerId !== gesture.id) return
  const { card, moved, speed } = gesture
  gesture = null
  if (!moved) { card.expanded = !card.expanded; return }
  card.dragging = false
  if (card.drag > width.value * 0.32 || speed > 0.6) leave(card, true)
  else card.drag = 0
  report(false)
}
function cancel() {
  if (!gesture) return
  gesture.card.dragging = false
  gesture.card.drag = 0
  gesture = null
  report(false)
}

// The host lets the pointer through everywhere except these rectangles.
const hitRects = computed<Rect[]>(() => {
  if (!stack.value) return []
  const l = layout.value
  const rects: Rect[] = live.value
    .filter(card => l.full.has(card.item.id))
    .map(card => ({ x: cardLeft.value, y: topOf(card), width: width.value, height: card.height || FALLBACK_HEIGHT }))
  if(menu.value)rects.unshift(menuBounds.value)
  if (l.plates) rects.push({ x: cardLeft.value, y: bottom.value ? l.lastTop - l.plates * PEEK : l.lastTop + l.lastHeight, width: width.value, height: l.plates * PEEK })
  if (l.tucked > 0 || canClear.value) rects.push({ x: cardLeft.value, y: l.footerTop, width: width.value, height: FOOTER })
  return rects.map(rect => ({ x: rect.x - 2, y: rect.y - 2, width: rect.width + 4, height: rect.height + 4 }))
})
let reported: Rect[] = []
function send(rects: Rect[], capture: boolean) {
  void invoke('set_info_popup_hit_region', { rects, capture }).catch(() => {})
}
/** Grow at once, shrink once the cards have moved out of the old area. */
function report(capture = cards.value.some(card => card.dragging)) {
  if (disposed) return
  const next = hitRects.value
  if (shrinkTimer) clearTimeout(shrinkTimer)
  const union = [...new Map([...reported, ...next].map(rect => [`${rect.x},${rect.y},${rect.width},${rect.height}`, rect])).values()]
  send(union.slice(0, 32), capture)
  reported = next
  shrinkTimer = setTimeout(() => send(next, capture), Math.max(arriveMs.value, leaveMs.value) + 60)
}
watch(hitRects, () => report())

const observer = typeof ResizeObserver === 'function' ? new ResizeObserver(entries => {
  for (const entry of entries) {
    const card = cards.value.find(other => other.item.id === (entry.target as HTMLElement).dataset.id)
    const height = Math.round((entry.target as HTMLElement).offsetHeight)
    if (card && height && card.height !== height) card.height = height
  }
}) : null
const observed = new Map<string, Element>()
function measure(card: Card, element: Element | null) {
  const previous = observed.get(card.item.id)
  if (previous === element) return
  if (previous) observer?.unobserve(previous)
  if (element) { observed.set(card.item.id, element); observer?.observe(element) }
  else observed.delete(card.item.id)
}

async function refresh() {
  const current = ++request
  try {
    const theme = localStorage.getItem('qing.theme')
    document.documentElement.dataset.theme = theme === 'dark' || theme === 'light' ? theme : 'system'
    applyAppearancePreset(readAppearancePreset())
    // Read host preferences rather than trusting another window's localStorage.
    const appearance = await invoke<{ appearancePreset: string; theme: string; font?: SettingsFont; language?: string }>('get_info_popup_appearance').catch(() => null)
    if (disposed || current !== request) return
    if (appearance) {
      applyAppearance(appearance)
      void applyFontPresentation(appearance.font)
      if (appearance.language) english.value = appearance.language === 'en-US'
    }
    const next = await invoke<Stack | null>('get_info_popup_state')
    if (disposed || current !== request) return
    reconcile(next)
  } catch {
    // A transient IPC failure must not blank the stack or reset any timer.
  }
}

function resize() { viewport.width = window.innerWidth; viewport.height = window.innerHeight }

onMounted(async () => {
  window.addEventListener('resize', resize)
  clockTimer = setInterval(() => { now.value = Date.now() }, 20_000)
  const unsubscribe = await listen('qing:info-popup-changed', () => { void refresh() })
  if (disposed) { unsubscribe(); return }
  unlisten = unsubscribe
  await refresh()
})
onBeforeUnmount(() => {
  disposed = true
  request++
  unlisten?.()
  window.removeEventListener('resize', resize)
  observer?.disconnect()
  for (const timer of [clockTimer, hoverTimer, collapseTimer, shrinkTimer]) if (timer) clearTimeout(timer)
  for (const timer of timers) clearTimeout(timer)
  for (const card of cards.value) card.clock.timer.stop()
})
</script>

<template>
  <div class="info-stack" :class="{ 'is-dragging': cards.some(card => card.dragging) }">
    <template v-if="stack">
      <div v-for="depth in layout.plates" :key="`plate-${depth}`" class="info-stack-plate" :style="plateStyle(depth)" aria-hidden="true"
        @pointerenter="hoverIn(`plate-${depth}`)" @pointerleave="hoverOut(`plate-${depth}`)" />
      <div v-for="(card, index) in cards" :key="card.item.id" :ref="element => measure(card, element as Element | null)"
        class="info-stack-slot" :data-id="card.item.id" :style="slotStyle(card, index)"
        @contextmenu.prevent="openMenu(card,$event)"
        @pointerdown="down(card, $event)" @pointermove="move" @pointerup="up" @pointercancel="cancel"
        @pointerenter="hoverIn(card.item.id)" @pointerleave="hoverOut(card.item.id)">
        <QInfoPopup :device-name="card.item.deviceName" :app-name="card.item.appName"
          :title="card.item.title || card.item.appName" :label="card.item.body" :time="ago(card)"
          :close-label="words.close" :copy-label="words.copy" :code="card.code" :code-label="words.code"
          :copied-label="words.copied" :copied="card.copied" :expanded="card.expanded"
          :countdown-ms="(stack.dismissSeconds || 15) * 1000" :countdown-paused="!card.counting"
          @close="leave(card)" @copy="text => copy(card, text)" />
      </div>
      <div v-if="menu" class="popup-filter" role="menu" @contextmenu.prevent
        :style="{left:menuBounds.x+'px',top:menuBounds.y+'px',width:menuBounds.width+'px',height:menuBounds.height+'px'}"
        @pointerenter="hoverIn('menu')" @pointerleave="hoverOut('menu')" @keydown.esc="closeMenu">
        <div><strong :title="menu.item.deviceName+' · '+menu.item.appName">{{menu.item.deviceName}} · {{menu.item.appName}}</strong>
          <button type="button" :aria-label="words.close" @click="closeMenu">×</button></div>
        <button type="button" role="menuitem" :disabled="saving" @click="filter('hour')">{{english?'Mute this app for 1 hour':'此应用静音 1 小时'}}</button>
        <button type="button" role="menuitem" :disabled="saving" @click="filter('content')">{{english?'Block identical notifications':'屏蔽此应用的相同内容'}}</button>
        <button type="button" role="menuitem" :disabled="saving" @click="filter('app')">{{english?'Block this app on this PC':'不再接收此应用的通知'}}</button>
        <small>{{saveFailed?(english?'Could not save. Try again.':'保存失败，请重试'):(english?'Manage under Devices → Notification filters':'可在「设备 → 通知过滤」中恢复')}}</small>
      </div>
      <div class="info-stack-footer" :class="{ 'is-shown': footer }" :style="footerStyle"
        @pointerenter="hoverIn('footer')" @pointerleave="hoverOut('footer')">
        <button v-if="canClear" type="button" class="info-stack-chip is-quiet" :class="{ 'is-shown': hovered }" @click="clearAll">{{ words.clear }}</button>
        <button v-if="layout.tucked > 0" type="button" class="info-stack-chip" @click="showAll = true">{{ words.more(layout.tucked) }}</button>
      </div>
    </template>
  </div>
</template>

<style>
html.info-popup-document, html.info-popup-document body, html.info-popup-document #app { width: 100%; height: 100%; margin: 0; overflow: hidden; background: transparent !important; }
.info-stack { position: fixed; inset: 0; overflow: hidden; font-family: var(--q-font-family); }
.info-stack.is-dragging { cursor: grabbing; }
.info-stack-slot, .info-stack-plate, .info-stack-footer { position: absolute; top: 0; left: 0; will-change: transform; }
.info-stack-slot { touch-action: none; }
.popup-filter { position:absolute;z-index:500;box-sizing:border-box;display:flex;flex-direction:column;overflow:auto;padding:8px;border:1px solid var(--q-border);border-radius:16px;background:var(--q-surface);color:var(--q-text);box-shadow:0 6px 20px #0002;font-size:13px }
.popup-filter div {display:flex;align-items:center;justify-content:space-between;padding-left:10px;color:var(--q-text-2)}
.popup-filter strong {overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.popup-filter button {flex:none;min-height:34px;background:none;border:0;border-radius:8px;text-align:left;color:inherit;font:inherit;cursor:pointer;padding:4px 10px}
.popup-filter div button {font-size:19px}
.popup-filter button:hover {background:var(--q-brand-soft);color:var(--q-brand)}
.popup-filter small {padding:6px 10px 0;color:var(--q-text-2);font-size:11px}
.info-stack-plate {
  box-sizing: border-box; border: 1px solid color-mix(in srgb, var(--q-border) 80%, transparent); border-radius: min(var(--q-radius-lg, 18px), 20px);
  background: linear-gradient(var(--q-card, var(--q-surface)), var(--q-card, var(--q-surface))), var(--q-bg, var(--q-surface));
  box-shadow: 0 1px 2px rgba(10, 18, 34, .06), 0 10px 22px -12px rgba(10, 18, 34, .24);
}
.info-stack-footer { display: flex; justify-content: flex-end; gap: 6px; height: 28px; align-items: center; pointer-events: none; }
.info-stack-chip {
  height: 26px; padding: 0 11px; border: 1px solid color-mix(in srgb, var(--q-border) 85%, transparent); border-radius: 13px;
  background: color-mix(in srgb, var(--q-card, var(--q-surface)) 94%, transparent); color: var(--q-text-2);
  font: inherit; font-size: 12px; font-weight: 600; cursor: pointer; pointer-events: auto;
  box-shadow: 0 1px 2px rgba(10, 18, 34, .06), 0 6px 14px -8px rgba(10, 18, 34, .3);
  transition: opacity 180ms ease, transform 180ms ease, background 140ms ease, color 140ms ease;
}
.info-stack-chip:hover { background: var(--q-card, var(--q-surface)); color: var(--q-text); }
.info-stack-chip.is-quiet { opacity: 0; transform: scale(.94); pointer-events: none; }
.info-stack-chip.is-quiet.is-shown { opacity: 1; transform: none; pointer-events: auto; }
@media (prefers-reduced-motion: reduce) { .info-stack-chip { transition: none; } }
</style>
