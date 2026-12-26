<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { getCurrentWebviewWindow, type DragDropEvent } from '@tauri-apps/api/webviewWindow'
import type { UnlistenFn } from '@tauri-apps/api/event'
import { open, save } from '@tauri-apps/plugin-dialog'
import QButton from '../design-system/components/QButton.vue'
import QIcon from '../design-system/components/QIcon.vue'
import QModal from '../design-system/components/QModal.vue'
import { useLocalization } from '../localization/localization'
import { matchesDeviceTransferTarget, type DeviceTransferTarget } from './deviceTransferTarget'
import DeviceReceiveSettings from './DeviceReceiveSettings.vue'
import { formatFileSize } from '../presentation/fileSize'

type Device = { id: string; name: string }
type Peer = { serviceName: string; displayName: string; deviceId?: string | null; platform: string; addresses: string[]; online: boolean }
type TransferState = {
  discovery: { running: boolean; peers: Peer[] }
  session: { state: 'Idle' | 'Connecting' | 'WaitingApproval' | 'Connected'; peer: Peer | null }
  incomingConnection: { name: string; platform: string } | null
  incomingFile: { name: string; size: number } | null
  receive: { defaultDirectory: string | null; useDefaultDirectory: boolean; autoAccept: boolean }
  transfer: { name: string; completed: number; total: number; receiving: boolean; phase?: 'WaitingAcceptance' | 'Transferring' } | null
  lastCompleted: string | null
  lastError: string | null
  startedFileId?: string
  outgoingId?: string | null
  outgoingResult?: { id: string; error: string | null } | null
  incomingRequest?: Device | null
}

const props = withDefaults(defineProps<{ device: Device; files?: string[]; incoming?: boolean; suspended?: boolean }>(), { incoming: false, suspended: false })
const emit = defineEmits<{ close: []; incoming: [device: Device] }>()
const { t } = useLocalization()
const target = ref<DeviceTransferTarget | null>(null)
const state = ref<TransferState | null>(null)
const busy = ref(false)
const selecting = ref(false)
const error = ref('')
const queueNotice = ref('')
const settingsOpen = ref(false)
const dragOver = ref(false)
type QueueEntry = { id: number; path: string; name: string; status: 'queued' | 'sending' | 'sent' | 'failed'; error?: string; transferId?: string }
const queue = ref<QueueEntry[]>([])
const current = computed(() => queue.value.find(item => item.status === 'sending'))
const pending = computed(() => queue.value.find(item => item.status === 'queued'))
const queueBusy = computed(() => !!(current.value || pending.value))
const allSent = computed(() => queue.value.length > 0 && queue.value.every(item => item.status === 'sent'))
const received = ref(false)
let fileSequence = 0
let pollTimer: ReturnType<typeof setInterval> | null = null
let unlistenDrop: UnlistenFn | null = null
let pollActive = false
let closed = false
const connectAttempted = ref(false)
let queuedAt = 0
const ownTransfer = computed(() => sessionMatchesTarget() ? state.value?.transfer ?? null : null)
const cancelling = ref(false)
const sending = computed(() => !props.incoming && queueBusy.value)
const closeBlocked = computed(() => busy.value || selecting.value || cancelling.value ||
  !!state.value?.incomingFile || !!ownTransfer.value && (!sending.value || ownTransfer.value.receiving))
const closeLabel = computed(() => t(sending.value ? 'devices.transfer.cancelSend' : 'devices.transfer.close'))
const canChoose = computed(() => !props.incoming && !props.suspended && !selecting.value && !settingsOpen.value && !closed)
const hostError = computed(() => props.incoming && !received.value ? state.value?.lastError : null)

// Only the badge supplies paths up front. A normal picker/drop stays interactive.
let quick = false
watch(() => {
  const transfer = ownTransfer.value
  const item = current.value
  if (!item || !transfer || transfer.receiving) return
  const percent = transfer.phase === 'WaitingAcceptance' ? null
    : Math.min(100, Math.floor(100 * transfer.completed / Math.max(1, transfer.total)))
  return { phase: 'progress', index: queue.value.indexOf(item) + 1, total: queue.value.length, percent }
}, value => {
  if (value && quick && !closed) void invoke('quick_transfer_feedback', value).catch(() => undefined)
})
function feedback(phase: 'sending' | 'success' | 'idle' | 'attention') {
  void invoke('quick_transfer_feedback', { phase }).catch(() => undefined)
}
watch([queueBusy, error, queueNotice, () => props.suspended, closeBlocked, settingsOpen, () => state.value?.incomingFile], () => {
  if (!quick || closed || props.suspended) return
  if (error.value || queueNotice.value || state.value?.incomingFile || (!queueBusy.value && !allSent.value)) {
    quick = false
    feedback('attention')
  } else if (allSent.value && !closeBlocked.value && !selecting.value && !settingsOpen.value) {
    quick = false
    feedback('success')
    // Unmount releases only this peer's idle file session, as on normal navigation.
    emit('close')
  }
})

