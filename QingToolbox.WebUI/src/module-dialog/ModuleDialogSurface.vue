<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import QModal from '../design-system/components/QModal.vue'
import QModalLabel from '../design-system/components/QModalLabel.vue'
import QModalInput from '../design-system/components/QModalInput.vue'
import QButton from '../design-system/components/QButton.vue'
import { applyAppearance } from '../design-system/module/hostAppearance'
import { applyFontPresentation } from '../presentation/fontPresentation'
import type { SettingsFont } from '../contracts/settings'
import type { ModuleDialog, ModuleDialogResult } from '../design-system/module/hostPopups'

type OwnerRect = { x: number; y: number; width: number; height: number }
type Snapshot = { id: string; moduleId: string; moduleName: string; request: ModuleDialog; appearancePreset: string; theme: string; closeLabel: string; font?: SettingsFont; ownerRect?: OwnerRect | null }
const item = ref<Snapshot | null>(null), values = ref<Record<string, string>>({}), open = ref(false), busy = ref(false), error = ref('')
let disposed = false, unlisten: UnlistenFn | undefined, exitTimer: ReturnType<typeof setTimeout> | undefined

const mark = computed(() => Array.from(item.value?.moduleName.trim() ?? '')[0]?.toUpperCase() ?? '•')
const primary = computed(() => item.value?.request.buttons.find(button => button.variant === 'primary'))

/** Dim exactly the window that asked; the rest of this window stays clear. */
function placeScrim(owner: OwnerRect | null | undefined) {
  const style = document.documentElement.style
  for (const [key, value] of Object.entries(owner ?? {})) style.setProperty(`--module-dialog-owner-${key}`, `${value}px`)
}

async function refreshAppearance() {
  const snapshot = await invoke<Snapshot>('get_module_dialog')
  if (disposed) return
  applyAppearance(snapshot)
  placeScrim(snapshot.ownerRect)
  await applyFontPresentation(snapshot.font)
  if (item.value) item.value.closeLabel = snapshot.closeLabel
  return snapshot
}
function finish(buttonId?: string) {
  if (!item.value || busy.value) return
  busy.value = true; error.value = ''; open.value = false
  const id = item.value.id
  const result: ModuleDialogResult | null = buttonId ? { buttonId, values: { ...values.value } } : null
  const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false
  exitTimer = setTimeout(() => {
    void invoke('complete_module_dialog', { id, result }).catch(() => {
      if (!disposed) { error.value = '未能提交，请重试。'; busy.value = false; open.value = true }
    })
  }, reduced ? 0 : 220)
}
/** Enter in a field answers with the primary button, as a form would. */
function submit(event: KeyboardEvent) {
  if (event.isComposing || !primary.value || !(event.target instanceof HTMLInputElement)) return
  event.preventDefault()
  finish(primary.value.id)
}
onMounted(async () => {
  try {
    const unsubscribe = await listen('qing:module-dialog-appearance', () => { void refreshAppearance().catch(() => {}) })
    if (disposed) { unsubscribe(); return }
    unlisten = unsubscribe
    const snapshot = await refreshAppearance()
    if (!snapshot || disposed) return
    item.value = snapshot
    values.value = Object.fromEntries((snapshot.request.inputs ?? []).map(v => [v.id, v.value ?? '']))
    await nextTick()
    await invoke('present_module_dialog')
    if (!disposed) open.value = true
  } catch (failure) {
    console.warn('Host module dialog initialization failed', failure)
    // Never leave the caller hanging if a host renderer cannot initialize.
    void invoke('module_dialog_initialization_failed').catch(() => {})
  }
})
onBeforeUnmount(() => { disposed = true; unlisten?.(); if (exitTimer) clearTimeout(exitTimer) })
</script>

<template>
  <QModal v-if="item" :open="open" :title="item.request.title" :busy="busy" :close-label="item.closeLabel" :backdrop-close="false"
    layer-class="host-module-dialog-layer" panel-class="host-module-dialog-card" @close="finish()">
    <template #eyebrow>
      <div class="module-dialog-source"><span class="module-dialog-mark" aria-hidden="true">{{ mark }}</span><span>{{ item.moduleName }}</span><small>{{ item.moduleId }}</small></div>
    </template>
    <QModalLabel v-for="(label, index) in item.request.labels" :key="index" class="module-dialog-text">{{ label }}</QModalLabel>
    <QModalInput v-for="input in item.request.inputs" :key="input.id" v-model="values[input.id]" :label="input.label" :type="input.type" :placeholder="input.placeholder" :max-length="input.maxLength ?? 2048" :disabled="busy" @keydown.enter="submit" />
    <p v-if="error" class="module-dialog-error" role="alert">{{ error }}</p>
    <template #actions><QButton v-for="button in item.request.buttons" :key="button.id" :variant="button.variant" :disabled="busy" @click="finish(button.id)">{{ button.label }}</QButton></template>
  </QModal>
</template>

<style>
html.module-dialog-document,html.module-dialog-document body,html.module-dialog-document #app{width:100%;height:100%;margin:0;overflow:hidden;background:transparent!important;font-family:var(--q-font-family)}
.host-module-dialog-layer{background:transparent!important;backdrop-filter:none!important;user-select:none}
.host-module-dialog-layer::before{content:'';position:fixed;z-index:-1;left:var(--module-dialog-owner-x,0px);top:var(--module-dialog-owner-y,0px);width:var(--module-dialog-owner-width,100%);height:var(--module-dialog-owner-height,100%);border-radius:8px;background:color-mix(in srgb,#050a14 34%,transparent)}
.host-module-dialog-card{width:min(100%,460px)}
.module-dialog-source{display:flex;align-items:center;gap:7px;min-width:0;color:var(--q-text-2);font-size:12px;font-weight:600;overflow-wrap:anywhere}
.module-dialog-source small{overflow:hidden;color:var(--q-text-3);font-size:11px;font-weight:400;text-overflow:ellipsis;white-space:nowrap}
.module-dialog-mark{display:grid;flex:none;place-items:center;width:20px;height:20px;border-radius:6px;background:linear-gradient(150deg,color-mix(in oklab,var(--q-brand) 75%,white),var(--q-brand));color:#fff;font-size:11px;font-weight:750}
.module-dialog-text{white-space:pre-wrap;overflow-wrap:anywhere;user-select:text}.module-dialog-error{margin:0;color:var(--q-danger);font-size:12px}
.host-module-dialog-layer .q-modal-header h2{min-width:0;overflow-wrap:anywhere}
.host-module-dialog-layer .q-modal-field{min-width:0;overflow-wrap:anywhere}.host-module-dialog-layer .q-button{max-width:100%;height:auto;white-space:normal;overflow-wrap:anywhere}.host-module-dialog-layer .q-button-content{min-width:0}
</style>
