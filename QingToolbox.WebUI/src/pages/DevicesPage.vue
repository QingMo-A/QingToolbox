<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import { Channel, invoke } from '@tauri-apps/api/core'
import QrcodeVue from 'qrcode.vue'
import { useAppStore } from '../app/store'
import QPage from '../design-system/components/QPage.vue'
import QIcon from '../design-system/components/QIcon.vue'
import QButton from '../design-system/components/QButton.vue'
import QModal from '../design-system/components/QModal.vue'
import QModalLabel from '../design-system/components/QModalLabel.vue'
import QModalInput from '../design-system/components/QModalInput.vue'
import { useLocalization } from '../localization/localization'
import { TauriTransport } from '../bridge/transport/TauriTransport'
import DeviceReceiveSettings from './DeviceReceiveSettings.vue'
import DeviceCommandDialog from './DeviceCommandDialog.vue'
import NotificationFilters from './NotificationFilters.vue'

type DeviceGroup = 'intimate' | 'connected'
type NearbyDevice = { id: string; name: string; platform: 'windows' | 'android'; status: 'Unverified' }
type PairedDevice = { id: string; discoveryId: string; name: string; remark?: string | null; platform: 'windows' | 'android'; relationship: 'Connected' | 'Intimate'; autoDesktop?: boolean; clipboardRelay?: boolean }
const desktopPeer = ref<PairedDevice | null>(null)
const filterPeer = ref<PairedDevice | null>(null)
function syncPeerMenu(event: Event) {
  const menu = event.currentTarget as HTMLElement
  const trigger = menu.previousElementSibling as HTMLButtonElement
  const open = menu.matches(':popover-open')
  trigger.setAttribute('aria-expanded', String(open))
  if (!open) return
  const anchor = trigger.getBoundingClientRect()
  const above = anchor.bottom + menu.offsetHeight + 12 > window.innerHeight
  menu.style.left = Math.max(8, anchor.right - menu.offsetWidth) + 'px'
  menu.style.top = Math.max(8, above ? anchor.top - menu.offsetHeight - 6 : anchor.bottom + 6) + 'px'
}

function dismissPeerMenu(event: Event) {
  const element = event.currentTarget as HTMLElement
  if (element.hasAttribute('popover')) element.hidePopover?.()
  else element.querySelectorAll<HTMLElement>('[popover]').forEach(menu => menu.hidePopover?.())
}
async function toggleDesktop() {
  const peer = desktopPeer.value
  if (!peer || actionBusy.value) return
  desktopPeer.value = null
  await deviceAction('set_auto_desktop',{peerId:peer.id,enabled:!peer.autoDesktop},peer.id)
}
type PendingPair = { sessionId: string; discoveryId: string; name: string; platform: 'windows' | 'android'; code: string; incoming: boolean; localApproved: boolean }
type DeviceAction = 'upgrade' | 'disconnect' | 'demote'
type PendingDeviceAction = { sessionId: string; peerId: string; name: string; action: DeviceAction; localApproved: boolean }
type DeviceNotice = { id: string; peerName: string; action: DeviceAction }
type DeviceBattery = { peerId: string; percent: number; charging: boolean; receivedAtMs: number }
type PairingSnapshot = { error: string | null; pending: PendingPair[]; paired: PairedDevice[]; actions?: PendingDeviceAction[]; notices?: DeviceNotice[]; batteries?: DeviceBattery[]; revocations?: PairedDevice[]; online?: string[]; inbound?: string[]; outbound?: string[] }
type DeviceSnapshot = { enabled: boolean; error: string | null; nearby: NearbyDevice[]; pairing?: PairingSnapshot; commandConsent?: boolean }

const app = useAppStore()
const { t, currentLocale } = useLocalization()
const zh = computed(() => currentLocale.value === 'zh-CN')
const commandPeer = ref<PairedDevice | null>(null)
const remotePeer = ref<PairedDevice | null>(null)
const shareClipboard = ref(false)
const directInput = ref(localStorage.getItem('qing.directInput') === '1')
const remoteBusy = ref(false)
const remoteMessage = ref('')
const remoteStatus = ref({ session: '', state: '', qr: '' })
const remoteLive = computed(() => ['active','switching','saveFailed','inputFailed'].includes(remoteStatus.value.state))
const pairCode = ref('')
const showPair = ref(false)
const connectPort = ref('')
const remoteHints: Record<string,string> = {
  confirm: '请在手机工具箱中确认本次控制。',
  connecting: '正在查找并连接手机的无线调试服务…',
  paired: '无线调试配对成功，正在等待手机连接，无需再次扫码…',
  pair: '仍在查找无线调试连接。已配对无需重新扫码，可直接填写连接端口。',
  checking: '已发现无线调试连接，正在重试身份核对…',
  portFailed: '未能连接。请核对无线调试首页的端口，注意不是配对弹窗的端口。',
  retry: '配对未成功，请检查配对码后重试。',
  noPairPort: '未发现配对广播，请保持手机的配对码弹窗打开。已配对请直接填连接端口。',
  verifying: '正在核对手机身份…',
  active: '已连接。可在投屏窗口顶部调整画面，关闭投屏窗口即可结束控制。',
  starting: '已获得授权，正在启动投屏并等待手机首帧…',
  switching: '正在重新建立画面，保留本次远控授权…',
  saveFailed: '已切换画面，但未能保存到本机。',
  inputFailed: '未能输入，请解锁手机，确认已选择 Qing Input 并点入可编辑的文本框。',
}
async function sendPair(code: string) {
  try {
    await invoke('remote_pair_input', {session: remoteStatus.value.session, code})
    remoteMessage.value = code.startsWith('connect:') ? '正在连接指定端口…' : code ? '正在等待手机广播配对端口…' : '正在结束…'
    pairCode.value = ''
  } catch (e) { remoteMessage.value = (e as {message?:string})?.message || String(e) }
}
function closeRemote() {
  if (remoteBusy.value && !remoteLive.value) {
    if (remoteStatus.value.session) void sendPair('')
    return
  }
  remotePeer.value = null
}
async function startRemote() {
  if (!remotePeer.value || remoteBusy.value) return
  remoteBusy.value = true
  showPair.value = false
  remoteMessage.value = ''
  try {
    const progress = new Channel<typeof remoteStatus.value>()
    progress.onmessage = value => {
      remoteStatus.value = value
      remoteMessage.value = remoteHints[value.state] || ''
    }
    localStorage.setItem('qing.directInput', directInput.value ? '1' : '0')
    await invoke('start_android_remote', { peerId: remotePeer.value.id, quality: 'saved' + (directInput.value ? '+input' : '') + (shareClipboard.value ? '+clipboard' : ''), progress })
    remoteMessage.value = '已结束远程控制。'
  } catch (e) {
    remoteMessage.value = (e as {message?:string})?.message || String(e)
  } finally {
    remoteBusy.value = false
    shareClipboard.value = false
    connectPort.value = ''
    remoteStatus.value = { session: '', state: '', qr: '' }
    pairCode.value = ''
  }
}
const commandConsent = ref(false)
const commandConsentBusy = ref(false)

