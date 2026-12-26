<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import QPage from '../design-system/components/QPage.vue'
import MarqueeEditor from './components/MarqueeEditor.vue'
import { chordFor, chordName } from './avoidKeys'
import type { Marquee } from './types'
const rimDraft = ref<Marquee | null>(null)
function previewRim(value: Marquee) {
  rimDraft.value = value
  preview({ marquee: value })
}
async function saveRim(value: Marquee) {
  // A queued drag sample must not overwrite the final value after release.
  if (pendingPreview?.marquee) delete pendingPreview.marquee
  rimDraft.value = value
  await patch({ marquee: value })
  rimDraft.value = null
}
import { QButton } from '../design-system/module'
import {
  clearActivities,
  clearDiagnostics,
  dismissPreview,
  emitMockActivity,
  getState,
  previewIsland,
  previewSettings,
  readDiagnostics,
  refreshProviders,
  setSettings,
  timerCommand,
  hideTemporarily,
  restoreIsland,
  openGlassReference,
} from './bridge'
import type {
  Anchor,
  Diagnostics,
  FullscreenPolicy,
  ModuleState,
  MonitorStrategy,
  ProviderKind,
  RgbColor,
  SettingsPatch,
  VisualPatch,
} from './types'
import IslandPreview from './components/IslandPreview.vue'
import ActivityRow from './components/ActivityRow.vue'
import ProviderCard from './components/ProviderCard.vue'
import DiagnosticsPanel from './components/DiagnosticsPanel.vue'
import { RefreshGate } from './refreshGate'
import MaterialGallery from './components/MaterialGallery.vue'
import { usesPlaceholder } from './textTemplate'
import { renderRich, richEmpty } from './richText'
import RichLine from './components/RichLine.vue'
import LayoutEditor from './components/LayoutEditor.vue'
import { layouts } from './layout'
import { brands } from './widgets'
import TimerControls from './components/TimerControls.vue'

const state = ref<ModuleState | null>(null)
const diagnostics = ref<Diagnostics | null>(null)
const busy = ref(false)
/** Set when a call fails, so the page can say what broke instead of freezing. */
const error = ref<string | null>(null)
/** Set while the settings page is showing its own standalone preview. */
const previewing = ref(false)
const customTextDraft = ref('')
const peekTextDraft = ref('')
const expandedTextDraft = ref('')
const textMode = ref<'customText' | 'peekText' | 'expandedText'>('customText')
const textDrafts = { customText: customTextDraft, peekText: peekTextDraft, expandedText: expandedTextDraft }
const textLabels = { customText: '常驻', peekText: '悬停', expandedText: '展开' }
const advanced = ref(false)
const layoutKeys = Object.keys(textLabels) as (keyof typeof textLabels)[]
const layoutDirty = computed(() => layoutKeys.some(k => textDrafts[k].value !== settings.value?.[k]))
const componentLabels = computed(() => ({
  ...Object.fromEntries((state.value?.placeholders ?? []).map(item => [item.key, item.label])),
  'icon.clock': '时钟图标', 'icon.status': '状态图标', space: '左右分隔',
}))
type LayoutDraft = Pick<typeof layouts[number], keyof typeof textLabels>
const previousLayout = ref<LayoutDraft | null>(null)
function useLayout(layout: LayoutDraft) {
  previousLayout.value = layout === settings.value || layout === previousLayout.value ? null : {
    customText: customTextDraft.value, peekText: peekTextDraft.value, expandedText: expandedTextDraft.value,
  }
  for (const key of layoutKeys) textDrafts[key].value = layout[key]
}
const textHints = { customText: '胶囊的一行；用 {space} 将内容分到左右两端', peekText: '指针停留时出现在第二行', expandedText: '支持换行；第一行字号更大，每行独立左右对齐' }
const textInputId = computed(() => `${textMode.value}-editor`)
const activeTextDraft = computed({ get: () => textDrafts[textMode.value].value, set: value => { textDrafts[textMode.value].value = value } })
const fallbackDraft = ref('暂无数据')
const DEFAULT_COLOR: RgbColor = { r: 21, g: 26, b: 37 }
const colorDraft = ref<RgbColor>({ ...DEFAULT_COLOR })
const geometryDraft = ref({ compactWidth: 232, offsetX: 0, offsetY: 0, scale: 1 })
/** Opacity in percent, so the label follows a held slider. */
const opacityDraft = ref(72)
/** Frosted blur in logical pixels, live while its slider is held. */
const frostBlurDraft = ref(6)
const previewState = ref<'compact' | 'peek' | 'expanded'>('compact')
const colorHex = computed(() => '#' + ['r', 'g', 'b'].map(key => clampChannel(colorDraft.value[key as keyof RgbColor]).toString(16).padStart(2, '0')).join(''))
/** One-click tints; the first is the module default. */
const colorPresets: { name: string; color: RgbColor }[] = [
  { name: '夜航', color: { r: 13, g: 21, b: 35 } },
  { name: '墨夜', color: DEFAULT_COLOR },
  { name: '曜石', color: { r: 8, g: 8, b: 10 } },
  { name: '深海', color: { r: 14, g: 38, b: 72 } },
  { name: '松烟', color: { r: 22, g: 52, b: 44 } },
  { name: '绛紫', color: { r: 54, g: 26, b: 64 } },
  { name: '赭石', color: { r: 92, g: 44, b: 26 } },
  { name: '宣纸', color: { r: 240, g: 232, b: 215 } },
  { name: '雾白', color: { r: 244, g: 246, b: 250 } },
]


/** Polling is only used while the page is open; the module itself is event-driven. */
let poller: number | undefined
let disposed = false
let pointerHeld = false
// A read started before a user action/interaction must never overwrite it.
const refreshGate = new RefreshGate()

function refreshBlocked(): boolean {
  return disposed || document.hidden || busy.value || pointerHeld || editingInput()
}

function editingInput(): boolean {
  const element = document.activeElement
  return element instanceof HTMLTextAreaElement ||
    (element instanceof HTMLInputElement && ['text', 'search', 'number', 'color'].includes(element.type))
}

function pointerStarted(): void {
  pointerHeld = true
  refreshGate.invalidate()
}
function pointerEnded(): void { pointerHeld = false }
function focusChanged(): void { refreshGate.invalidate() }
function windowBlurred(): void {
  pointerHeld = false
  refreshGate.invalidate()
}

async function run<T>(action: () => Promise<T>, apply: (value: T) => void): Promise<void> {
  if (busy.value) return
  refreshGate.invalidate()
  busy.value = true
  error.value = null
  try {
    apply(await action())
  } catch (cause) {
    error.value = cause instanceof Error ? cause.message : String(cause)
  } finally {
    busy.value = false
  }
}

function applyState(next: ModuleState): void {
  if (state.value?.settings.customText !== next.settings.customText) customTextDraft.value = next.settings.customText
  if (state.value?.settings.peekText !== next.settings.peekText) peekTextDraft.value = next.settings.peekText
  if (state.value?.settings.expandedText !== next.settings.expandedText) expandedTextDraft.value = next.settings.expandedText
  if (state.value?.settings.placeholderFallback !== next.settings.placeholderFallback) fallbackDraft.value = next.settings.placeholderFallback
  if (state.value?.settings.backgroundOpacity !== next.settings.backgroundOpacity) opacityDraft.value = Math.round(next.settings.backgroundOpacity * 100)
  if (state.value?.settings.frostBlur !== next.settings.frostBlur) frostBlurDraft.value = next.settings.frostBlur ?? 6
  const previous = state.value?.settings.backgroundColor
  if (!previous || ['r', 'g', 'b'].some(key => previous[key as keyof RgbColor] !== next.settings.backgroundColor[key as keyof RgbColor])) {
    colorDraft.value = { ...next.settings.backgroundColor }
  }
  const geometryKeys = ['compactWidth', 'offsetX', 'offsetY', 'scale'] as const
  if (!state.value || geometryKeys.some(key => state.value!.settings[key] !== next.settings[key])) {
    geometryDraft.value = { compactWidth: next.settings.compactWidth, offsetX: next.settings.offsetX, offsetY: next.settings.offsetY, scale: next.settings.scale }
  }
  state.value = next
  previewing.value = next.island.previewActive
}