function message(reason: unknown): string {
  if (reason instanceof Error) return reason.message
  if (reason && typeof reason === 'object' && 'message' in reason) return String(reason.message)
  return String(reason)
}

function sessionMatchesTarget(): boolean {
  const peer = state.value?.session.peer
  if (!peer) return false
  // Incoming offers are already resolved by the host against the saved paired identity.
  if (state.value?.incomingRequest?.id === props.device.id || props.incoming) return true
  return !!target.value && matchesDeviceTransferTarget(peer, target.value)
}

async function call(method: string, payload: Record<string, unknown> = {}): Promise<TransferState> {
  const next = method === 'getState'
    ? await invoke<TransferState>('get_device_transfer_state')
    : await invoke<TransferState>('invoke_device_transfer', {
      peerId: props.device.id, action: { kind: method, ...payload },
    })
  if (!next?.session || !next.discovery) throw new Error(t('devices.transfer.unavailable'))
  if (!closed) state.value = next
  return next
}

function prioritizeIncoming(next: TransferState): boolean {
  const incoming = next.incomingRequest
  if (!incoming) return false
  if (incoming.id !== props.device.id) emit('incoming', incoming)
  return true
}

async function poll() {
  if (pollActive || busy.value || selecting.value || closed || props.suspended) return
  pollActive = true
  try {
    const next = await call('getState')
    if (closed) return
    received.value = props.incoming && !next.incomingFile && !next.transfer && Boolean(next.lastCompleted)
    if (!props.incoming) {
      if (!next.incomingRequest) await resolveTarget()
      await advanceOutgoing(next)
    }
  } catch (reason) { if (!closed) error.value = message(reason) }
  finally { pollActive = false }
}

async function advanceOutgoing(next: TransferState) {
  if (busy.value || closed || props.suspended) return
  const result = next.outgoingResult
  if (current.value?.transferId && next.outgoingId !== current.value.transferId) {
    const item = current.value
    if (result && result.id === item.transferId && result.error === null) item.status = 'sent'
    else failFile(item, (result?.id === item.transferId ? result?.error : null) || t('devices.transfer.unavailable'))
    connectAttempted.value = false
    queuedAt = Date.now()
  }
  if (prioritizeIncoming(next) || !pending.value || !target.value) return
  if (next.session.peer && next.session.state !== 'Idle' && !sessionMatchesTarget()) {
    failPending(t('devices.transfer.otherSession'))
    return
  }
  if (next.incomingFile || next.transfer) return
  if (Date.now() - queuedAt >= 15_000 && next.session.state !== 'Connected') {
    failPending(t('devices.transfer.unavailable'))
    return
  }
  if (next.session.state === 'Idle') {
    if (connectAttempted.value) {
      failPending(next.lastError || t('devices.transfer.unavailable'))
      return
    }
    const peer = next.discovery.peers.find(item => target.value && matchesDeviceTransferTarget(item, target.value))
    if (peer) {
      connectAttempted.value = true
      if (!await action('connect')) failPending(error.value || t('devices.transfer.unavailable'))
    }
  } else if (next.session.state === 'Connected') {
    const item = pending.value
    item.status = 'sending'
    busy.value = true
    try {
      const started = await call('sendFile', { path: item.path })
      if (!started.startedFileId) throw new Error(t('devices.transfer.unavailable'))
      item.transferId = started.startedFileId
    } catch (reason) { if (!closed) failFile(item, message(reason)) }
    finally { busy.value = false }
  }
}

function failFile(item: QueueEntry, reason: string) {
  item.status = 'failed'
  item.error = reason
}

function failPending(reason: string) {
  for (const item of queue.value) if (item.status === 'queued') failFile(item, reason)
}

async function action(method: string, payload: Record<string, unknown> = {}): Promise<boolean> {
  if (busy.value || closed) return false
  busy.value = true
  error.value = ''
  try { await call(method, payload); return !closed }
  catch (reason) { if (!closed) error.value = message(reason); return false }
  finally { busy.value = false }
}

