<script setup lang="ts">
import { inject, onBeforeUnmount, onMounted, ref, watch, watchEffect } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { useRoute, useRouter } from 'vue-router'
import { useThemeStore, normalizeThemeMode } from './themeStore'
import { useAppearancePresetStore } from '../design-system/tokens/appearancePresets'
import { useToastStore } from './toastStore'
import { useAppStore } from './store'
import { useSettingsStore } from './settingsStore'
import type { SettingsClient } from '../bridge/clients/SettingsClient'
import QSidebarLayout from '../design-system/layouts/QSidebarLayout.vue'
import QCommandPalette from '../design-system/components/QCommandPalette.vue'
import QToast from '../design-system/components/QToast.vue'
import QModal from '../design-system/components/QModal.vue'
import QButton from '../design-system/components/QButton.vue'
type DesktopSession = {id:string;mode:string;name:string}
const desktop = ref<DesktopSession>()
let desktopListener: Promise<() => void> | undefined
async function decide(mode:string) {
  if (!desktop.value) return
  try { await invoke('desktop_decision', {session:desktop.value.id,mode}) }
  catch { desktop.value = undefined }
}
import { useLocalization } from '../localization/localization'
import { routeTitleKeyByPath } from './router'
import { applyFontPresentation } from '../presentation/fontPresentation'
import QTitleBar from '../design-system/components/QTitleBar.vue'
import { TauriTransport } from '../bridge/transport/TauriTransport'
import DeviceTransferPanel from '../pages/DeviceTransferPanel.vue'
import { createDeviceTransferRequests, type TransferDevice } from './deviceTransferRequests'

const nativeTitleBar = TauriTransport.isAvailable()

const theme = useThemeStore()
const appearance = useAppearancePresetStore()
const app = useAppStore()
const settings = useSettingsStore()
const client = inject<SettingsClient>('settingsClient')!
const commandPaletteOpen = ref(false)
const transferRequests = createDeviceTransferRequests()
const transferRequest = transferRequests.request
const pausedTransfer = transferRequests.pausedOutgoing
function openCommandPalette() { commandPaletteOpen.value = true }
function openDeviceTransfer(event: Event) {
  const device = (event as CustomEvent<TransferDevice>).detail
  if (nativeTitleBar) void transferRequests.openOutgoing(device)
}
const route = useRoute()
const router = useRouter()
const { currentLocale, t } = useLocalization()

async function loadSettings() {
  settings.begin()
  try { settings.complete(await client.getSnapshot()) }
  catch (error) { settings.fail(error) }
}
function onGlobalKeydown(event: KeyboardEvent) {
  if ((event.ctrlKey || event.metaKey) && !event.altKey && event.key.toLocaleLowerCase() === 'k') {
    event.preventDefault()
    commandPaletteOpen.value = true
  }
}