async function updateCommandConsent(enabled?: boolean) {
  if (!TauriTransport.isAvailable() || commandConsentBusy.value) return
  commandConsentBusy.value = true
  try { commandConsent.value = await invoke<boolean>('device_command_consent', { enabled }) }
  catch (error) { if (enabled !== undefined) actionError.value = String(error) }
  finally { commandConsentBusy.value = false }
}

const selectedGroup = ref<DeviceGroup>('intimate')
const receiveSettingsOpen = ref(false)
const pairedScroll = ref<HTMLElement | null>(null)
const groups: DeviceGroup[] = ['intimate', 'connected']
const deviceName = computed(() => app.snapshot?.deviceName?.trim() || null)
const deviceSnapshot = ref<DeviceSnapshot | null>(null)
const discoveryBusy = ref(false)
const actionBusy = ref<string | null>(null)
const actionError = ref<string | null>(null)
const dismissedError = ref<string | null>(null)
const remarkDevice = ref<PairedDevice | null>(null)
const remarkDraft = ref('')
const remarkBusy = ref(false)
const remarkError = ref<string | null>(null)
const seenNotices = ref<string[]>([])
const rejectedSessions = ref<string[]>([])
const currentNotice = computed(() => deviceSnapshot.value?.pairing?.notices?.find(notice => !seenNotices.value.includes(notice.id)))
const currentPair = computed(() => deviceSnapshot.value?.pairing?.pending.find(pending => !rejectedSessions.value.includes(pending.sessionId)) ?? null)
const currentAction = computed(() => deviceSnapshot.value?.pairing?.actions?.find(pending => !rejectedSessions.value.includes(pending.sessionId)) ?? null)
const currentError = computed(() => actionError.value || deviceSnapshot.value?.pairing?.error || null)
const dialogKind = computed(() => remarkDevice.value ? 'remark' : currentPair.value ? 'pair' : currentAction.value ? 'action' : currentNotice.value ? 'notice' : currentError.value && currentError.value !== dismissedError.value ? 'error' : null)
let refreshTimer: ReturnType<typeof setInterval> | null = null
let refreshGeneration = 0
const localStatus = computed(() => {
  if (deviceSnapshot.value?.error) return t('devices.local.error')
  if (deviceSnapshot.value?.enabled) return t('devices.local.discovering')
  return app.bridge === 'Connected' ? t('devices.local.disabled') : t('devices.local.connecting')
})
const emptyTitle = computed(() => t(`devices.list.${selectedGroup.value}Empty`))
const pairedDevices = computed(() => deviceSnapshot.value?.pairing?.paired.filter(device => device.relationship === (selectedGroup.value === 'intimate' ? 'Intimate' : 'Connected')) ?? [])
const groupCounts = computed(() => ({
  intimate: deviceSnapshot.value?.pairing?.paired.filter(device => device.relationship === 'Intimate').length ?? 0,
  connected: deviceSnapshot.value?.pairing?.paired.filter(device => device.relationship === 'Connected').length ?? 0,
}))
const onlineIds = computed(() => new Set(deviceSnapshot.value?.pairing?.online ?? []))
function linkStatus(peer: PairedDevice) {
  const state = deviceSnapshot.value
  if (!onlineIds.value.has(peer.id)) return state?.nearby.some(item => item.id === peer.discoveryId)
    ? (zh.value ? '可发现 · 待验证' : 'Discovered') : t('devices.presence.offline')
  const incoming = state?.pairing?.inbound?.includes(peer.id)
  const outgoing = state?.pairing?.outbound?.includes(peer.id)
  if (incoming && outgoing) return zh.value ? '双向在线' : 'Online · Both ways'
  if (incoming || outgoing) return zh.value ? (incoming ? '已验证入站' : '已验证出站') : (incoming ? 'Inbound verified' : 'Outbound verified')
  return t('devices.presence.online')
}
const nearbyDevices = computed(() => deviceSnapshot.value?.nearby.filter(device => !deviceSnapshot.value?.pairing?.paired.some(paired => paired.discoveryId === device.id)) ?? [])
function batteryFor(peerId: string) {
  const battery = deviceSnapshot.value?.pairing?.batteries?.find(value => value.peerId === peerId)
  return battery && Date.now() - battery.receivedAtMs < 130_000 ? battery : null
}
function applySnapshot(snapshot: DeviceSnapshot) {
  if (!commandConsentBusy.value) commandConsent.value = snapshot.commandConsent === true
  const previous = deviceSnapshot.value?.pairing?.paired ?? []
  if (deviceSnapshot.value && snapshot.pairing?.paired.some(device => device.relationship === 'Connected' && !previous.some(known => known.id === device.id))) {
    selectedGroup.value = 'connected'
    if (pairedScroll.value) pairedScroll.value.scrollTop = 0
  }
  deviceSnapshot.value = snapshot
  if (!snapshot.pairing?.error && !actionError.value) dismissedError.value = null
}
function closeDialog() {
  if (dialogKind.value === 'pair' && currentPair.value && !currentPair.value.localApproved) {
    const sessionId = currentPair.value.sessionId
    rejectedSessions.value.push(sessionId)
    void deviceAction('decide_device_pairing', { sessionId, approve: false }, sessionId)
  } else if (dialogKind.value === 'action' && currentAction.value && !currentAction.value.localApproved) {
    const sessionId = currentAction.value.sessionId
    rejectedSessions.value.push(sessionId)
    void deviceAction('decide_device_action', { sessionId, approve: false }, sessionId)
  } else if (dialogKind.value === 'notice' && currentNotice.value) {
    const id = currentNotice.value.id
    seenNotices.value.push(id)
    // Consume in the process-owned inbox, not a page-scoped cache.
    void invoke('acknowledge_device_notice', { noticeId: id }).catch(() => {
      seenNotices.value = seenNotices.value.filter(value => value !== id)
    })
  } else if (dialogKind.value === 'error') {
    dismissedError.value = currentError.value
    actionError.value = null
  }
}
async function deviceAction(command: string, args: Record<string, unknown>, key: string) {
  if (actionBusy.value) return
  actionBusy.value = key
  actionError.value = null
  const generation = ++refreshGeneration
  try {
    const snapshot = await invoke<DeviceSnapshot>(command, args)
    if (generation === refreshGeneration) applySnapshot(snapshot)
  } catch (error) {
    if (generation === refreshGeneration) {
      actionError.value = typeof error === 'object' && error !== null && 'message' in error && typeof error.message === 'string'
        ? error.message : t('devices.pairing.failed')
    }
  } finally {
    actionBusy.value = null
  }
}
async function refreshDevices() {
  if (remarkBusy.value || actionBusy.value || discoveryBusy.value) return
  const generation = ++refreshGeneration
  try {
    const snapshot = await invoke<DeviceSnapshot>('get_devices_snapshot')
    if (generation === refreshGeneration) applySnapshot(snapshot)
  } catch {
    if (generation === refreshGeneration) deviceSnapshot.value = { enabled: false, error: t('devices.local.error'), nearby: [] }
  }
}
async function toggleDiscovery() {
  if (discoveryBusy.value) return
  discoveryBusy.value = true
  const generation = ++refreshGeneration
  try {
    const snapshot = await invoke<DeviceSnapshot>('set_devices_discovery_enabled', { enabled: !deviceSnapshot.value?.enabled })
    if (generation === refreshGeneration) applySnapshot(snapshot)
  } catch {
    if (generation === refreshGeneration) deviceSnapshot.value = { enabled: false, error: t('devices.local.error'), nearby: [] }
  } finally {
    discoveryBusy.value = false
  }
}
onMounted(() => {
  if (!TauriTransport.isAvailable()) return
  void refreshDevices()
  refreshTimer = setInterval(() => void refreshDevices(), 2500)
})
onUnmounted(() => {
  refreshGeneration++
  if (refreshTimer) clearInterval(refreshTimer)
})
function selectGroup(group: DeviceGroup) {
  if (selectedGroup.value === group) return
  selectedGroup.value = group
  if (pairedScroll.value) pairedScroll.value.scrollTop = 0
}
function onTabKeydown(event: KeyboardEvent, group: DeviceGroup) {
  const step = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0
  if (!step && event.key !== 'Home' && event.key !== 'End') return
  event.preventDefault()
  const index = event.key === 'Home' ? 0 : event.key === 'End' ? groups.length - 1 : (groups.indexOf(group) + step + groups.length) % groups.length
  selectGroup(groups[index])
  void nextTick(() => document.getElementById(`device-tab-${selectedGroup.value}`)?.focus())
}
function openTransfer(device: PairedDevice) {
  window.dispatchEvent(new CustomEvent('qing:open-device-transfer', { detail: { id: device.id, name: displayDeviceName(device) } }))
}
function displayDeviceName(device: PairedDevice) {
  return device.remark ? `${device.remark}(${device.name})` : device.name
}
function editRemark(device: PairedDevice) {
  if (actionBusy.value || dialogKind.value) return
  remarkDevice.value = device
  remarkDraft.value = device.remark ?? ''
  remarkError.value = null
}
function closeRemark() {
  if (!remarkBusy.value) remarkDevice.value = null
}
async function saveRemark() {
  if (!remarkDevice.value || remarkBusy.value) return
  const remark = remarkDraft.value.trim()
  if (Array.from(remark).length > 80 || /[\u0000-\u001f\u007f-\u009f]/.test(remark)) {
    remarkError.value = t('devices.remark.invalid')
    return
  }
  remarkBusy.value = true
  remarkError.value = null
  const generation = ++refreshGeneration
  try {
    const snapshot = await invoke<DeviceSnapshot>('set_device_remark', { peerId: remarkDevice.value.id, remark })
    if (generation === refreshGeneration) {
      applySnapshot(snapshot)
      remarkDevice.value = null
    }
  } catch {
    if (generation === refreshGeneration) remarkError.value = t('devices.remark.failed')
  } finally {
    remarkBusy.value = false
  }
}
</script>