async function submitFiles(paths: string[], fromBadge = false) {
  if (closed || props.incoming || !paths.length) return
  if (!queueBusy.value) {
    error.value = ''
    if (fromBadge) {
      quick = true
      feedback('sending')
    }
    queue.value = []
    connectAttempted.value = false
    queuedAt = Date.now()
    target.value = null
  }
  const available = 100 - queue.value.filter(item => item.status === 'queued' || item.status === 'sending').length
  const existing = new Set(queue.value.filter(item => item.status === 'queued' || item.status === 'sending').map(item => item.path))
  const additions = [...new Set(paths.filter(Boolean))].filter(path => !existing.has(path))
  if (!additions.length) return
  const finished = queue.value.filter(item => item.status === 'sent' || item.status === 'failed').slice(-100)
  const active = queue.value.filter(item => item.status === 'queued' || item.status === 'sending')
  queue.value = finished.concat(active, additions.slice(0, available).map(path => ({
    id: ++fileSequence, path, name: path.split(/[\\/]/).pop() || path, status: 'queued',
  })))
  queueNotice.value = additions.length > available ? t('devices.transfer.queueLimit') : ''
  if (busy.value || pollActive) return
  await poll()
}

async function resolveTarget() {
  if (target.value || !pending.value) return
  busy.value = true
  try {
    target.value = await invoke<DeviceTransferTarget>('get_device_transfer_target', { peerId: props.device.id })
  } catch (reason) { if (!closed) failPending(message(reason)) }
  finally { busy.value = false }
}

async function chooseFile() {
  if (!canChoose.value || closed) return
  selecting.value = true
  let path: string | string[] | null = null
  try { path = await open({ multiple: true, directory: false, title: t('devices.transfer.chooseFile') }) }
  catch (reason) { if (!closed) error.value = message(reason) }
  finally { selecting.value = false }
  if (!closed && path) await submitFiles(Array.isArray(path) ? path : [path])
}

function nativeDrop(payload: DragDropEvent) {
  if (closed) return
  if (payload.type === 'leave') { dragOver.value = false; return }
  dragOver.value = payload.type !== 'drop' && canChoose.value
  if (payload.type !== 'drop' || !canChoose.value) return
  // Never derive paths from browser file names or arbitrary HTML drag data.
  void submitFiles(payload.paths)
}

async function listenForDrops() {
  try {
    const cleanup = await getCurrentWebviewWindow().onDragDropEvent(event => nativeDrop(event.payload))
    if (closed) cleanup(); else unlistenDrop = cleanup
  } catch { /* The picker is still available when native drop listening is unavailable. */ }
}

async function chooseReceivePath() {
  const offer = state.value?.incomingFile
  if (!offer || busy.value || selecting.value || !sessionMatchesTarget()) return
  try {
    if (state.value?.receive.useDefaultDirectory && state.value.receive.defaultDirectory) {
      await action('acceptIncomingFileDefault'); return
    }
    selecting.value = true
    const destinationPath = await save({ defaultPath: offer.name, title: t('devices.transfer.saveFile') })
    selecting.value = false
    if (typeof destinationPath === 'string' && destinationPath) await action('acceptIncomingFile', { destinationPath })
    else await action('rejectIncomingFile')
  } catch (reason) { error.value = message(reason) }
  finally { selecting.value = false }
}

async function close() {
  if (closed || closeBlocked.value) return
  const cancelQueue = sending.value
  cancelling.value = true
  closed = true
  try {
    if (!props.incoming && sessionMatchesTarget() && (!cancelQueue || current.value || connectAttempted.value)) {
      await invoke('invoke_device_transfer', { peerId: props.device.id, action: { kind: 'disconnect' } })
    }
  } catch (reason) {
    if (cancelQueue) {
      queue.value = queue.value.filter(item => item.status !== 'queued')
      error.value = message(reason)
      closed = false
      cancelling.value = false
      return
    }
  }
  if (pollTimer) clearInterval(pollTimer)
  unlistenDrop?.()
  unlistenDrop = null
  emit('close')
}