// Resolve the actual skin token, including dark and system mode overrides.
let stopRimTheme: (() => void) | undefined
function bindRimTheme() {
  const root = document.documentElement
  const motion = matchMedia('(prefers-reduced-motion: reduce)')
  const dark = matchMedia('(prefers-color-scheme: dark)')
  const probe = document.createElement('span')
  probe.style.cssText = 'position:absolute;visibility:hidden;color:var(--q-brand)'
  root.appendChild(probe)
  const sync = () => {
    const rgb = getComputedStyle(probe).color.match(/\d+/g)?.map(Number)
    if (!rgb || rgb.length < 3) return
    const color = (rgb[0] << 16) | (rgb[1] << 8) | rgb[2]
    void invoke('island_command', { method: 'syncBorderTheme', payload: { color, reduce: motion.matches } })
      .catch(() => { /* The native default remains usable during shutdown. */ })
  }
  const observer = new MutationObserver(sync)
  observer.observe(root, { attributes: true, attributeFilter: ['data-theme', 'data-appearance-preset'] })
  motion.addEventListener('change', sync)
  dark.addEventListener('change', sync)
  sync()
  return () => {
    observer.disconnect()
    motion.removeEventListener('change', sync)
    dark.removeEventListener('change', sync)
    probe.remove()
  }
}
const toast = useToastStore()
let dropListener: Promise<() => void> | undefined
let islandListener: Promise<() => void> | undefined
onMounted(() => {
  if (nativeTitleBar) desktopListener = listen<DesktopSession>('desktop-session', ({payload}) => {
    desktop.value = payload.mode === 'end' ? undefined : payload
  })
  if (nativeTitleBar) dropListener = listen<{device: TransferDevice; paths: string[]; problem?: string}>('badge:send', async ({ payload }) => {
    if (payload.problem) return toast.show(payload.problem, 'warning')
    if (!await transferRequests.openOutgoing(payload.device, payload.paths)) {
      await invoke('quick_transfer_feedback', { phase: 'attention' }).catch(() => undefined)
      toast.show('已有其他传输，请完成后再拖入文件。', 'warning')
    }
  }, { target: 'main' })
  if (nativeTitleBar) islandListener = listen('island-open-devices', () => { void router.push('/devices') })
  theme.set(theme.mode)
  appearance.set(appearance.id)
  if (nativeTitleBar && typeof matchMedia === "function") stopRimTheme = bindRimTheme()
  window.addEventListener('keydown', onGlobalKeydown)
  window.addEventListener('qing:open-device-transfer', openDeviceTransfer)
  window.addEventListener('qing:open-command-palette', openCommandPalette)
  if (nativeTitleBar) transferRequests.start()
})
onBeforeUnmount(() => {
  void desktopListener?.then(stop => stop())
  stopRimTheme?.()
  void dropListener?.then(stop => stop())
  void islandListener?.then(stop => stop())
  window.removeEventListener('keydown', onGlobalKeydown)
  window.removeEventListener('qing:open-device-transfer', openDeviceTransfer)
  window.removeEventListener('qing:open-command-palette', openCommandPalette)
  transferRequests.stop()
})
watch(() => app.bridge, bridge => {
  if (bridge === 'Connected' && settings.status === 'idle') void loadSettings()
}, { immediate: true })
watch(() => settings.snapshot?.appearancePresetId, presetId => {
  if (presetId !== undefined) appearance.set(presetId)
}, { immediate: true })
// Applied here rather than only on the settings page: the host owns the mode
// because module windows have to be told about it, so whatever it reports wins
// over the copy this window cached in local storage for its first paint.
watch(() => settings.snapshot?.themeMode, mode => {
  if (mode !== undefined) theme.set(normalizeThemeMode(mode))
}, { immediate: true })
watch(() => settings.snapshot?.font, font => {
  void applyFontPresentation(font)
}, { immediate: true, deep: true })
watchEffect(() => {
  if (route.path === '/diagnostics' && app.snapshot && app.snapshot.environmentKind !== 'Development') {
    void router.replace('/')
  }
  document.documentElement.lang = currentLocale.value
  const titleKey = routeTitleKeyByPath[route.path as keyof typeof routeTitleKeyByPath]
  document.title = `${titleKey ? t(titleKey) : t('app.productName')} · ${t('app.productName')}${app.snapshot?.environmentKind === 'Development' ? ' [Dev]' : ''}`
})
</script>

<template>
  <div class="q-desktop-frame" :class="{ 'with-titlebar': nativeTitleBar }">
  <QTitleBar v-if="nativeTitleBar" />
  <QSidebarLayout @open-command-palette="commandPaletteOpen = true">
    <router-view />
  </QSidebarLayout>
  </div>
  <QCommandPalette :open="commandPaletteOpen" @close="commandPaletteOpen = false" />
  <DeviceTransferPanel v-for="request in (pausedTransfer ? [pausedTransfer, transferRequest] : [transferRequest]).filter(item => item !== null)" :key="`${request.device.id}:${request.incoming}`" :device="request.device" :files="request.files" :incoming="request.incoming" :suspended="request === pausedTransfer" @incoming="transferRequests.showIncoming" @close="transferRequests.closeRequest" />
  <QToast />
  <QModal v-if="desktop?.mode === 'pending'" :open="true" title="共享电脑主屏幕？" @close="decide('stop')">
    <strong>{{ desktop.name }} 请求远程访问</strong>
    <p>允许控制后，对方可点击、滚动和输入文字。授权仅限本次连接，长按 F12 可随时停止。</p>
    <template #actions>
      <QButton @click="decide('stop')">拒绝</QButton>
      <QButton @click="decide('view')">仅观看</QButton>
      <QButton variant="primary" @click="decide('control')">允许控制</QButton>
    </template>
  </QModal>
  <button v-else-if="desktop" class="desktop-stop" @click="decide('stop')">● {{ desktop.name }} · {{ desktop.mode === 'view' ? '正在观看' : '正在控制' }} · 结束共享</button>
</template>
<style>
.desktop-stop { position:fixed; top:48px; right:18px; z-index:9999; padding:10px 16px; border:none; border-radius:20px; color:white; background:#b42340; box-shadow:0 4px 14px #0002; cursor:pointer }
.q-desktop-frame { height: 100%; min-height: 0; }
.q-desktop-frame.with-titlebar { display: grid; grid-template-rows: 40px minmax(0, 1fr); }
.q-desktop-frame { user-select: none; -webkit-user-select: none; }
.q-desktop-frame :is(input, textarea, [contenteditable="true"], pre, code, .logs-table, .log-details, [data-selectable]) {
  user-select: text; -webkit-user-select: text;
}
.q-desktop-frame img { -webkit-user-drag: none; }
</style>
<style src="../styles/sidebar.css"></style>
