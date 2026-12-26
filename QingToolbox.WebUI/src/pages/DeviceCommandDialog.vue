<script setup lang="ts">
import { ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import QButton from '../design-system/components/QButton.vue'
import QModal from '../design-system/components/QModal.vue'
import AdbConsole from './AdbConsole.vue'
import { useLocalization } from '../localization/localization'

const props = defineProps<{ peerId: string; name: string; platform: string }>()
defineEmits<{ close: [] }>()
const { currentLocale } = useLocalization()
const zh = () => currentLocale.value === 'zh-CN'
const options = [
  { method: 'device.capabilities.get', zh: '支持的指令', en: 'Available commands' },
  { method: 'device.info.get', zh: '设备信息', en: 'Device info' },
  { method: 'device.battery.get', zh: '电量', en: 'Battery' },
  { method: 'android.apps.list', zh: '可启动应用', en: 'Launchable apps' },
]
const active = ref('')
const output = ref('')
const error = ref('')
const busy = ref(false)
const nextOffset = ref<number>()
const packageName = ref('')
const consoleMode = ref(props.platform === 'android')

async function query(method: string, offset?: number, selectedPackage?: string) {
  if (busy.value) return
  active.value = method
  output.value = ''
  error.value = ''
  nextOffset.value = undefined
  busy.value = true
  try {
    const response = await invoke<{ result: Record<string, unknown> | null; error: string | null }>(
      'query_paired_device_command', { peerId: props.peerId, request: { version: 1, method, offset, packageName: selectedPackage } },
    )
    if (response.error) {
      error.value = response.error === 'commands_disabled'
        ? (zh() ? '请在对方设备的设备页启用局域网指令。' : 'Enable LAN commands on the other device.')
        : response.error === 'permission_denied'
          ? (zh() ? '对方只允许亲密设备查询。' : 'The other device only permits close devices to query.')
          : response.error
      return
    }
    output.value = JSON.stringify(response.result, null, 2)
    const next = response.result?.nextOffset
    if (method === 'android.apps.list' && typeof next === 'number') nextOffset.value = next
  } catch (reason) {
    error.value = reason && typeof reason === 'object' && 'message' in reason ? String(reason.message) : String(reason)
  } finally { busy.value = false }
}
</script>

<template>
  <QModal :open="true" :panel-class="platform === 'android' ? 'adb-device-dialog' : ''" :title="`${name} · ${consoleMode ? (zh() ? 'ADB 调试' : 'ADB console') : (zh() ? '设备指令' : 'Device commands')}`" @close="$emit('close')">
    <AdbConsole v-if="platform === 'android'" v-show="consoleMode" :peer-id="peerId" :zh="zh()" />
    <template v-if="!consoleMode">
    <div class="command-options">
      <QButton v-for="option in options.filter(item => platform === 'android' || item.method !== 'android.apps.list')"
        :key="option.method" :disabled="busy" :variant="active === option.method ? 'primary' : 'secondary'"
        @click="query(option.method)">{{ zh() ? option.zh : option.en }}</QButton>
    </div>
    <p v-if="busy" role="status">{{ active === 'android.app.open' ? (zh() ? '请在手机上确认打开应用…' : 'Confirm the request on your phone…') : (zh() ? '正在查询…' : 'Querying…') }}</p>
    <form v-if="platform === 'android'" class="command-options" @submit.prevent="query('android.app.open', undefined, packageName.trim())">
      <input v-model="packageName" maxlength="255" :aria-label="zh() ? '应用包名' : 'Android package name'" placeholder="com.example.app" :disabled="busy" />
      <QButton type="submit" :disabled="busy || !packageName.trim()">{{ zh() ? '请求打开应用' : 'Request app launch' }}</QButton>
    </form>
    <p v-if="error" role="alert" class="command-error">{{ error }}</p>
    <pre v-if="output" class="command-output" tabindex="0">{{ output }}</pre>
    </template>
    <template #actions>
      <QButton v-if="platform === 'android'" @click="consoleMode = !consoleMode">{{ consoleMode ? (zh() ? '局域网指令' : 'LAN commands') : 'ADB' }}</QButton>
      <QButton v-if="!consoleMode && nextOffset !== undefined" :disabled="busy" @click="query('android.apps.list', nextOffset)">{{ zh() ? '下一页' : 'Next page' }}</QButton>
      <QButton @click="$emit('close')">{{ zh() ? '关闭' : 'Close' }}</QButton>
    </template>
  </QModal>
</template>

<style scoped>
:global(.q-modal-card.adb-device-dialog) { width:min(680px,calc(100vw - 48px)); max-width:calc(100vw - 48px) }
.command-options { display: flex; flex-wrap: wrap; gap: 8px; }
.command-error { color: var(--q-danger); overflow-wrap: anywhere; }
.command-output { max-height: 240px; margin: 0; padding: 12px; overflow: auto; white-space: pre-wrap; overflow-wrap: anywhere; border-radius: 10px; background: var(--q-surface-soft); }
</style>