async function load(): Promise<void> {
  // Background reads are silent: never toggle `busy`/disabled, clear an action
  // error, or reset controls while a pointer or editable draft is active.
  const epoch = refreshGate.begin(refreshBlocked())
  if (epoch === null) return
  try {
    const next = await getState()
    if (refreshGate.accepts(epoch, refreshBlocked())) {
      if (!state.value) error.value = null
      applyState(next)
    }
  } catch (cause) {
    // Only an initial failure needs a page notice. Transient polling failures
    // must not repeatedly insert/remove a banner and shift the whole form.
    if (!state.value && refreshGate.accepts(epoch, refreshBlocked())) {
      error.value = cause instanceof Error ? cause.message : String(cause)
    }
  } finally {
    refreshGate.finish()
  }
}

async function patch(changes: SettingsPatch): Promise<void> {
  await run(() => setSettings(changes), applyState)
}

const shortcut = computed(() => chordName(settings.value?.avoidKeys ?? [17]))
const recording = ref(false)
const recorded = ref<number[]>([])
function captureKey(e: KeyboardEvent) {
  if (!recording.value) return
  e.stopPropagation()
  e.preventDefault()
  if (e.key === 'Escape') { recording.value = false; return }
  if (!e.repeat) recorded.value = chordFor(e)
}
function finishKey(e: KeyboardEvent) {
  if (!recording.value || !recorded.value.length || e.key === 'Escape') return
  recording.value = false
  void patch({ avoidKeys: recorded.value })
}
const avoidFields = [
  { key: 'avoidDistance', label: '触发距离', unit: 'px', max: 200 },
  { key: 'avoidShrinkMs', label: '收缩时长', unit: 'ms', max: 2000 },
  { key: 'avoidDelayMs', label: '离开后等待', unit: 'ms', max: 10000 },
  { key: 'avoidRestoreMs', label: '恢复时长', unit: 'ms', max: 2000 },
] as const
async function saveAvoid(event: Event, field: typeof avoidFields[number]) {
  const input = event.target as HTMLInputElement
  const n = input.valueAsNumber
  if (Number.isFinite(n)) {
    const value = Math.max(0, Math.min(field.max, Math.round(n)))
    if (value !== settings.value?.[field.key]) await patch({ [field.key]: value })
  }
  input.value = String(settings.value?.[field.key] ?? '')
}

function boundedGeometry() {
  const value = geometryDraft.value
  const number = (n: number, fallback: number, min: number, max: number) => Number.isFinite(Number(n)) ? Math.max(min, Math.min(max, Number(n))) : fallback
  return {
    compactWidth: Math.round(number(value.compactWidth, 232, 200, 480)),
    offsetX: Math.round(number(value.offsetX, 0, -4096, 4096)),
    offsetY: Math.round(number(value.offsetY, 0, -4096, 4096)),
    scale: number(value.scale, 1, 0.75, 1.5),
  }
}
async function saveGeometry(): Promise<void> {
  geometryDraft.value = boundedGeometry()
  await patch({ ...geometryDraft.value })
}

/*
 * Held sliders move the real island immediately. Previews are coalesced (one
 * in flight, the newest waiting), never toggle `busy` — a disabled slider
 * would drop the drag — and are not saved; the release commits with `patch`.
 */
let pendingPreview: VisualPatch | null = null
let previewInFlight = false
function preview(changes: VisualPatch): void {
  refreshGate.invalidate()
  pendingPreview = { ...pendingPreview, ...changes }
  if (!previewInFlight) void flushPreview()
}
async function flushPreview(): Promise<void> {
  previewInFlight = true
  try {
    while (pendingPreview) {
      const next = pendingPreview
      pendingPreview = null
      // A failed preview is harmless: the release commit reports errors.
      await previewSettings(next).catch(() => undefined)
    }
  } finally {
    previewInFlight = false
  }
}
function previewGeometry(): void {
  preview(boundedGeometry())
}

function clampChannel(value: number): number {
  const number = Number(value)
  return Number.isFinite(number) ? Math.round(Math.max(0, Math.min(255, number))) : 0
}
async function saveColor(): Promise<void> {
  const color = colorDraft.value
  colorDraft.value = { r: clampChannel(color.r), g: clampChannel(color.g), b: clampChannel(color.b) }
  await patch({ backgroundColor: { ...colorDraft.value } })
}
function hexColor(event: Event): RgbColor {
  const hex = (event.target as HTMLInputElement).value.slice(1)
  return { r: parseInt(hex.slice(0, 2), 16), g: parseInt(hex.slice(2, 4), 16), b: parseInt(hex.slice(4, 6), 16) }
}
async function pickColor(event: Event): Promise<void> {
  colorDraft.value = hexColor(event)
  await saveColor()
}
/** The system picker streams colours while it is open; the island follows. */
function previewColor(event: Event): void {
  colorDraft.value = hexColor(event)
  preview({ backgroundColor: { ...colorDraft.value } })
}
async function applyColor(color: RgbColor): Promise<void> {
  colorDraft.value = { ...color }
  await saveColor()
}
function sameColor(a: RgbColor, b: RgbColor): boolean {
  return clampChannel(a.r) === b.r && clampChannel(a.g) === b.g && clampChannel(a.b) === b.b
}
/** Filled share of a range track, as a CSS length for `--fill`. */
function fill(value: number, min: number, max: number): string {
  return `${Math.max(0, Math.min(100, (Number(value) - min) / (max - min) * 100))}%`
}

async function togglePreview(): Promise<void> {
  if (previewing.value) {
    await run(dismissPreview, applyState)
    return
  }
  previewState.value = 'expanded'
  await run(() => previewIsland('progress'), applyState)
}

const widgetChoices = Object.entries(brands).flatMap(([key, [name]]) => {
  const field = key === 'phone' ? 'devices.battery' : key + '.remaining'
  return [
    ...(key === 'phone' ? [] : [{ key: 'icon.' + key, name: name + ' 图标' }]),
    { key: 'ring.' + field, name: name + ' 圆环' },
    { key: 'card.' + field, name: name + ' 卡片' },
  ]
})
async function insertPlaceholder(key: string): Promise<void> {
  refreshGate.invalidate()
  const input = advanced.value ? document.getElementById(textInputId.value) as HTMLInputElement | HTMLTextAreaElement | null : null
  const start = input?.selectionStart ?? activeTextDraft.value.length
  const end = input?.selectionEnd ?? start
  const token = `{${key}}`
  activeTextDraft.value = Array.from(activeTextDraft.value.slice(0, start) + token + activeTextDraft.value.slice(end)).slice(0, 1024).join('')
  await nextTick()
  input?.focus()
  input?.setSelectionRange(Math.min(start + token.length, activeTextDraft.value.length), Math.min(start + token.length, activeTextDraft.value.length))
}

async function formatSelection(marker: string): Promise<void> {
  refreshGate.invalidate()
  const input = document.getElementById(textInputId.value) as HTMLInputElement | HTMLTextAreaElement | null
  const start = input?.selectionStart ?? activeTextDraft.value.length
  const end = input?.selectionEnd ?? start
  const selected = activeTextDraft.value.slice(start, end) || '文字'
  activeTextDraft.value = Array.from(activeTextDraft.value.slice(0, start) + marker + selected + marker + activeTextDraft.value.slice(end)).slice(0, 1024).join('')
  await nextTick()
  input?.focus()
  input?.setSelectionRange(start + marker.length, Math.min(start + marker.length + selected.length, activeTextDraft.value.length))
}