<template>
  <QPage class="devices-page">
    <div class="devices-workspace">
      <header class="wpf-page-header devices-heading">
        <div><h1>{{ t('devices.page.title') }}</h1><p>{{ t('devices.page.description') }}</p></div>
        <QButton @click="receiveSettingsOpen = true"><QIcon name="folder" :size="16" /> {{ t('devices.transfer.receiveSettings') }}</QButton>
      </header>

      <label v-if="TauriTransport.isAvailable()" class="devices-command-consent">
        <input type="checkbox" :checked="commandConsent" :disabled="commandConsentBusy" @change="updateCommandConsent(($event.target as HTMLInputElement).checked)" />
        {{ zh ? '允许亲密设备发起局域网查询' : 'Allow LAN queries from close devices' }}
      </label>

      <section class="devices-local" :aria-label="deviceName || t('devices.local.nameUnavailable')">
        <div class="devices-local-main">
          <div class="devices-local-mark"><QIcon name="desktopDevice" :size="26" /></div>
          <div class="devices-local-content">
            <h2 :data-selectable="deviceName ? '' : undefined">{{ deviceName || t('devices.local.nameUnavailable') }}</h2>
            <div class="devices-local-meta">
              <span class="devices-platform">{{ t('devices.local.platform') }}</span>
              <span class="devices-local-state" role="status"><span class="devices-state-dot" :class="{ online: deviceSnapshot?.enabled }" />{{ localStatus }}</span>
            </div>
          </div>
        </div>
        <div v-if="deviceSnapshot" class="devices-discovery">
          <span>{{ t('devices.local.discovery') }}</span>
          <button class="q-switch devices-discovery-button" type="button" role="switch" :aria-checked="deviceSnapshot.enabled" :aria-label="t(deviceSnapshot.enabled ? 'devices.local.disableDiscovery' : 'devices.local.enableDiscovery')" :disabled="discoveryBusy" @click="toggleDiscovery"><span /></button>
        </div>
        <p v-if="deviceSnapshot?.error" class="devices-error" role="alert">{{ deviceSnapshot.error }}</p>
      </section>

      <div class="devices-upper">
        <section class="devices-paired" :aria-label="t('devices.list.pairedTitle')">
          <header class="devices-panel-heading">
            <h2>{{ t('devices.list.pairedTitle') }}</h2>
            <div class="devices-tabs" role="tablist" :aria-label="t('devices.list.pairedTitle')">
              <button
                v-for="group in groups"
                :key="group"
                type="button"
                role="tab"
                :id="`device-tab-${group}`"
                :aria-selected="selectedGroup === group"
                aria-controls="device-group-panel"
                :tabindex="selectedGroup === group ? 0 : -1"
                :class="{ active: selectedGroup === group }"
                @click="selectGroup(group)"
                @keydown="onTabKeydown($event, group)"
              >{{ t(`devices.list.${group}`) }} ({{ groupCounts[group] }})</button>
            </div>
          </header>
          <div ref="pairedScroll" class="devices-paired-scroll" @scroll="dismissPeerMenu">
            <Transition name="devices-swap" mode="out-in">
              <div
                :key="selectedGroup"
                id="device-group-panel"
                :class="pairedDevices.length ? 'devices-paired-list' : 'devices-empty devices-empty-compact'"
                role="tabpanel"
                :aria-labelledby="`device-tab-${selectedGroup}`"
              >
                <template v-if="pairedDevices.length">
                  <div v-for="device in pairedDevices" :key="device.id" class="devices-paired-item">
                    <span class="devices-nearby-icon" :data-platform="device.platform"><QIcon :name="device.platform === 'android' ? 'phoneDevice' : 'desktopDevice'" :size="20" /></span>
                    <div class="devices-nearby-details">
                      <div class="devices-peer-name">
                        <strong :title="displayDeviceName(device)">{{ displayDeviceName(device) }}</strong>
                        <button class="devices-remark-action" type="button" :title="t('devices.remark.title')" :aria-label="t('devices.remark.edit', { name: displayDeviceName(device) })" :disabled="Boolean(actionBusy || dialogKind)" @click="editRemark(device)"><QIcon name="edit" :size="15" /></button>
                      </div>
                      <small class="devices-peer-meta"><span>{{ t(device.platform === 'android' ? 'devices.list.android' : 'devices.list.windows') }}</span><span class="devices-presence" :class="{ online: onlineIds.has(device.id) }" :title="t('devices.presence.hint')"><i aria-hidden="true" />{{ linkStatus(device) }}</span><span v-if="batteryFor(device.id)">{{ t('devices.battery.status', { percent: batteryFor(device.id)?.percent ?? 0, charging: batteryFor(device.id)?.charging ? t('devices.battery.charging') : '' }) }}</span></small>
                    </div>
                    <div class="devices-peer-actions">
                      <button v-if="device.platform === 'android' && device.relationship === 'Intimate' && TauriTransport.isAvailable()" class="devices-small-action devices-transfer-action" type="button" :disabled="remoteBusy || !onlineIds.has(device.id)" :title="zh ? '远程控制' : 'Remote control'" :aria-label="zh ? '远程控制' : 'Remote control'" @click="remoteMessage = ''; remotePeer = device"><QIcon name="desktopDevice" :size="16" /><span>{{ zh ? '远控' : 'Control' }}</span></button>
                      <button class="devices-small-action devices-transfer-action" type="button" :disabled="!onlineIds.has(device.id)" :title="t('devices.transfer.action')" :aria-label="t('devices.transfer.action')" @click="openTransfer(device)"><QIcon name="folder" :size="16" /><span>{{ zh ? '传文件' : 'Send files' }}</span></button>
                      <button class="devices-small-action devices-more" type="button" :title="zh ? '更多操作' : 'More actions'" :aria-label="(zh ? '更多操作：' : 'More actions: ') + displayDeviceName(device)" :popovertarget="'peer-menu-' + device.id">
                        <svg width="18" height="18" viewBox="0 0 18 18" fill="currentColor" aria-hidden="true"><circle v-for="x in [3,9,15]" :key="x" :cx="x" cy="9" r="1.5" /></svg>
                      </button>
                      <div :id="'peer-menu-' + device.id" popover="auto" class="devices-peer-menu" @click="dismissPeerMenu" @toggle="syncPeerMenu">
                        <button v-if="device.platform === 'android' && device.relationship === 'Intimate' && TauriTransport.isAvailable()" type="button" class="devices-small-action" @click="filterPeer = device">{{ zh ? '通知过滤' : 'Notification filters' }}</button>
                        <button v-if="device.relationship === 'Intimate' && TauriTransport.isAvailable()" class="devices-small-action" type="button" :disabled="!onlineIds.has(device.id)" @click="commandPeer = device">{{ device.platform === 'android' ? (zh ? 'ADB 调试' : 'ADB console') : (zh ? '指令' : 'Commands') }}</button>
                        <button v-if="device.platform === 'android' && device.relationship === 'Intimate' && TauriTransport.isAvailable()" class="devices-small-action" :aria-pressed="!!device.autoDesktop" :disabled="!!actionBusy" title="允许这台手机控制本电脑" @click="desktopPeer = device">{{ zh ? '允许控制本电脑' : 'Control this PC' }}<span>{{ device.autoDesktop ? (zh ? '自动允许' : 'Auto') : (zh ? '每次询问' : 'Ask') }}</span></button>
                        <button v-if="device.relationship === 'Intimate' && TauriTransport.isAvailable()" class="devices-small-action" type="button" :aria-pressed="device.clipboardRelay !== false" :disabled="!!actionBusy"
                          :title="zh ? '双向同步新复制的文本和链接，替换系统剪贴板，接收后保留两分钟。' : 'Share new text and links both ways. Replaces the clipboard for up to two minutes.'"
                          @click="deviceAction('set_clipboard_relay', {peerId: device.id, enabled: device.clipboardRelay === false}, device.id)">
                          {{ zh ? '剪贴板互传' : 'Clipboard relay' }}<span>{{ device.clipboardRelay !== false ? (zh ? '已开启' : 'On') : (zh ? '已关闭' : 'Off') }}</span>
                        </button>
                        <button class="devices-small-action devices-relationship-action" type="button" :disabled="Boolean(actionBusy)" @click="deviceAction('set_device_relationship', { peerId: device.id, intimate: selectedGroup !== 'intimate' }, device.id)">
                          {{ t(selectedGroup === 'intimate' ? 'devices.pairing.demote' : 'devices.pairing.promote') }}
                        </button>
                        <button class="devices-small-action devices-revoke" type="button" :disabled="Boolean(actionBusy)" @click="deviceAction('revoke_device_pairing', { peerId: device.id }, device.id)">{{ t('devices.pairing.revoke') }}</button>
                      </div>
                    </div>
                  </div>
                </template>
                <template v-else>
                  <div class="devices-empty-icon"><QIcon name="devices" :size="22" /></div>
                  <p>{{ emptyTitle }}</p>
                </template>
              </div>
            </Transition>
          </div>
        </section>

        <section class="devices-nearby" aria-labelledby="nearby-devices-title">
          <header class="devices-panel-heading devices-nearby-heading">
            <h2 id="nearby-devices-title">{{ t('devices.list.stranger') }}</h2>
            <span>{{ t('devices.list.unverifiedHint') }}</span>
          </header>
          <div class="devices-nearby-scroll">
            <p v-if="deviceSnapshot?.pairing?.revocations?.length" class="devices-pair-error" role="status">{{ t('devices.action.pendingOffline', { count: deviceSnapshot.pairing.revocations.length }) }}</p>
            <ul v-if="nearbyDevices.length" class="devices-nearby-list">
              <li v-for="device in nearbyDevices" :key="device.id" class="devices-nearby-item">
                <span class="devices-nearby-icon" :data-platform="device.platform"><QIcon :name="device.platform === 'android' ? 'phoneDevice' : 'desktopDevice'" :size="20" /></span>
                <span class="devices-nearby-details"><strong>{{ device.name }}</strong><small><span>{{ t(device.platform === 'android' ? 'devices.list.android' : 'devices.list.windows') }}</span><span class="devices-unverified">{{ t('devices.list.unverified') }}</span></small></span>
                <button v-if="!deviceSnapshot?.pairing?.error" type="button" class="devices-small-action is-strong" :disabled="Boolean(actionBusy)" @click="deviceAction('request_device_pairing', { deviceId: device.id }, device.id)">{{ t('devices.pairing.request') }}</button>
              </li>
            </ul>
            <div v-else-if="!deviceSnapshot?.pairing?.pending.length" class="devices-empty">
              <div class="devices-empty-icon" :class="{ 'is-searching': deviceSnapshot?.enabled }"><QIcon name="devices" :size="24" /></div>
              <p>{{ t(deviceSnapshot?.enabled ? 'devices.list.searching' : 'devices.list.strangerEmpty') }}</p>
              <QButton v-if="deviceSnapshot && !deviceSnapshot.enabled" class="devices-enable-discovery" variant="primary" :disabled="discoveryBusy" @click="toggleDiscovery">{{ t('devices.local.enableDiscovery') }}</QButton>
            </div>
          </div>
        </section>
      </div>
    </div>
  </QPage>
  <DeviceReceiveSettings v-if="receiveSettingsOpen" @close="receiveSettingsOpen = false" />
  <NotificationFilters v-if="filterPeer" :peer-id="filterPeer.id" :name="displayDeviceName(filterPeer)" :zh="zh" @close="filterPeer = null" />
  <QModal v-if="desktopPeer" :open="true" :title="desktopPeer.autoDesktop ? '撤销远控自动授权？' : '自动授权控制本电脑？'" @close="desktopPeer = null">
    <strong>{{ displayDeviceName(desktopPeer) }}</strong>
    <p v-if="desktopPeer.autoDesktop">撤销后，当前自动授权的会话将结束。下次连接需要你重新确认。</p>
    <p v-else>电脑解锁且允许局域网查询时，这台手机可以直接查看主屏并操作键鼠，不再逐次询问。仅对你信任的手机开启。降级或解除配对会清除授权。</p>
    <small v-if="!commandConsent && !desktopPeer.autoDesktop">当前未开启「允许亲密设备发起局域网查询」，开启后才生效。</small>
    <template #actions>
      <QButton @click="desktopPeer = null">取消</QButton>
      <QButton :variant="desktopPeer.autoDesktop ? 'danger' : 'primary'" @click="toggleDesktop">{{ desktopPeer.autoDesktop ? '撤销授权' : '允许这台手机' }}</QButton>
    </template>
  </QModal>
  <QModal v-if="remotePeer" :open="true" title="远程控制" @close="closeRemote">
    <div class="remote-route" :class="{ live: remoteBusy }">
      <QIcon name="desktopDevice" :size="28" /><span></span><QIcon name="phoneDevice" :size="28" />
      <strong>{{ displayDeviceName(remotePeer) }}</strong>
    </div>
    <small>连接后在投屏窗口顶部选择「分辨率上限」和「目标帧率」。切换时画面会短暂重开，设置按手机自动保存。</small>
    <label><input type="checkbox" v-model="shareClipboard" :disabled="remoteBusy" /> 本次双向同步文本剪贴板</label>
    <label><input type="checkbox" v-model="directInput" :disabled="remoteBusy" /> Qing Input · 直接输入</label>
    <small>{{ shareClipboard ? '已允许双向剪贴板同步。' : '不自动同步剪贴板。' }}{{ directInput ? '请先在手机设备页启用 Qing Input。打字和 Ctrl+V 直接写入当前输入框，不经手机剪贴板。' : '兼容模式：中文和 Ctrl+V 会替换手机剪贴板内容。' }}</small>
    <p role="status">{{ remoteMessage || (remoteBusy ? '正在建立安全会话…' : '自动连接已授权的手机。请在手机工具箱开启局域网指令并保持前台，首次连接可扫码配对。') }}</p>
    <form v-if="remoteStatus.qr" class="remote-port" @submit.prevent="sendPair('connect:' + connectPort)">
      <label>已配对 · 无线调试首页「IP 地址和端口」冒号后的数字
        <input v-model.trim="connectPort" inputmode="numeric" maxlength="5" placeholder="连接端口" />
      </label>
      <QButton type="submit" :disabled="!/^\d{4,5}$/.test(connectPort) || +connectPort < 1024 || +connectPort > 65535 || +connectPort === 5555">直接连接</QButton>
    </form>
    <QButton v-if="remoteStatus.qr && !showPair" @click="showPair = true">首次配对或重新配对</QButton>
    <form v-if="remoteStatus.qr && showPair" class="remote-pair" @submit.prevent="sendPair(pairCode)">
      <QrcodeVue :value="remoteStatus.qr" :size="168" :margin="4" render-as="svg" />
      <div><strong>使用六位配对码</strong>
        <input v-model="pairCode" aria-label="六位配对码" type="password" inputmode="numeric" autocomplete="off" maxlength="6" placeholder="••••••" />
        <QButton type="submit" :disabled="!/^\d{6}$/.test(pairCode)">配对并连接</QButton>
      </div>
    </form>
    <template #actions>
      <QButton @click="closeRemote">{{ remoteLive ? '收起' : '取消' }}</QButton>
      <QButton v-if="remoteLive" variant="danger" @click="sendPair('')">结束控制</QButton>
      <QButton v-else variant="primary" :disabled="remoteBusy" @click="startRemote">{{ remoteBusy ? '连接中…' : '连接并控制' }}</QButton>
    </template>
  </QModal>
  <DeviceCommandDialog v-if="commandPeer" :peer-id="commandPeer.id" :name="displayDeviceName(commandPeer)" :platform="commandPeer.platform" @close="commandPeer = null" />
  <QModal :open="dialogKind === 'remark'" :title="t('devices.remark.title')" :busy="remarkBusy" :close-label="t('devices.transfer.close')" @close="closeRemark">
    <QModalInput v-model="remarkDraft" :label="t('devices.remark.label')" :placeholder="remarkDevice?.name" :disabled="remarkBusy" @keydown.enter.prevent="saveRemark" />
    <QModalLabel v-if="remarkError" class="devices-remark-error" role="alert">{{ remarkError }}</QModalLabel>
    <template #actions><QButton variant="primary" :disabled="remarkBusy" @click="saveRemark">{{ t('devices.remark.confirm') }}</QButton></template>
  </QModal>
  <QModal :open="dialogKind === 'pair'" :title="currentPair ? t(currentPair.incoming ? 'devices.pairing.incoming' : 'devices.pairing.outgoing') : ''" :busy="Boolean(currentPair?.localApproved || actionBusy)" :close-label="t('devices.pairing.reject')" @close="closeDialog">
    <QModalLabel>{{ currentPair?.name }}</QModalLabel>
    <QModalLabel>{{ t('devices.pairing.compare') }}</QModalLabel>
    <div v-if="currentPair" class="devices-pair-code" :aria-label="t('devices.pairing.code')">{{ currentPair.code.slice(0, 4) }} {{ currentPair.code.slice(4) }}</div>
    <template #actions>
      <span v-if="currentPair?.localApproved" class="devices-modal-waiting">{{ t('devices.pairing.waiting') }}</span>
      <template v-else-if="currentPair">
        <QButton :disabled="Boolean(actionBusy)" @click="closeDialog">{{ t('devices.pairing.reject') }}</QButton>
        <QButton variant="primary" :disabled="Boolean(actionBusy)" @click="deviceAction('decide_device_pairing', { sessionId: currentPair.sessionId, approve: true }, currentPair.sessionId)">{{ t('devices.pairing.confirm') }}</QButton>
      </template>
    </template>
  </QModal>
  <QModal :open="dialogKind === 'action'" :title="currentAction ? t(`devices.action.request.${currentAction.action}`) : ''" :busy="Boolean(currentAction?.localApproved || actionBusy)" :close-label="t('devices.pairing.reject')" @close="closeDialog">
    <QModalLabel>{{ currentAction?.name }}</QModalLabel>
    <QModalLabel>{{ t('devices.action.confirmHint') }}</QModalLabel>
    <template #actions>
      <span v-if="currentAction?.localApproved" class="devices-modal-waiting">{{ t('devices.pairing.waiting') }}</span>
      <template v-else-if="currentAction">
        <QButton :disabled="Boolean(actionBusy)" @click="closeDialog">{{ t('devices.pairing.reject') }}</QButton>
        <QButton variant="primary" :disabled="Boolean(actionBusy)" @click="deviceAction('decide_device_action', { sessionId: currentAction.sessionId, approve: true }, currentAction.sessionId)">{{ t('devices.action.approve') }}</QButton>
      </template>
    </template>
  </QModal>
  <QModal :open="dialogKind === 'notice'" :title="t('devices.action.noticeTitle')" :close-label="t('devices.action.acknowledge')" @close="closeDialog">
    <QModalLabel v-if="currentNotice">{{ t(`devices.action.done.${currentNotice.action}`, { name: currentNotice.peerName }) }}</QModalLabel>
    <template #actions><QButton variant="primary" @click="closeDialog">{{ t('devices.action.acknowledge') }}</QButton></template>
  </QModal>
  <QModal :open="dialogKind === 'error'" :title="t('devices.action.errorTitle')" :close-label="t('devices.action.acknowledge')" @close="closeDialog">
    <QModalLabel>{{ currentError }}</QModalLabel>
    <template #actions><QButton variant="primary" @click="closeDialog">{{ t('devices.action.acknowledge') }}</QButton></template>
  </QModal>
