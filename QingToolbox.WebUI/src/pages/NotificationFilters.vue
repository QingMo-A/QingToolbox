<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import QButton from '../design-system/components/QButton.vue'
import QModal from '../design-system/components/QModal.vue'

type Rule = { source: string; app: string; fingerprint?: string; until?: number }
const props = defineProps<{ peerId: string; name: string; zh: boolean }>()
const emit = defineEmits<{ close: [] }>()
const rules = ref<Rule[]>([])
const busy = ref(false)
const failed = ref(false)

async function refresh(remove: Rule | null = null) {
  if (busy.value) return
  busy.value = true
  failed.value = false
  try {
    rules.value = await invoke<Rule[]>('notification_rules', { peerId: props.peerId, remove })
  } catch {
    failed.value = true
  } finally {
    busy.value = false
  }
}
onMounted(() => refresh())
</script>

<template>
  <QModal :open="true" :title="zh ? '通知过滤' : 'Notification filters'" :busy="busy" @close="emit('close')">
    <strong>{{ name }}</strong>
    <p>{{ zh ? '仅在本机按应用显示名称过滤。右键手机转发的弹窗可添加规则。' : 'Only on this PC, by app display name. Right-click a forwarded notification to add a rule.' }}</p>
    <p v-if="failed" role="alert">{{ zh ? '操作失败，请重试。' : 'Could not update filters. Please retry.' }}</p>
    <p v-else-if="!busy && !rules.length">{{ zh ? '没有屏蔽的通知' : 'No blocked notifications' }}</p>
    <div class="filters">
      <div v-for="rule in rules" :key="JSON.stringify(rule)" class="rule">
        <div>
          <strong>{{ rule.app }}</strong>
          <p v-if="rule.until">{{ zh ? '静音至 ' : 'Muted until ' }}{{ new Date(rule.until * 1000).toLocaleString() }}</p>
          <p v-else-if="rule.fingerprint">{{ zh ? '相同内容 · ' : 'Matching content · ' }}{{ rule.fingerprint.slice(0, 8) }}</p>
          <p v-else>{{ zh ? '全部通知' : 'All notifications' }}</p>
        </div>
        <QButton :disabled="busy" @click="refresh(rule)">{{ zh ? '恢复' : 'Restore' }}</QButton>
      </div>
    </div>
    <template #footer>
      <QButton @click="emit('close')">{{ zh ? '关闭' : 'Close' }}</QButton>
    </template>
  </QModal>
</template>

<style scoped>
.filters { max-height: 50vh; overflow: auto; }
.rule { display: flex; align-items: center; justify-content: space-between; gap: 12px; border-top: 1px solid var(--q-border); padding: 12px 0; }
.rule > div { min-width: 0; overflow-wrap: anywhere; }
p { color: var(--q-text-2); font-size: 13px; margin: 4px 0 12px; }
.rule p { margin-bottom: 0; }
</style>