function selectTextMode(mode: typeof textMode.value): void {
  textMode.value = mode
  previewState.value = mode === 'expandedText' ? 'expanded' : mode === 'peekText' ? 'peek' : 'compact'
}
async function saveText(): Promise<void> {
  await patch({ customText: customTextDraft.value, peekText: peekTextDraft.value, expandedText: expandedTextDraft.value })
  if (!layoutDirty.value) previousLayout.value = null
}

async function loadDiagnostics(): Promise<void> {
  await run(readDiagnostics, (value) => {
    diagnostics.value = value
  })
}

async function wipeDiagnostics(): Promise<void> {
  await run(clearDiagnostics, (value) => {
    diagnostics.value = value
  })
}

async function showMock(scenario: 'working' | 'waiting' | 'success' | 'failed' | 'progress' | 'all'): Promise<void> {
  await run(() => emitMockActivity(scenario), applyState)
}

const settings = computed(() => state.value?.settings ?? null)
const island = computed(() => state.value?.island ?? null)
const channels = [
  ['systemScene', '系统概览', '展开查看 CPU、GPU、内存占用与开机时长'],
  ['sceneDevices', '连接设备', '在线数量与手机电量'],
  ['quotaCodex', 'Codex', '剩余额度'],
  ['quotaClaude', 'Claude Code', '5 小时剩余', 'claude'],
  ['quotaGemini', 'Gemini CLI', '各模型中最低的请求剩余比例', 'gemini'],
  ['quotaDeepseek', 'DeepSeek', 'API 可用余额 · 非百分比', 'deepseek'],
] as const
const sceneWidth = computed(() => {
  const count = Math.min(island.value?.ambient?.rich?.compact.lines[0]?.right.length ?? 0, 7)
  return previewState.value === 'expanded' ? 340 : previewState.value === 'peek'
    ? Math.max(264, 162 + 36*count) : Math.max(176, 130 + 36*count)
})
// Data sources only fill placeholders; nothing is appended on their behalf.
const previewRich = computed(() => {
  if (settings.value?.autoScenes && island.value?.ambient?.rich) return island.value.ambient.rich
  const render = (text: string) => renderRich(text, state.value?.templateValues ?? {}, fallbackDraft.value)
  return { compact: render(customTextDraft.value), peek: render(peekTextDraft.value), expanded: render(expandedTextDraft.value) }
})
/** What the draft in the editor resolves to right now. */
const renderedDraft = computed(() => renderRich(activeTextDraft.value, state.value?.templateValues ?? {}, fallbackDraft.value))
/** Placeholder chips, grouped by the data source that fills them. */
const placeholderGroups = computed(() => {
  const groups: { name: string; owns: (key: string) => boolean }[] = [
    { name: '设备', owns: key => key.startsWith('devices.') },
    { name: '工具箱', owns: key => key.startsWith('modules.') },
    { name: '时间', owns: key => key === 'time' || key === 'date' || key === 'weekday' },
    { name: '计时', owns: key => key.startsWith('stopwatch') || key.startsWith('countdown') },
    { name: '任务', owns: key => key === 'task' || key.startsWith('task.') || key === 'tasks' || key.startsWith('tasks.') },
    { name: 'Codex', owns: key => key.startsWith('codex.') },
  ]
  const items = state.value?.placeholders ?? []
  const grouped = groups.map(group => ({ name: group.name, items: items.filter(item => group.owns(item.key)) }))
  const rest = items.filter(item => !groups.some(group => group.owns(item.key)))
  return [...grouped, { name: '其他', items: rest }].filter(group => group.items.length)
})
function placeholderTitle(key: string): string {
  const value = state.value?.templateValues[key]
  return `插入 {${key}} · 当前：${value === null || value === undefined ? '无数据（显示缺省文本）' : value.replace(/\n/g, ' ⏎ ')}`
}
/** Which of the three texts already show a timer, for the timer tiles. */
const timerUsage = computed(() => {
  const drafts = { customText: customTextDraft.value, peekText: peekTextDraft.value, expandedText: expandedTextDraft.value }
  const usedBy = (key: string) => (Object.keys(drafts) as (keyof typeof drafts)[])
    .filter(mode => usesPlaceholder(drafts[mode], key) || usesPlaceholder(drafts[mode], `${key}.state`))
    .map(mode => textLabels[mode])
  return { stopwatch: usedBy('stopwatch'), countdown: usedBy('countdown') }
})
/** Jelly is a coloured body: candy tints replace the neutral row while it is chosen. */
const candyPresets: { name: string; color: RgbColor }[] = [
  { name: '蓝莓', color: { r: 40, g: 120, b: 240 } },
  { name: '樱桃', color: { r: 220, g: 38, b: 82 } },
  { name: '蜜桃', color: { r: 255, g: 120, b: 150 } },
  { name: '蜜橙', color: { r: 245, g: 130, b: 32 } },
  { name: '柠檬', color: { r: 236, g: 200, b: 40 } },
  { name: '青柠', color: { r: 120, g: 200, b: 60 } },
  { name: '薄荷', color: { r: 40, g: 196, b: 160 } },
  { name: '葡萄', color: { r: 124, g: 64, b: 220 } },
]
const swatches = computed(() => settings.value?.surfaceStyle === 'jelly' ? candyPresets : colorPresets)
const opacityLabel = computed(() => ({ solid: '背景不透明度', translucent: '背景不透明度', frosted: '磨砂着色', liquid: '玻璃着色', jelly: '果冻浓度' }[settings.value?.surfaceStyle ?? 'translucent']))
/** Liquid glass maps the shared strength so its floor reads as 0% (clear). */
/** Liquid and frosted glass read their floor as 0% (untinted); jelly as 70%..95% density. */
const opacityValue = computed(() => {
  const step = (opacityDraft.value - 35) / 65
  const style = settings.value?.surfaceStyle
  return style === 'liquid' || style === 'frosted' ? Math.round(step * 100) : style === 'jelly' ? Math.round(70 + 25 * step) : opacityDraft.value
})
const recommendedOpacity = computed(() => settings.value?.surfaceStyle === 'liquid' ? 0.48 : 0.6)
const unsupported = computed(() => state.value?.platform === 'unsupported')
const canSimulate = computed(() => Boolean(state.value?.active && settings.value?.enabled))
/** One honest line about the real island window, for the hero. */
const desktopStatus = computed(() => {
  if (!state.value) return { on: false, text: '正在读取…' }
  if (state.value.hiddenSeconds) return { on: false, text: `已临时隐藏 · ${state.value.hiddenSeconds}s` }
  if (state.value.overlay.visible) return { on: true, text: state.value.island.previewActive ? '桌面预览中' : '桌面上显示中' }
  return { on: false, text: state.value.settings.enabled ? '桌面上暂未显示' : '桌面上未显示' }
})

const anchorOptions: { value: Anchor; label: string }[] = [
  { value: 'topLeft', label: '左上' },
  { value: 'topCenter', label: '顶部居中' },
  { value: 'topRight', label: '右上' },
  { value: 'bottomLeft', label: '左下' },
  { value: 'bottomCenter', label: '底部居中' },
  { value: 'bottomRight', label: '右下' },
]
const monitorOptions: { value: MonitorStrategy; key: string }[] = [
  { value: 'primary', key: 'fields.monitorStrategies.primary' },
  { value: 'active', key: 'fields.monitorStrategies.active' },
]
const fullscreenOptions: { value: FullscreenPolicy; key: string }[] = [
  { value: 'always', key: 'fields.fullscreenPolicies.always' },
  { value: 'hide', key: 'fields.fullscreenPolicies.hide' },
  { value: 'important', key: 'fields.fullscreenPolicies.important' },
]

/** Only implemented providers are listed; future adapters are not fake controls. */
const providerRows: { kind: ProviderKind; implemented: boolean }[] = [
  { kind: 'mock', implemented: true },
  { kind: 'codex', implemented: true },
]

function statusFor(kind: ProviderKind) {
  return state.value?.providers.find((provider) => provider.kind === kind) ?? null
}