</template>

<style scoped>
.remote-port { display:flex; align-items:end; gap:10px; font-size:12px }
.remote-port label { flex:1; display:grid; gap:6px }
.remote-port input { width:100%; min-width:0; box-sizing:border-box; padding:9px; font:inherit; color:inherit; background:var(--q-surface-soft); border:1px solid var(--q-brand); border-radius:10px }
.devices-small-action[aria-pressed=true] { color:var(--q-success); background:color-mix(in srgb,var(--q-success) 10%,transparent) }
.remote-pair { display:flex; align-items:center; justify-content:space-around; gap:12px; flex-wrap:wrap }
.remote-pair svg { border-radius:12px }
.remote-pair div { display:grid; gap:12px; width:150px }
.remote-pair input { width:100%; box-sizing:border-box; text-align:center; letter-spacing:5px; color:inherit; padding:10px; background:var(--q-surface-soft); border:1px solid var(--q-primary); border-radius:10px }
.remote-route { display:flex; align-items:center; gap:10px; }
.remote-route { padding:20px; background:var(--q-surface-soft); border-radius:18px; color:var(--q-primary); overflow-wrap:anywhere }
.remote-route span { flex:0 0 48px; height:2px; background:repeating-linear-gradient(90deg,currentColor 0 5px,transparent 5px 10px) }
.remote-route.live span { animation:remote-link 1s linear infinite }
@keyframes remote-link { to { background-position:20px 0 } }
.devices-command-consent { display: flex; align-items: center; gap: 8px; color: var(--q-text-2); font-size: 13px; }
.devices-command-consent input { accent-color: var(--q-brand); }
.devices-workspace { display: flex; flex-direction: column; min-height: 100%; }
.devices-heading .q-button { gap: 7px; }
.devices-local, .devices-paired, .devices-nearby { border: 1px solid var(--q-hairline); border-radius: 18px; background: var(--q-card, var(--q-surface)); box-shadow: var(--q-lift); }