watch(() => props.files, paths => { if (paths?.length) void submitFiles(paths, true) })
onMounted(async () => {
  void listenForDrops()
  busy.value = true
  pollTimer = setInterval(() => void poll(), 500)
  if (props.files?.length) void submitFiles(props.files, true)
  try {
    const current = await call('getState')
    if (closed || !props.incoming && prioritizeIncoming(current)) return
  } catch (reason) { if (!closed) error.value = message(reason) }
  finally { busy.value = false }
})
watch(() => props.suspended, suspended => {
  if (suspended) { dragOver.value = false; settingsOpen.value = false }
  else { queuedAt = Date.now(); connectAttempted.value = false; void poll() }
})
onUnmounted(() => {
  if (quick) feedback('idle')
  const cleanup = !closed && !props.incoming && !state.value?.transfer && sessionMatchesTarget()
  closed = true
  unlistenDrop?.()
  if (pollTimer) clearInterval(pollTimer)
  if (cleanup) void invoke('invoke_device_transfer', { peerId: props.device.id, action: { kind: 'disconnect' } }).catch(() => undefined)
})
</script>

<template>
  <QModal :open="!suspended" :title="t('devices.transfer.title', { name: device.name })" :busy="closeBlocked" :backdrop-close="!sending" :close-label="closeLabel" @close="close">
    <p v-if="error" class="transfer-error" role="alert">{{ error }}</p>
    <p v-if="queueNotice" class="transfer-error" role="status">{{ queueNotice }}</p>
    <div v-if="(received || allSent) && !state?.incomingFile && !ownTransfer" class="transfer-success" role="status">
      <QIcon name="statusSuccess" :size="32" /><strong>{{ t('devices.transfer.done') }}</strong>
    </div>
    <template v-else>
      <p v-if="hostError && hostError !== error" class="transfer-error" role="alert">{{ hostError }}</p>
      <div v-if="state?.incomingFile && sessionMatchesTarget()" class="transfer-section">
        <strong>{{ t('devices.transfer.receiveFile', { name: state.incomingFile.name }) }}</strong>
        <span>{{ t('devices.transfer.fileSize', { size: formatFileSize(state.incomingFile.size) }) }}</span>
        <div class="transfer-actions"><QButton variant="primary" :disabled="busy" @click="chooseReceivePath">{{ t('devices.transfer.save') }}</QButton><QButton :disabled="busy" @click="action('rejectIncomingFile')">{{ t('devices.transfer.reject') }}</QButton></div>
      </div>
      <div v-else-if="ownTransfer" class="transfer-progress" role="status">
        <div class="transfer-file-mark"><QIcon name="folder" :size="25" /></div>
        <strong>{{ ownTransfer.name }}</strong>
        <span>{{ t(ownTransfer.phase === 'WaitingAcceptance' ? 'devices.transfer.awaitingReceive' : ownTransfer.receiving ? 'devices.transfer.receiving' : 'devices.transfer.sending') }} · {{ formatFileSize(ownTransfer.completed) }} / {{ formatFileSize(ownTransfer.total) }}</span>
        <progress :aria-label="t('devices.transfer.progress')" :value="ownTransfer.completed" :max="Math.max(1, ownTransfer.total)" />
      </div>
      <div v-else-if="pending" class="transfer-progress is-preparing" role="status">
        <div class="transfer-file-mark"><QIcon name="folder" :size="25" /></div>
        <strong>{{ pending.name }}</strong><span>{{ t('devices.transfer.preparing') }}</span>
      </div>
    </template>
    <section v-if="queue.length" class="transfer-queue" :aria-label="t('devices.transfer.queue')">
      <strong>{{ t('devices.transfer.queue') }}</strong>
      <ol>
        <li v-for="item in queue" :key="item.id">
          <div><span>{{ item.name }}</span><small v-if="item.error">{{ item.error }}</small></div>
          <small :class="item.status">{{ t(`devices.transfer.queueStatus.${item.status}`) }}</small>
          <button v-if="item.status === 'queued'" type="button" :aria-label="t('devices.transfer.removeQueued', { name: item.name })" @click="queue = queue.filter(entry => entry.id !== item.id)">×</button>
        </li>
      </ol>
    </section>
    <button v-if="!incoming" type="button" class="transfer-drop-zone" :class="{ 'is-drag-over': dragOver, compact: !!queue.length }" :disabled="!canChoose" :aria-label="t('devices.transfer.chooseFile')" @click="chooseFile" @dragover.prevent @drop.prevent>
      <span class="transfer-drop-icon"><QIcon name="folder" :size="queue.length ? 20 : 30" /></span>
      <strong>{{ t(dragOver ? 'devices.transfer.dropToSend' : queue.length ? 'devices.transfer.addFiles' : 'devices.transfer.dropFile') }}</strong>
      <span v-if="!queue.length">{{ t('devices.transfer.clickToChoose') }}</span>
    </button>
    <template #actions>
      <QButton v-if="!received" :disabled="busy || selecting" @click="settingsOpen = true">{{ t('devices.transfer.receiveSettings') }}</QButton>
      <QButton :disabled="closeBlocked" @click="close">{{ closeLabel }}</QButton>
    </template>
  </QModal>
  <DeviceReceiveSettings v-if="settingsOpen" @close="settingsOpen = false" />