onMounted(async () => {
  document.addEventListener('pointerdown', pointerStarted, true)
  document.addEventListener('focusin', focusChanged, true)
  window.addEventListener('pointerup', pointerEnded, true)
  window.addEventListener('pointercancel', pointerEnded, true)
  window.addEventListener('blur', windowBlurred)
  document.addEventListener('visibilitychange', visibilityChanged)
  if (disposed) return
  await load()
  if (disposed) return
  poller = window.setInterval(() => { if (!document.hidden) void load() }, 1500)
})

onBeforeUnmount(() => {
  disposed = true
  refreshGate.stop()
  document.removeEventListener('pointerdown', pointerStarted, true)
  document.removeEventListener('focusin', focusChanged, true)
  window.removeEventListener('pointerup', pointerEnded, true)
  window.removeEventListener('pointercancel', pointerEnded, true)
  window.removeEventListener('blur', windowBlurred)
  document.removeEventListener('visibilitychange', visibilityChanged)
  if (poller !== undefined) window.clearInterval(poller)
  // Leaving the page must not leave a preview island on screen.
  if (previewing.value) void dismissPreview()
})

function visibilityChanged(): void {
  refreshGate.invalidate()
  if (document.hidden) pointerHeld = false
  if (document.hidden && previewing.value) void run(dismissPreview, applyState)
  else if (!document.hidden) void load()
}

const sections = ['外观与位置', '内容与计时', '交互行为', '数据与诊断']
const section = ref(0)
</script>