/* This computer: one quiet strip with the switch that matters. */
.devices-local { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 14px 24px; margin-bottom: 16px; padding: 18px 22px; }
.devices-local-main { display: flex; align-items: center; gap: 16px; min-width: 0; }
.devices-local-mark { flex: none; display: grid; place-items: center; width: 52px; height: 52px; border-radius: 15px; background: linear-gradient(150deg, var(--q-brand-soft), color-mix(in srgb, var(--q-brand) 18%, var(--q-brand-soft))); color: var(--q-brand); }
.devices-local-content { min-width: 0; }
.devices-local h2 { margin: 0; overflow: hidden; font-size: 18px; font-weight: 700; letter-spacing: -.02em; text-overflow: ellipsis; white-space: nowrap; }
.devices-local-meta { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 12px; margin-top: 5px; color: var(--q-text-2); font-size: 12.5px; }
.devices-local-state { display: inline-flex; align-items: center; gap: 7px; }
.devices-state-dot { flex: none; width: 7px; height: 7px; border-radius: 50%; background: var(--q-text-3); }
.devices-state-dot.online { background: var(--q-success); box-shadow: 0 0 0 3px color-mix(in srgb, var(--q-success) 18%, transparent); animation: devices-live 2.4s ease-in-out infinite; }
.devices-discovery { display: inline-flex; align-items: center; gap: 12px; color: var(--q-text); font-size: 13px; font-weight: 600; }
.devices-discovery .q-switch { margin: 0; }
.devices-error { flex-basis: 100%; margin: 0; color: var(--q-danger); font-size: 12px; overflow-wrap: anywhere; }