</template>

<style scoped>
.transfer-error{margin:0;color:var(--q-danger,#c43f4e);font-size:13px;overflow-wrap:anywhere}
.transfer-success{display:flex;min-height:130px;gap:12px;align-items:center;justify-content:center;color:var(--q-success,#16825d);font-size:18px;animation:transfer-enter 220ms ease-out}
.transfer-section{display:grid;gap:10px;padding:14px;border:1px solid var(--q-border);border-radius:14px;background:var(--q-surface-soft)}
.transfer-section strong{font-size:14px;overflow-wrap:anywhere}.transfer-actions{display:flex;gap:8px}
.transfer-drop-zone{display:flex;min-height:185px;width:100%;flex-direction:column;align-items:center;justify-content:center;gap:10px;padding:26px 16px;border:1.5px dashed color-mix(in srgb,var(--q-brand) 36%,var(--q-border));border-radius:15px;background:var(--q-surface-soft);color:var(--q-text);font:inherit;cursor:pointer;transition:background 180ms ease,border-color 180ms ease,transform 180ms ease;animation:transfer-enter 220ms ease-out}
.transfer-drop-zone strong{font-size:15px;font-weight:650}.transfer-drop-zone>span:last-child{color:var(--q-text-2);font-size:12px}
.transfer-drop-icon,.transfer-file-mark{display:grid;place-items:center;width:54px;height:54px;border-radius:16px;background:var(--q-brand-soft);color:var(--q-brand);transition:transform 180ms ease}
.transfer-drop-zone:hover:not(:disabled),.transfer-drop-zone.is-drag-over{border-color:var(--q-brand);background:color-mix(in srgb,var(--q-brand) 8%,var(--q-surface))}
.transfer-drop-zone.is-drag-over .transfer-drop-icon{transform:translateY(-4px) scale(1.06)}
.transfer-drop-zone:focus-visible{outline:2px solid var(--q-brand);outline-offset:3px}.transfer-drop-zone:disabled{opacity:.55;cursor:default}
.transfer-drop-zone.compact{min-height:54px;flex-direction:row;padding:8px 12px}.compact .transfer-drop-icon{width:32px;height:32px;border-radius:9px}
.transfer-queue{display:grid;gap:8px;font-size:13px}.transfer-queue ol{display:grid;gap:4px;max-height:190px;overflow:auto;margin:0;padding:0;list-style:none}
.transfer-queue li{display:flex;align-items:center;gap:10px;padding:7px 9px;border-radius:8px;background:var(--q-surface-soft)}
.transfer-queue li div{min-width:0;flex:1;display:grid;gap:4px;overflow-wrap:anywhere}.transfer-queue small{color:var(--q-text-2)}.transfer-queue .sent{color:var(--q-success)}.transfer-queue .failed{color:var(--q-danger)}
.transfer-queue button{border:0;background:transparent;color:var(--q-text-2);font-size:17px;cursor:pointer}
.transfer-progress{display:grid;grid-template-columns:46px minmax(0,1fr);gap:8px 13px;padding:20px 16px;border:1px solid var(--q-border);border-radius:15px;background:var(--q-surface-soft);animation:transfer-enter 220ms ease-out}
.transfer-file-mark{grid-row:1/3;width:46px;height:46px;border-radius:13px}.transfer-progress strong{font-size:14px;overflow-wrap:anywhere;align-self:end}.transfer-progress>span{font-size:12px;color:var(--q-text-2);font-variant-numeric:tabular-nums}
progress{grid-column:1/-1;margin-top:11px;width:100%;height:7px;border:0;border-radius:10px;overflow:hidden;accent-color:var(--q-brand)}
progress::-webkit-progress-bar{background:var(--q-border);border-radius:10px}progress::-webkit-progress-value{background:var(--q-brand);border-radius:10px;transition:width 180ms ease}
@keyframes transfer-enter{from{opacity:0;transform:translateY(4px)}to{opacity:1;transform:translateY(0)}}
@media(prefers-reduced-motion:reduce){.transfer-drop-zone,.transfer-drop-icon,progress::-webkit-progress-value{transition:none}.transfer-progress,.transfer-success,.transfer-drop-zone{animation:none}}
</style>