<template>
  <QPage>
  <div class="island-workspace shell">
    <svg class="sprite" width="0" height="0" aria-hidden="true"><defs>
      <symbol id="i-eye" viewBox="0 0 24 24"><path d="M2.5 12s3.5-6.5 9.5-6.5 9.5 6.5 9.5 6.5-3.5 6.5-9.5 6.5S2.5 12 2.5 12Z" /><circle cx="12" cy="12" r="3" /></symbol>
      <symbol id="i-palette" viewBox="0 0 24 24"><path d="M12 3.5a8.5 8.5 0 1 0 0 17c1.2 0 1.8-.9 1.4-2l-.3-.8c-.4-1.1.4-2.2 1.6-2.2h2.1a3.7 3.7 0 0 0 3.7-3.7C20.5 7 16.7 3.5 12 3.5Z" /><circle cx="7.8" cy="11" r="1.1" /><circle cx="10.5" cy="7.4" r="1.1" /><circle cx="15" cy="7.6" r="1.1" /></symbol>
      <symbol id="i-move" viewBox="0 0 24 24"><rect x="3.5" y="4.5" width="17" height="12" rx="2" /><path d="M9 20h6M12 16.5V20" /><rect x="9" y="6.8" width="6" height="2.4" rx="1.2" /></symbol>
      <symbol id="i-text" viewBox="0 0 24 24"><path d="M5 6.5V5h14v1.5M12 5v14M9.5 19h5" /></symbol>
      <symbol id="i-timer" viewBox="0 0 24 24"><circle cx="12" cy="13.5" r="7" /><path d="M12 13.5V10M10 3.5h4M18.5 7l1.2-1.2" /></symbol>
      <symbol id="i-sliders" viewBox="0 0 24 24"><path d="M4 7h9M17 7h3M4 17h3M11 17h9" /><circle cx="15" cy="7" r="2" /><circle cx="9" cy="17" r="2" /></symbol>
      <symbol id="i-plug" viewBox="0 0 24 24"><path d="M9 3.5v4M15 3.5v4M7 7.5h10v3.5a5 5 0 0 1-10 0V7.5ZM12 16v4.5" /></symbol>
      <symbol id="i-pulse" viewBox="0 0 24 24"><path d="M3 12h4l2.5-6 5 12 2.5-6h4" /></symbol>
    </defs></svg>

    <header class="hero">
      <div class="brand">
        <div class="brand-mark" aria-hidden="true">
          <span class="brand-pill"><i /></span>
        </div>
        <div class="brand-text">
          <p class="eyebrow">QING ISLAND</p>
          <h1>灵动岛</h1>
          <div class="hero-chips">
            <span class="state-chip" :class="{ on: desktopStatus.on }"><i />{{ desktopStatus.text }}</span>
          </div>
        </div>
      </div>
      <div class="hero-actions">
        <label v-if="settings" class="master-switch" :class="{ on: settings.enabled }">
          <span>
            <strong>启用灵动岛</strong>
            <small>{{ settings.enabled ? '常驻在桌面最上层' : '关闭时不创建任何窗口' }}</small>
          </span>
          <input
            type="checkbox"
            role="switch"
            class="toggle"
            :checked="settings.enabled"
            :disabled="busy"
            @change="patch({ enabled: ($event.target as HTMLInputElement).checked })"
          />
        </label>
      </div>
    </header>

    <p v-if="unsupported" class="notice warn">
      实时活动面板仅支持 Windows。当前平台不会创建任何窗口。
    </p>
    <p v-if="error" class="notice danger">
      {{ error }}
      <button type="button" aria-label="关闭提示" @click="error = null">✕</button>
    </p>
    <p v-if="state?.overlay.failure" class="notice danger">
      面板窗口创建失败：{{ state.overlay.failure }}
    </p>

    <nav v-if="settings" aria-label="灵动岛设置" class="island-tabs">
      <button v-for="(name, index) in sections" :key="name" :aria-pressed="section === index" @click="section = index">{{ name }}</button>
    </nav>
    <div v-if="settings" class="grid">
      <section v-if="section < 2" class="card wide scenes">
        <div class="card-head">
          <div class="card-title"><h2>灵动场景</h2><p>{{ settings.autoScenes ? '日常显示时钟、设备电量和可用额度。点击展开，右键管理设备。' : '使用你保存的组件和文字布局。' }}</p></div>
          <div class="segmented">
            <button type="button" :class="{active: settings.autoScenes}" :disabled="busy" @click="patch({autoScenes:true})">自动场景</button>
            <button type="button" :class="{active: !settings.autoScenes}" :disabled="busy" @click="patch({autoScenes:false})">自定义</button>
          </div>
        </div>
        <label class="switch row">
          <span><strong>音乐卫星岛</strong><small>悬停控制播放，点击展开。暂停约 10 秒后收起。</small></span>
          <input type="checkbox" role="switch" class="toggle" :checked="settings.musicScene" :disabled="busy" @change="patch({musicScene: !settings.musicScene})" />
        </label>
        <label class="switch row">
          <span><strong>视频与浏览器媒体</strong><small>与音乐共用卫星岛。支持 Edge 等浏览器向 Windows 提供的媒体信息，含网页音频。</small></span>
          <input type="checkbox" role="switch" class="toggle" :checked="settings.videoScene" :disabled="busy" @change="patch({videoScene: !settings.videoScene})" />
        </label>
        <div v-if="settings.autoScenes" class="scene-channels">
          <label v-for="[key,label,detail,provider] in channels" :key="key" class="switch row">
            <span><strong>{{ label }}</strong><small>{{ key === 'quotaCodex' && !settings.showCodexData ? '数据来源已关闭' : detail }}<template v-if="provider && settings[key]"> · {{ state?.templateValues[provider+'.status'] || '等待读取' }}</template></small></span>
            <input type="checkbox" role="switch" class="toggle small" :checked="settings[key]" :disabled="busy || (key === 'quotaCodex' && !settings.showCodexData)" @change="patch({[key]: !settings[key]})" />
          </label>
        </div>
        <details class="quota-guide">
          <summary>额度来源与接入方法</summary>
          <p>Claude Code · 在现有 PowerShell 状态栏脚本中，将输入 JSON 解析为 $data 后添加以下代码。只保存额度字段，15 分钟没有更新则不再显示。</p>
          <pre v-pre>if ($data.rate_limits.five_hour) {
  $q = @{rate_limits=@{five_hour=$data.rate_limits.five_hour}}
  $dir = Join-Path $env:LOCALAPPDATA 'QingToolbox'
  [IO.Directory]::CreateDirectory($dir) | Out-Null
  [IO.File]::WriteAllText("$dir\claude-quota.json", ($q | ConvertTo-Json -Depth 5))
}</pre>
          <p>Gemini CLI · 设置 QING_GEMINI_PROJECT 和 QING_GEMINI_ACCESS_TOKEN（Google Code Assist 项目与短期访问令牌，不是 API Key）。使用 CLI 内部接口，令牌过期后需要更新。</p>
          <p>DeepSeek · 使用 DEEPSEEK_API_KEY 查询官方余额，展开查看金额。不会推算百分比。</p>
          <p>仅在启用对应来源后读取。环境变量更改后请完全退出并重启工具箱。网络查询间隔 5 分钟，灰环「—」表示暂无数据，橙点标注上次成功读数。</p>
        </details>
      </section>
      <!-- Stage ---------------------------------------------------------- -->
      <section v-if="section < 2" class="card wide card-preview">
        <div class="card-head">
          <span class="card-icon" aria-hidden="true"><svg><use href="#i-eye" /></svg></span>
          <div class="card-title"><h2>{{ settings.autoScenes ? '日常场景预览' : '实时预览' }}</h2><p>设置页里的示意画面，不会打扰桌面上正在运行的灵动岛</p></div>
          <div class="card-tools">
            <div class="segmented preview-states">
              <button v-for="(label, mode) in { compact: '胶囊', peek: '悬停', expanded: '展开' }" :key="mode" type="button" :class="{ active: previewState === mode }" :aria-pressed="previewState === mode" @click="previewState = mode">{{ label }}</button>
            </div>
            <QButton size="small" :variant="previewing ? 'secondary' : 'primary'" :disabled="busy || unsupported" title="在真实桌面上展示一次带进度的示例" @click="togglePreview()">
              {{ previewing ? '结束预览' : '预览面板' }}
            </QButton>
          </div>
        </div>
        <div class="preview-row">
          <!--
            This preview is the settings page's own rendering of the same
            geometry. It deliberately does not read the live island state: the
            point is to show the user what a state looks like without waiting for
            a real task to reach it, and without disturbing the real one.
          -->
          <IslandPreview
            :flow-border="settings.flowBorder"
            :rgb-border="settings.rgbBorder"
            :marquee="rimDraft ?? settings.marquee"
            :anchor="settings.anchor"
            :scale="geometryDraft.scale"
            :compact-width="geometryDraft.compactWidth"
            :scene-width="settings.autoScenes ? sceneWidth : undefined"
            :offset-x="geometryDraft.offsetX"
            :offset-y="geometryDraft.offsetY"
            :state="previewState"
            :surface-style="state?.overlay.materialFallback && settings.surfaceStyle === 'frosted' ? 'translucent' : settings.surfaceStyle"
            :opacity="opacityDraft / 100"
            :background-color="colorDraft"
            :frost-blur="frostBlurDraft"
            :clock="null"
            custom-text=""
            :rich="previewRich"
            :live="previewing"
          />
          <aside class="preview-notes">
            <div class="notes-block">
              <span class="notes-label">模拟活动</span>
              <div class="mock-actions">
                <QButton size="small" :disabled="busy || !canSimulate" @click="showMock('working')">运行中</QButton>
                <QButton size="small" :disabled="busy || !canSimulate" @click="showMock('waiting')">等待处理</QButton>
                <QButton size="small" :disabled="busy || !canSimulate" @click="showMock('progress')">带进度</QButton>
                <QButton size="small" :disabled="busy || !canSimulate" @click="showMock('failed')">失败</QButton>
                <QButton size="small" :disabled="busy || !canSimulate" @click="showMock('all')">全部状态</QButton>
                <QButton size="small" :disabled="busy" @click="run(clearActivities, applyState)">
                  清空
                </QButton>
              </div>
              <small v-if="!canSimulate" class="hint">打开「启用灵动岛」后可以模拟。</small>
            </div>
            <div v-if="island" class="live">
              <div class="live-head">
                <span class="notes-label">桌面上的活动</span>
                <span class="state-chip mono">{{ island.state }}</span>
                <span class="muted">
                  {{ state?.counts.activities ?? 0 }} 个活动 · 已丢弃
                  {{ state?.counts.dropped ?? 0 }}
                </span>
              </div>
              <ul v-if="island.stack.length" class="stack">
                <ActivityRow
                  v-for="activity in island.stack.slice(0, 5)"
                  :key="activity.id"
                  :activity="activity"
                />
              </ul>
              <p v-else class="live-empty">当前没有活动。模拟一个，看看灵动岛如何响应。</p>
            </div>
          </aside>
        </div>
      </section>

      <!-- Material and colour -------------------------------------------- -->
      <section v-if="section === 0" class="card card-gallery card-appearance">
        <div class="card-head">
          <span class="card-icon" aria-hidden="true"><svg><use href="#i-palette" /></svg></span>
          <div class="card-title"><h2>材质与颜色</h2><p>决定灵动岛如何融入你的桌面</p></div>
        </div>
        <label class="switch row">
          <span><strong>流光边框</strong><small>{{ settings.rgbBorder ? '彩色光带沿主岛和卫星岛的边缘缓慢环绕' : '跟随主题色，光斑自然涌动、偶尔闪亮' }}</small></span>
          <input type="checkbox" role="switch" class="toggle" :checked="settings.flowBorder" :disabled="busy" @change="patch({ flowBorder: ($event.target as HTMLInputElement).checked })" />
        </label>
        <div v-if="settings.flowBorder" class="segmented rim-picker" role="group" aria-label="边框样式">
          <button type="button" :aria-pressed="!settings.rgbBorder" :class="{ active: !settings.rgbBorder }" :disabled="busy" @click="patch({rgbBorder:false})"><i aria-hidden="true" />主题流光</button>
          <button type="button" :aria-pressed="settings.rgbBorder" :class="{ active: settings.rgbBorder }" :disabled="busy" @click="patch({rgbBorder:true})"><i aria-hidden="true" />彩色跑马灯</button>
        </div>
        <MarqueeEditor v-if="settings.flowBorder && settings.rgbBorder" :value="rimDraft ?? settings.marquee" :busy="busy" @preview="previewRim" @save="saveRim" />
        <MaterialGallery :selected="settings.surfaceStyle" :background-color="colorDraft" :disabled="busy" @select="patch({ surfaceStyle: $event })" />
        <small v-if="state?.overlay.materialFallback" class="hint">{{ state.overlay.materialFallback }}</small>
        <div class="field">
          <div class="field-heading">
            <label class="field-label" for="background-opacity">{{ opacityLabel }}<b class="value-chip">{{ settings.surfaceStyle === 'solid' ? 100 : opacityValue }}%</b></label>
            <QButton v-if="settings.surfaceStyle !== 'solid'" size="small" :disabled="busy" :title="settings.surfaceStyle === 'liquid' ? '设为约 20% 的轻微着色，保持通透' : '设为 60%，让背景效果更明显'" @click="patch({ backgroundOpacity: recommendedOpacity })">推荐强度</QButton>
          </div>
          <input
            id="background-opacity"
            v-model.number="opacityDraft"
            class="range opacity-range"
            type="range"
            min="35"
            max="100"
            step="5"
            :style="{ '--fill': fill(opacityDraft, 35, 100), '--swatch': colorHex }"
            :disabled="busy || settings.surfaceStyle === 'solid'"
            @input="preview({ backgroundOpacity: opacityDraft / 100 })"
            @change="patch({ backgroundOpacity: opacityDraft / 100 })"
          />
        </div>
        <div v-if="settings.surfaceStyle === 'frosted'" class="field">
          <div class="field-heading">
            <label class="field-label" for="frost-blur">磨砂模糊<b class="value-chip">{{ frostBlurDraft }} px</b><small>越小越能看清背后的窗口标题</small></label>
          </div>
          <input
            id="frost-blur"
            v-model.number="frostBlurDraft"
            class="range"
            type="range"
            min="0"
            max="40"
            step="1"
            :style="{ '--fill': fill(frostBlurDraft, 0, 40) }"
            :disabled="busy"
            @input="preview({ frostBlur: frostBlurDraft })"
            @change="patch({ frostBlur: frostBlurDraft })"
          />
        </div>
        <div class="field">
          <div class="field-heading">
            <span class="field-label">{{ { liquid: '玻璃色调', jelly: '果冻颜色' }[settings.surfaceStyle as string] ?? '背景颜色' }}<small v-if="settings.surfaceStyle === 'liquid'">液态玻璃会按背景自动切换深浅，色调只是轻微染色</small><small v-else-if="settings.surfaceStyle === 'jelly'">果冻的颜色就是它的主体</small></span>
            <QButton size="small" :disabled="busy" @click="applyColor(DEFAULT_COLOR)">恢复默认</QButton>
          </div>
          <div class="swatches" role="group" aria-label="常用背景色">
            <label class="color-well" :style="{ '--c': colorHex }" title="自定义颜色">
              <input id="background-color" class="color-picker" type="color" aria-label="选择背景颜色" :value="colorHex" :disabled="busy" @input="previewColor" @change="pickColor" />
            </label>
            <button
              v-for="preset in swatches"
              :key="preset.name"
              type="button"
              class="swatch"
              :class="{ active: sameColor(colorDraft, preset.color) }"
              :style="{ '--c': `rgb(${preset.color.r} ${preset.color.g} ${preset.color.b})` }"
              :title="preset.name"
              :aria-label="`使用${preset.name}`"
              :disabled="busy"
              @click="applyColor(preset.color)"
            />
          </div>
          <div class="color-editor">
            <label v-for="channel in (['r', 'g', 'b'] as const)" :key="channel" class="color-channel" :for="`color-${channel}`">
              <span :data-channel="channel">{{ channel.toUpperCase() }}</span>
              <input :id="`color-${channel}`" v-model.number="colorDraft[channel]" class="text-input" type="number" min="0" max="255" step="1" :disabled="busy" @change="saveColor" @keydown.enter.prevent="saveColor" />
            </label>
            <span class="hex-chip" :title="`当前颜色 ${colorHex.toUpperCase()}`"><i :style="{ background: colorHex }" />{{ colorHex.toUpperCase() }}</span>
          </div>
        </div>
      </section>

      <!-- Placement ------------------------------------------------------- -->
      <section v-if="section === 0" class="card card-position">
        <div class="card-head">
          <span class="card-icon" aria-hidden="true"><svg><use href="#i-move" /></svg></span>
          <div class="card-title"><h2>位置和尺寸</h2><p>拖动滑块时桌面上的灵动岛实时跟随，松手后保存</p></div>
          <div class="card-tools">
            <QButton size="small" :disabled="busy" @click="patch({ anchor: 'topCenter', compactWidth: 232, offsetX: 0, offsetY: 0, scale: 1 })">复位</QButton>
          </div>
        </div>
        <div class="field">
          <span class="field-label">停靠位置</span>
          <div class="monitor">
            <div class="anchor-grid">
              <button
                v-for="option in anchorOptions"
                :key="option.value"
                type="button"
                :class="{ active: settings.anchor === option.value }"
                :aria-pressed="settings.anchor === option.value"
                :data-anchor="option.value"
                :disabled="busy"
                @click="patch({ anchor: option.value })"
              >
                <i class="anchor-mark" :data-anchor="option.value" aria-hidden="true" />{{ option.label }}
              </button>
            </div>
          </div>
        </div>
        <div class="offset-fields">
          <label class="field" for="offset-x"><span class="field-label">横向偏移</span><span class="unit-input"><input id="offset-x" v-model.number="geometryDraft.offsetX" class="text-input" type="number" min="-4096" max="4096" step="4" title="正数向右，负数向左；逻辑像素" :disabled="busy" @change="saveGeometry" @keydown.enter.prevent="saveGeometry" /><em>px</em></span></label>
          <label class="field" for="offset-y"><span class="field-label">纵向偏移</span><span class="unit-input"><input id="offset-y" v-model.number="geometryDraft.offsetY" class="text-input" type="number" min="-4096" max="4096" step="4" title="正数向下，负数向上；逻辑像素" :disabled="busy" @change="saveGeometry" @keydown.enter.prevent="saveGeometry" /><em>px</em></span></label>
        </div>
        <div v-if="!settings.autoScenes" class="field">
          <label class="field-label" for="compact-width">胶囊宽度<b class="value-chip">{{ geometryDraft.compactWidth }} px</b></label>
          <input id="compact-width" v-model.number="geometryDraft.compactWidth" class="range" type="range" min="200" max="480" step="4" :style="{ '--fill': fill(geometryDraft.compactWidth, 200, 480) }" :disabled="busy" @input="previewGeometry" @change="saveGeometry" />
        </div>
        <div class="field">
          <label class="field-label" for="island-scale">整体大小<b class="value-chip">{{ Math.round(geometryDraft.scale * 100) }}%</b></label>
          <input
            id="island-scale"
            v-model.number="geometryDraft.scale"
            class="range"
            type="range"
            min="0.75"
            max="1.5"
            step="0.05"
            :style="{ '--fill': fill(geometryDraft.scale, 0.75, 1.5) }"
            :disabled="busy"
            @input="previewGeometry"
            @change="saveGeometry"
          />
        </div>
      </section>

      <!-- Content --------------------------------------------------------- -->
      <section v-if="section === 1" class="card wide card-content">
        <div class="card-head">
          <div class="card-title"><h2>设备联动</h2>
            <p>{{ settings.clickThrough ? '关闭鼠标穿透后，可右键胶囊打开设备页。' : settings.smartAvoid && !settings.hideWhileHeld && !settings.ctrlToAvoid ? '按住 ' + shortcut + ' 并右键胶囊可直达设备页。' : '右键桌面胶囊可直达设备页。' }}在线列表已含电量；仅充电时标注「充电中」。</p>
          </div>
          <QButton size="small" @click="$router.push('/devices')">管理设备</QButton>
        </div>
        <template v-if="!settings.autoScenes">
        <div class="card-tools" style="flex-wrap: wrap">
          <QButton v-for="item in state?.placeholders.filter(p => p.key.startsWith('devices.'))" :key="item.key" size="small" @click="insertPlaceholder(item.key)">
            {{ item.label }} · {{ state?.templateValues[item.key] ?? '暂无数据' }}
          </QButton>
        </div>
        <div class="card-head">
          <span class="card-icon" aria-hidden="true"><svg><use href="#i-text" /></svg></span>
          <div class="card-title"><h2>显示内容</h2><p>字体跟随工具箱 · {{ state?.hostFont?.family ?? '默认字体' }}；留空不显示</p></div>
        </div>
        <div class="layout-toolbar">
          <div class="segmented">
            <button type="button" :class="{active: !advanced}" @click="advanced = false">组件布局</button>
            <button type="button" :class="{active: advanced}" @click="advanced = true">高级编辑</button>
          </div>
          <div class="card-tools">
            <QButton size="small" :disabled="busy || !layoutDirty" @click="useLayout(settings)">放弃更改</QButton>
            <QButton size="small" :disabled="busy || !layoutDirty" @click="saveText">保存全部布局</QButton>
          </div>
        </div>
        <div v-if="!advanced" class="layout-toolbar">
          <span class="hint">试用布局 · 同时替换三个状态的草稿</span>
          <div class="placeholder-chips">
            <QButton v-for="preset in layouts" :key="preset.name" size="small" :disabled="busy" @click="useLayout(preset)">{{ preset.name }}</QButton>
            <QButton v-if="previousLayout" size="small" :disabled="busy" @click="useLayout(previousLayout)">撤回预设</QButton>
          </div>
        </div>
        <div class="content-layout" :class="{ visual: !advanced }">
          <div class="content-main">
            <div class="clock-row">
              <div class="clock-options">
                <label class="switch chip-switch">
                  <span><strong>时间占位符显示秒数</strong></span>
                  <input type="checkbox" role="switch" class="toggle small" :checked="settings.showSeconds" :disabled="busy" @change="patch({ showSeconds: ($event.target as HTMLInputElement).checked })" />
                </label>
              </div>
              <div class="segmented clock-format">
                <button type="button" :class="{ active: settings.clock24Hour }" :disabled="busy" @click="patch({ clock24Hour: true })">24 小时制</button>
                <button type="button" :class="{ active: !settings.clock24Hour }" :disabled="busy" @click="patch({ clock24Hour: false })">12 小时制</button>
              </div>
            </div>
            <div class="field custom-text-field">
              <div class="segmented text-modes">
                <button v-for="(label, mode) in textLabels" :key="mode" type="button" :class="{ active: textMode === mode }" :aria-pressed="textMode === mode" @click="selectTextMode(mode)">{{ label }}</button>
              </div>
              <LayoutEditor v-if="!advanced" :key="textMode" :source="activeTextDraft" :expanded="textMode === 'expandedText'" :labels="componentLabels" :busy="busy" @change="activeTextDraft = $event" />
              <template v-else>
              <label class="field-label" :for="textInputId">{{ textLabels[textMode] }}文本<small>{{ textHints[textMode] }}</small></label>
              <div class="text-editor">
                <textarea v-if="textMode === 'expandedText'" :id="textInputId" v-model="activeTextDraft" class="text-input expanded-text-input" rows="4" maxlength="1024" placeholder="**标题**&#10;{icon.clock} {time}{space}{codex.remaining}" :disabled="busy" @keydown.ctrl.enter.prevent="saveText" />
                <input v-else :id="textInputId" v-model="activeTextDraft" class="text-input" type="text" maxlength="1024" placeholder="**文字** {icon.clock}{space}{time}；留空隐藏" :disabled="busy" @keydown.enter.prevent="saveText" />
              </div>
              <details class="widget-tools">
                <summary>模型图标、额度与电量圆环</summary>
                <div class="placeholder-chips format-tools">
                  <button v-for="item in widgetChoices.filter(w => textMode === 'expandedText' || !w.key.startsWith('card.'))" :key="item.key" class="token" type="button" :title="'插入 {' + item.key + '}'" :disabled="busy" @pointerdown.prevent @click="insertPlaceholder(item.key)">{{ item.name }}</button>
                </div>
                <small>仅 Codex 和手机电量已接入。灰环表示无数据或 0%，橙点表示缓存。展开时卡片显示数值与名称。<br />可追加 |hideEmpty、|color=#B69CFF、|size=48、|thickness=3、|center=percent、|label=主额度。Codex 分窗口可用 {ring.codex.primary.remaining} 和 {ring.codex.secondary.remaining}。</small>
              </details>
              <div class="placeholder-chips format-tools">
                <button v-for="item in [{ name: '加粗', marker: '**' }, { name: '斜体', marker: '*' }, { name: '删除线', marker: '~~' }, { name: '等宽', marker: '`' }]" :key="item.marker" type="button" class="token" :disabled="busy" @pointerdown.prevent @click="formatSelection(item.marker)">{{ item.name }}</button>
                <button v-for="item in [{ name: '时钟图标', key: 'icon.clock' }, { name: '状态图标', key: 'icon.status' }, { name: '左右分隔', key: 'space' }]" :key="item.key" type="button" class="token" :disabled="busy" :title="`插入 {${item.key}}`" @pointerdown.prevent @click="insertPlaceholder(item.key)">{{ item.name }}</button>
              </div>
              <small class="hint">轻量 Markdown：**加粗**、*斜体*、~~删除线~~、`等宽`。同一行只认最后一个 {space}；用反斜杠转义语法。最多 1024 字，显示最多 256 字，右侧优先保留。</small>
              </template>
              <div class="render-line" :class="{ dirty: activeTextDraft !== settings[textMode] }">
                <span class="render-tag">{{ activeTextDraft !== settings[textMode] ? '未保存' : '效果' }}</span>
                <div class="render-text"><span v-if="richEmpty(renderedDraft)">（这一状态不显示文本）</span><template v-else><RichLine v-for="(line, i) in renderedDraft.lines" :key="i" :line="line" :wrap="textMode === 'expandedText'" /></template></div>
              </div>
            </div>
          </div>
          <div v-if="advanced" class="content-side">
            <div class="field">
              <span class="field-label">插入占位符<small>所有数据只通过占位符显示，悬停看当前值</small></span>
              <div class="placeholder-groups">
                <div v-for="group in placeholderGroups" :key="group.name" class="placeholder-group">
                  <span class="group-name">{{ group.name }}</span>
                  <div class="placeholder-chips">
                    <button v-for="item in group.items" :key="item.key" type="button" class="token" :disabled="busy" :title="placeholderTitle(item.key)" @click="insertPlaceholder(item.key)">{{ item.label }}</button>
                  </div>
                </div>
              </div>
              <small class="hint">单独缺省：<code>{codex.remaining|暂无额度}</code></small>
            </div>
            <div class="field">
              <label class="field-label" for="placeholder-fallback">占位符无数据时显示</label>
              <div class="text-editor">
                <input id="placeholder-fallback" v-model="fallbackDraft" class="text-input" type="text" maxlength="48" placeholder="留空则隐藏缺失数据" :disabled="busy" @keydown.enter.prevent="patch({ placeholderFallback: fallbackDraft })" />
                <QButton size="small" :disabled="busy || fallbackDraft === settings.placeholderFallback" @click="patch({ placeholderFallback: fallbackDraft })">保存</QButton>
              </div>
            </div>
          </div>
        </div>
        </template>
      </section>

      <TimerControls v-if="section === 1 && state && settings" :settings="settings" :timers="state.timers" :busy="busy" :can-run="canSimulate" :usage="timerUsage" :mode-label="textLabels[textMode]" @patch="patch" @insert="key => { if (settings?.autoScenes) patch({autoScenes:false}); insertPlaceholder(key) }" @command="(kind, action) => run(() => timerCommand(kind, action), applyState)" />

      <!-- Behaviour ------------------------------------------------------- -->
      <section v-if="section === 2" class="card card-general">
        <div class="card-head">
          <span class="card-icon" aria-hidden="true"><svg><use href="#i-sliders" /></svg></span>
          <div class="card-title"><h2>行为</h2><p>悬停、遮挡、显示器与全屏</p></div>
        </div>
        <div class="setting-list">
          <label class="switch row">
            <span><strong>智能避让</strong><small>{{ settings.hideWhileHeld ? '按住 ' + shortcut + ' 隐藏全部岛，松开恢复。' : settings.ctrlToAvoid ? '按住 ' + shortcut + ' 靠近时收成光条，展开后不避让。' : '靠近时自动避让，按住 ' + shortcut + ' 可操作。' }}</small></span>
            <input type="checkbox" role="switch" class="toggle" :checked="settings.smartAvoid" :disabled="busy" @change="patch({ smartAvoid: ($event.target as HTMLInputElement).checked })" />
          </label>
          <div v-if="settings.smartAvoid" class="avoid-options">
            <div class="row">
              <span><strong>避让按键</strong><small>点击录制，松开保存，Esc 取消。建议避开系统快捷键。</small></span>
              <button type="button" class="avoid-key" :class="{recording}" :disabled="busy"
                @click="recorded = []; recording = true" @blur="recording = false"
                @keydown="captureKey" @keyup="finishKey">{{ recording ? chordName(recorded) || '请按下按键…' : shortcut }}</button>
            </div>
            <label class="switch row">
              <span><strong>按住按键就隐藏</strong><small>替代靠近避让，无需移动鼠标。展开时也隐藏主岛和卫星岛。</small></span>
              <input type="checkbox" role="switch" class="toggle" :checked="settings.hideWhileHeld" :disabled="busy" @change="patch({hideWhileHeld: ($event.target as HTMLInputElement).checked})" />
            </label>
            <template v-if="!settings.hideWhileHeld">
            <div class="segmented">
              <button type="button" :class="{active:settings.ctrlToAvoid}" :disabled="busy" @click="patch({ctrlToAvoid:true})">按住避让</button>
              <button type="button" :class="{active:!settings.ctrlToAvoid}" :disabled="busy" @click="patch({ctrlToAvoid:false})">按住操作</button>
            </div>
            <div class="offset-fields">
              <label v-for="field in avoidFields" :key="field.key" class="field">
                <span class="field-label">{{ field.label }}</span>
                <span class="unit-input">
                  <input class="text-input" type="number" min="0" :max="field.max" :value="settings[field.key]" :disabled="busy" @change="saveAvoid($event, field)" @keydown.enter.prevent="($event.target as HTMLInputElement).blur()" />
                  <em>{{ field.unit }}</em>
                </span>
              </label>
            </div>
            </template>
            <div class="avoid-help">
              <small v-if="!settings.hideWhileHeld">距离为 0 时移入才避让，时间为 0 时立即执行。</small>
              <QButton size="small" :disabled="busy" @click="patch({ avoidKeys:[17], hideWhileHeld:false, ctrlToAvoid:true, avoidDistance: 20, avoidShrinkMs: 200, avoidDelayMs: 300, avoidRestoreMs: 200 })">恢复避让默认值</QButton>
            </div>
          </div>
          <label class="switch row">
            <span><strong>悬停时展开文本</strong><small>指针停留在胶囊上时显示第二行</small></span>
            <input type="checkbox" role="switch" class="toggle" :checked="settings.peekOnHover" :disabled="busy" @change="patch({ peekOnHover: ($event.target as HTMLInputElement).checked })" />
          </label>
          <label class="switch row">
            <span><strong>鼠标穿透</strong><small>点击胶囊位置时操作下方窗口；在这里关闭穿透。</small></span>
            <input type="checkbox" role="switch" class="toggle" :checked="settings.clickThrough" :disabled="busy" @change="patch({ clickThrough: ($event.target as HTMLInputElement).checked })" />
          </label>
        </div>
        <div class="obstruction-actions">
          <QButton size="small" :disabled="busy || !canSimulate" @click="run(hideTemporarily, applyState)">隐藏 30 秒</QButton>
          <QButton size="small" :disabled="busy || !state?.hiddenSeconds" @click="run(restoreIsland, applyState)">恢复显示{{ state?.hiddenSeconds ? ` · ${state.hiddenSeconds}s` : '' }}</QButton>
        </div>
        <div class="field">
          <span class="field-label">显示在哪块屏幕</span>
          <div class="segmented">
            <button
              v-for="option in monitorOptions"
              :key="option.value"
              type="button"
              :class="{ active: settings.monitorStrategy === option.value }"
              :disabled="busy"
              @click="patch({ monitorStrategy: option.value })"
            >
              {{ option.value === 'primary' ? '主显示器' : '鼠标所在屏' }}
            </button>
          </div>
        </div>
        <div class="field">
          <span class="field-label">全屏游戏或应用<small>隐藏主岛和卫星岛，退出全屏后恢复。含覆盖屏幕的无边框窗口。</small></span>
          <div class="segmented">
            <button
              v-for="option in fullscreenOptions"
              :key="option.value"
              type="button"
              :class="{ active: settings.fullscreenPolicy === option.value }"
              :disabled="busy"
              @click="patch({ fullscreenPolicy: option.value })"
            >
              {{
                option.value === 'always'
                  ? '始终显示'
                  : option.value === 'hide'
                    ? '隐藏'
                    : '仅提醒'
              }}
            </button>
          </div>
          <small class="hint">「仅提醒」只放行需要你处理或已经失败的任务。</small>
        </div>
      </section>

      <!-- Providers ------------------------------------------------------- -->
      <section v-if="section === 3" class="card wide card-providers">
        <div class="card-head">
          <span class="card-icon" aria-hidden="true"><svg><use href="#i-plug" /></svg></span>
          <div class="card-title"><h2>数据来源</h2><p>灵动岛只显示它真正观察到的数据</p></div>
          <div class="card-tools">
            <QButton size="small" :disabled="busy" @click="run(refreshProviders, applyState)">刷新</QButton>
          </div>
        </div>
        <div class="providers">
          <ProviderCard
            v-for="row in providerRows"
            :key="row.kind"
            :kind="row.kind"
            :implemented="row.implemented"
            :status="statusFor(row.kind)"
            :account="row.kind === 'codex' ? state?.codexAccount ?? null : null"
          />
        </div>
        <label class="switch row">
          <span>
            <strong>Codex 卫星岛</strong>
            <small>根据本地会话事件显示工作数，最后一项完成时绘制对勾。关闭后停止读取会话事件。</small>
          </span>
          <input type="checkbox" role="switch" class="toggle" :checked="settings.codexSatellite" :disabled="busy" @change="patch({ codexSatellite: ($event.target as HTMLInputElement).checked })" />
        </label>
        <label class="switch row">
          <span>
            <strong>在文本中显示 Codex 数据</strong>
            <small>{{ state?.codexProgram.error ?? (state?.codexProgram.running ? '已检测到 Codex · 自动接入' : '等待 Codex 启动') }}</small>
          </span>
          <input type="checkbox" role="switch" class="toggle" :checked="settings.showCodexData" :disabled="busy" @change="patch({ showCodexData: ($event.target as HTMLInputElement).checked })" />
        </label>
      </section>

      <!-- Diagnostics ----------------------------------------------------- -->
      <details v-if="section === 3" class="card wide glass-sources">
        <summary>玻璃实现 · 借鉴来源</summary>
        <div class="glass-source-links">
          <a href="https://github.com/hicccc77/electron-liquid-glass" target="_blank" rel="noopener noreferrer"
             @click.prevent="run(() => openGlassReference('electron-liquid-glass'), () => {})">electron-liquid-glass ↗</a>
          <span>MIT · DXGI / D3D11 / DirectComposition 架构、分离模糊与折射思路</span>
          <a href="https://github.com/poncippg-spec/liquidDX11" target="_blank" rel="noopener noreferrer"
             @click.prevent="run(() => openGlassReference('liquidDX11'), () => {})">liquidDX11 ↗</a>
          <span>MIT（原始代码）· 磨砂、SDF 轮廓及边缘光照思路</span>
        </div>
      </details>
      <section v-if="section === 3" class="card wide card-diagnostics">
        <div class="card-head">
          <span class="card-icon" aria-hidden="true"><svg><use href="#i-pulse" /></svg></span>
          <div class="card-title"><h2>诊断</h2><p>只记录生命周期与错误</p></div>
          <div class="card-tools head-actions">
            <QButton size="small" :disabled="busy" @click="loadDiagnostics()">读取日志</QButton>
            <QButton size="small" :disabled="busy" @click="wipeDiagnostics()">清空</QButton>
          </div>
        </div>
        <DiagnosticsPanel :diagnostics="diagnostics" />
      </section>
    </div>

    <footer class="footer">
      <span class="muted">
        已运行 {{ state?.uptimeSeconds ?? 0 }} 秒 ·
        工具箱内置
      </span>
      <span v-if="state?.overlay.visible" class="muted telemetry">
        原生渲染 {{ state.overlay.renderCount }} 帧<template v-if="state.overlay.renderBackend === 'dxgi-d3d11-directcomposition'"> · GPU 玻璃</template>
      </span>
    </footer>
  </div>
  </QPage>
</template>

<style src="./styles.css"></style>