.devices-upper { flex: 1; display: grid; grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr); gap: 16px; min-height: 360px; }
.devices-paired, .devices-nearby { display: flex; flex-direction: column; min-width: 0; min-height: 0; overflow: hidden; container-type: inline-size; }
.devices-panel-heading { flex: none; display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px 14px; padding: 16px 18px 12px; border-bottom: 1px solid var(--q-hairline); }
.devices-panel-heading h2 { margin: 0; font-size: 15px; font-weight: 650; letter-spacing: -.01em; }
.devices-nearby-heading span { color: var(--q-text-3); font-size: 12px; }
.devices-tabs { display: inline-flex; gap: 2px; padding: 3px; border-radius: 10px; background: color-mix(in srgb, var(--q-text) 5%, transparent); }
.devices-tabs button { height: 28px; padding: 0 11px; border: 0; border-radius: 7px; background: transparent; color: var(--q-text-2); font-size: 12.5px; font-weight: 600; cursor: pointer; transition: background 150ms ease, color 150ms ease, box-shadow 150ms ease; }
.devices-tabs button:hover { color: var(--q-text); }
.devices-tabs button.active { background: var(--q-card, var(--q-surface)); color: var(--q-text); box-shadow: 0 1px 2px rgba(16, 24, 40, .1); }
.devices-paired-scroll, .devices-nearby-scroll { min-height: 0; flex: 1; overflow-y: auto; overscroll-behavior: contain; scrollbar-width: thin; }
.devices-paired-list, .devices-nearby-list { list-style: none; margin: 0; padding: 6px 10px 10px; }
.devices-paired-item, .devices-nearby-item { display: grid; grid-template-columns: 38px minmax(0, 1fr) auto; align-items: center; gap: 12px; min-height: 64px; padding: 10px 8px; border-radius: 12px; transition: background 140ms ease; animation: devices-enter 240ms both; }
.devices-paired-item:hover, .devices-nearby-item:hover { background: color-mix(in srgb, var(--q-text) 4%, transparent); }
.devices-peer-name { display: flex; align-items: center; min-width: 0; gap: 4px; }
.devices-peer-name strong, .devices-nearby-details strong { overflow: hidden; font-size: 14px; font-weight: 650; text-overflow: ellipsis; white-space: nowrap; }
.devices-remark-action { display: inline-grid; place-items: center; flex: none; width: 26px; height: 26px; padding: 0; border: 0; border-radius: 7px; background: transparent; color: var(--q-text-3); opacity: 0; cursor: pointer; transition: opacity 140ms ease, background 140ms ease, color 140ms ease; }
.devices-paired-item:hover .devices-remark-action, .devices-remark-action:focus-visible { opacity: 1; }
.devices-remark-action:hover { background: var(--q-brand-soft); color: var(--q-brand); }
.devices-remark-action:disabled { opacity: .35; cursor: default; }
.devices-remark-error { color: var(--q-danger); }
.devices-peer-actions { display: flex; align-items: center; justify-content: flex-end; gap: 6px; }
.devices-paired-item { padding-block: 13px; }
.devices-paired-item + .devices-paired-item { box-shadow: 0 -1px var(--q-hairline); }
.devices-peer-actions > button { display: inline-flex; align-items: center; justify-content: center; gap: 6px; width: auto; padding: 0 10px; height: 32px; border: 0; background: var(--q-brand-soft); }
.devices-peer-actions > .devices-more { width: 32px; padding: 0; color: var(--q-text-2); background: transparent; }
.devices-peer-actions > button:is(:hover:not(:disabled),[aria-expanded=true]) { background: color-mix(in srgb,var(--q-brand) 16%,var(--q-surface)); }
.devices-peer-menu { position: fixed; inset: auto; margin: 0; padding: 5px; width: 218px; max-height: calc(100vh - 16px); overflow-y: auto; background: var(--q-surface); color: var(--q-text); border: 1px solid var(--q-hairline); border-radius: 13px; box-shadow: 0 8px 26px #1027481c; }
.devices-peer-menu .devices-small-action { display: flex; justify-content: space-between; align-items: center; width: 100%; height: 36px; background: transparent; border: 0; color: var(--q-text); font-weight: 500; font-size: 13px; }
.devices-peer-menu button:hover:not(:disabled) { background: var(--q-brand-soft); }
.devices-peer-menu button span { font-size: 11px; color: var(--q-text-2); }
.devices-peer-menu button[aria-pressed=true] span { color: var(--q-success); }
.devices-peer-menu button.devices-small-action[aria-pressed=true]:not(:hover) { background: transparent; color: var(--q-text); }
.devices-peer-menu .devices-revoke { color: var(--q-danger); margin-top: 5px; }
.devices-peer-menu .devices-revoke:hover:not(:disabled) { background: color-mix(in srgb,var(--q-danger) 8%,transparent); color: var(--q-danger); }
.devices-peer-meta, .devices-nearby-details small { display: flex; align-items: center; flex-wrap: wrap; gap: 4px 10px; color: var(--q-text-2); font-size: 12px; }
.devices-nearby-details { display: flex; flex-direction: column; min-width: 0; gap: 3px; }
.devices-presence { display: inline-flex; align-items: center; gap: 5px; white-space: nowrap; color: var(--q-text-3); }
.devices-presence i { width: 6px; height: 6px; border-radius: 50%; background: currentColor; }
.devices-presence.online { color: var(--q-success); }
.devices-unverified { color: var(--q-text-3); }
.devices-nearby-icon { display: grid; place-items: center; width: 38px; height: 38px; border-radius: 11px; background: var(--q-brand-soft); color: var(--q-brand); }
.devices-nearby-icon[data-platform='android'] { background: color-mix(in srgb, var(--q-success) 13%, var(--q-surface)); color: var(--q-success); }
.devices-small-action { flex: none; height: 30px; padding: 0 11px; border: 1px solid var(--q-hairline); border-radius: 9px; background: var(--q-card, var(--q-surface)); color: var(--q-text-2); font: inherit; font-size: 12px; font-weight: 600; cursor: pointer; transition: border-color 140ms ease, color 140ms ease, background 140ms ease; }
.devices-small-action:hover:not(:disabled) { border-color: color-mix(in srgb, var(--q-brand) 40%, var(--q-border)); color: var(--q-brand); }
.devices-small-action.is-strong { border-color: transparent; background: var(--q-brand-soft); color: var(--q-brand); }
.devices-small-action:disabled { opacity: .45; cursor: default; }
.devices-transfer-action { display: inline-grid; place-items: center; width: 30px; padding: 0; color: var(--q-brand); }
.devices-revoke:hover:not(:disabled) { border-color: color-mix(in srgb, var(--q-danger) 40%, var(--q-border)); color: var(--q-danger); }
.devices-pair-code { font-variant-numeric: tabular-nums; letter-spacing: .14em; font-size: 27px; font-weight: 750; }
.devices-modal-waiting { color: var(--q-text-2); font-size: 13px; }
.devices-pair-error { margin: 10px 16px 0; color: var(--q-danger); font-size: 12px; }
.devices-empty { display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 12px; height: 100%; min-height: 200px; padding: 24px; text-align: center; }
.devices-empty-compact { min-height: 160px; }
.devices-empty-icon { position: relative; display: grid; place-items: center; width: 52px; height: 52px; border-radius: 16px; background: color-mix(in srgb, var(--q-text) 5%, transparent); color: var(--q-text-3); }
.devices-empty-icon.is-searching { color: var(--q-brand); background: var(--q-brand-soft); }
.devices-empty-icon.is-searching::after { content: ''; position: absolute; inset: -6px; border: 1.5px solid color-mix(in srgb, var(--q-brand) 45%, transparent); border-radius: 20px; animation: devices-radar 1.8s ease-out infinite; }
.devices-empty p { max-width: 260px; margin: 0; color: var(--q-text-2); font-size: 13px; line-height: 1.5; }
.devices-swap-enter-active, .devices-swap-leave-active { transition: opacity 130ms ease, transform 130ms ease; }
.devices-swap-enter-from { opacity: 0; transform: translateY(6px); }
.devices-swap-leave-to { opacity: 0; transform: translateY(-4px); }
@keyframes devices-enter { from { opacity: 0; transform: translateY(6px); } to { opacity: 1; transform: none; } }
@keyframes devices-live { 50% { box-shadow: 0 0 0 5px color-mix(in srgb, var(--q-success) 6%, transparent); } }
@keyframes devices-radar { from { opacity: .9; transform: scale(.92); } to { opacity: 0; transform: scale(1.35); } }
@container (max-width: 520px) { .devices-peer-actions > button span { display: none; } .devices-peer-actions > button { width: 32px; padding: 0; } }
@container (max-width: 375px) { .devices-paired-item { grid-template-columns: 38px minmax(0, 1fr); gap: 6px 10px; } .devices-peer-actions { grid-column: 2; justify-content: flex-start; } }
@media (max-width: 900px) { .devices-upper { grid-template-columns: 1fr; } .devices-paired, .devices-nearby { min-height: 280px; } }
@media (prefers-reduced-motion: reduce) { .devices-paired-item, .devices-nearby-item, .devices-state-dot.online, .devices-empty-icon.is-searching::after { animation: none; } .devices-swap-enter-active, .devices-swap-leave-active { transition: none; } }
</style>
