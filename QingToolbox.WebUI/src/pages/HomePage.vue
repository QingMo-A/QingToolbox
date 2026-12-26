<script setup lang="ts">
import { computed, inject, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useRouter } from 'vue-router'
import { invoke } from '@tauri-apps/api/core'
import { TauriTransport } from '../bridge/transport/TauriTransport'
import { useAppStore } from '../app/store'
import { useModuleStore } from '../app/moduleStore'
import { useToastStore } from '../app/toastStore'
import type { ModuleClient } from '../bridge/clients/ModuleClient'
import type { ModuleSnapshotItem } from '../contracts/modules'
import QPage from '../design-system/components/QPage.vue'
import QButton from '../design-system/components/QButton.vue'
import QBadge from '../design-system/components/QBadge.vue'
import QIcon from '../design-system/components/QIcon.vue'
import ModuleIcon from '../modules/ModuleIcon.vue'
import ModuleDescription from '../modules/ModuleDescription.vue'
import QSkeleton from '../design-system/components/QSkeleton.vue'
import { useLocalization } from '../localization/localization'
import { bridgeStateKey } from '../presentation/workspacePresentation'
import { hasModuleIssues } from '../modules/moduleStateSummary'
import { moduleOperationFailureKey, moduleOperationLabelKey, moduleRuntimeStateKey, type LifecycleModuleOperation } from '../modules/modulePresentation'

const app = useAppStore()
const modules = useModuleStore()
const toast = useToastStore()
const client = inject<ModuleClient>('moduleClient')!
const router = useRouter()
const { currentLocale, t } = useLocalization()
const playerInstalled = ref(false)
async function player(launch: boolean) {
  try {
    playerInstalled.value = await invoke<boolean>('qing_player', { launch })
    if (!launch || playerInstalled.value) return
  } catch { if (!launch) return }
  toast.show(currentLocale.value.startsWith('zh') ? '无法启动 Qing Player，请检查安装。' : 'Check your Qing Player installation.', 'error')
}
onMounted(() => { if (TauriTransport.isAvailable()) void player(false) })
const bridgeLabel = (value: string) => { const key = bridgeStateKey(value); return key ? t(key) : value }

async function refresh() {
  modules.begin()
  try { modules.complete(await client.getSnapshot()) }
  catch (error) { modules.fail(error) }
}

watch(() => app.bridge, bridge => {
  if (bridge === 'Connected' && modules.status === 'idle') void refresh()
}, { immediate: true })

// The clock only drives the greeting and date line, so a minute is plenty.
const now = ref(new Date())
let clock: ReturnType<typeof setInterval> | undefined
onMounted(() => { clock = setInterval(() => { now.value = new Date() }, 60_000) })
onBeforeUnmount(() => { if (clock) clearInterval(clock) })
const greeting = computed(() => {
  const hour = now.value.getHours()
  return t(hour < 5 || hour >= 18 ? 'home.greeting.evening' : hour < 11 ? 'home.greeting.morning' : hour < 13 ? 'home.greeting.noon' : 'home.greeting.afternoon')
})
const today = computed(() => new Intl.DateTimeFormat(currentLocale.value, { month: 'long', day: 'numeric', weekday: 'long' }).format(now.value))

const attention = computed(() => modules.modules.filter(module => hasModuleIssues(module) || module.isExecutionBlocked || module.startupAuthorizationState === 'ChangedNeedsConfirmation'))
const hasSnapshot = computed(() => modules.lastUpdatedAt !== null)
const waitingForHost = computed(() => app.bridge !== 'Connected' && !hasSnapshot.value && modules.modules.length === 0)
const snapshotWarning = computed(() => {
  if (!hasSnapshot.value) return ''
  if (modules.status === 'error') return t('home.refreshFailed')
  if (app.bridge !== 'Connected') return t('home.disconnected')
  return ''
})
const summary = computed(() => modules.modules.length
  ? t('home.summary', { total: modules.modules.length, running: modules.runningModules.length })
  : t('home.summaryEmpty'))
// Running first, then by name: what is in use is what gets opened again.
const launcher = computed(() => [...modules.modules].sort((a, b) =>
  Number(b.runtimeState === 'Running') - Number(a.runtimeState === 'Running') || a.displayName.localeCompare(b.displayName, currentLocale.value)))
const operable = computed(() => app.bridge === 'Connected' && modules.status === 'ready')

function openCommandPalette() { window.dispatchEvent(new CustomEvent('qing:open-command-palette')) }
async function showDetails(module: ModuleSnapshotItem | null, filter: 'all' | 'issues' = 'all') {
  modules.stateFilter = filter
  modules.selectedModuleId = module?.id ?? null
  await router.push('/modules')
}
const canOpen = (module: ModuleSnapshotItem) => module.canOpen && !module.isExecutionBlocked
const stateLabel = (module: ModuleSnapshotItem) => {
  if (!module.isValid) return t('moduleState.invalid')
  const key = moduleRuntimeStateKey(module.runtimeState)
  return key ? t(key) : module.runtimeState
}
async function run(module: ModuleSnapshotItem, operation: LifecycleModuleOperation) {
  if (!operable.value || !modules.beginOperation(module.id, operation)) return
  try {
    modules.complete(await (operation === 'open' ? client.open(module.id) : client.deactivate(module.id)))
  } catch {
    toast.show(t(moduleOperationFailureKey(operation), { name: module.displayName }), 'error')
    try { modules.complete(await client.getSnapshot()) } catch { /* Keep the last confirmed state. */ }
  } finally {
    modules.endOperation(module.id)
  }
}
/** A tile opens what can be opened and explains the rest. */
function launch(module: ModuleSnapshotItem) {
  if (canOpen(module)) void run(module, 'open')
  else void showDetails(module)
}
</script>

<template>
  <QPage class="dashboard-page">
    <section class="dashboard-welcome">
      <div class="dashboard-welcome-copy">
        <span class="dashboard-eyebrow">{{ today }}</span>
        <h1>{{ greeting }}</h1>
        <p>{{ summary }}</p>
      </div>
      <div class="home-shortcuts">
      <button type="button" class="dashboard-search" @click="openCommandPalette">
        <QIcon name="search" :size="18" /><span>{{ t('home.search') }}</span><kbd>Ctrl K</kbd>
      </button>
      <QButton v-if="playerInstalled" @click="player(true)">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="12" cy="12" r="10"/><path fill="currentColor" stroke="none" d="M9 6.8v10.4l8-5.2z"/></svg>
        Qing Player
      </QButton>
      </div>
    </section>

    <div v-if="snapshotWarning" class="dashboard-stale-notice" role="status">
      <QIcon name="statusWarning" />
      <span>{{ snapshotWarning }}</span>
      <QButton v-if="modules.status === 'error'" @click="refresh">{{ t('home.retry') }}</QButton>
    </div>

    <section v-if="waitingForHost" class="q-empty dashboard-waiting" aria-live="polite">
      <div class="q-empty-icon"><QIcon name="statusInfo" :size="28" /></div>
      <h3>{{ t('home.waiting') }}</h3><p>{{ t('home.waitingHint') }}</p><QBadge tone="warning">{{ bridgeLabel(app.bridge) }}</QBadge>
    </section>
    <section v-else-if="modules.status === 'loading' && !hasSnapshot" class="dashboard-loading" :aria-label="t('home.loading')">
      <QSkeleton v-for="item in 4" :key="item" />
    </section>
    <section v-else-if="modules.status === 'error' && !hasSnapshot" class="q-empty dashboard-full-error">
      <div class="q-empty-icon"><QIcon name="statusDanger" :size="28" /></div>
      <h3>{{ t('home.unavailable') }}</h3><p>{{ t('home.unavailableHint') }}</p><QButton @click="refresh"><QIcon name="refresh" /> {{ t('home.retry') }}</QButton>
    </section>
    <template v-else>
      <button v-if="attention.length" type="button" class="dashboard-attention" @click="showDetails(attention[0], 'issues')">
        <QIcon name="statusWarning" /><span>{{ t('home.attentionBanner', { count: attention.length }) }}</span><em>{{ t('home.review') }}<QIcon name="arrowRight" :size="14" /></em>
      </button>

      <section class="dashboard-launcher" aria-labelledby="launcher-title">
        <header class="dashboard-section-head">
          <h2 id="launcher-title">{{ t('home.launcher') }}<span>{{ modules.modules.length }}</span></h2>
          <RouterLink to="/modules">{{ t('home.allModules') }}<QIcon name="arrowRight" :size="14" /></RouterLink>
        </header>
        <div class="dashboard-launcher-grid">
          <button v-for="module in launcher" :key="module.id" type="button" class="dashboard-tile"
            :class="{ 'is-running': module.runtimeState === 'Running', 'is-issue': hasModuleIssues(module), 'is-busy': !!modules.operations[module.id] }"
            :disabled="!!modules.operations[module.id]" :title="module.displayDescription" @click="launch(module)">
            <ModuleIcon :icon-data-url="module.iconDataUrl" :alt="module.displayName" :fallback="module.displayName" />
            <span class="dashboard-tile-text"><strong>{{ module.displayName }}</strong><small><i aria-hidden="true" />{{ stateLabel(module) }}</small></span>
            <span class="dashboard-tile-go" aria-hidden="true"><QIcon :name="canOpen(module) ? 'arrowRight' : 'statusInfo'" :size="15" /></span>
          </button>
          <RouterLink to="/modules" class="dashboard-tile is-add">
            <span class="dashboard-tile-plus"><QIcon name="plus" :size="18" /></span>
            <span class="dashboard-tile-text"><strong>{{ t('home.addModule') }}</strong><small v-if="!modules.modules.length">{{ t('home.launcherEmpty') }}</small></span>
          </RouterLink>
        </div>
      </section>

      <section v-if="modules.runningModules.length" class="dashboard-section dashboard-running" aria-labelledby="running-title">
        <header class="dashboard-section-head">
          <h2 id="running-title">{{ t('home.runningNow') }}<span>{{ modules.runningModules.length }}</span></h2>
        </header>
        <div class="dashboard-running-list">
          <article v-for="module in modules.runningModules" :key="module.id">
            <ModuleIcon :icon-data-url="module.iconDataUrl" :alt="module.displayName" :fallback="module.displayName" />
            <div><strong>{{ module.displayName }}</strong><p><ModuleDescription :text="module.displayDescription" /></p></div>
            <div class="dashboard-running-actions">
              <QButton v-if="canOpen(module)" variant="primary" :disabled="!operable || !!modules.operations[module.id]" @click="run(module, 'open')">{{ t(moduleOperationLabelKey('open', modules.operations[module.id] === 'open')) }}</QButton>
              <QButton v-if="module.canDeactivate && !module.isExecutionBlocked" variant="ghost" :disabled="!operable || !!modules.operations[module.id]" @click="run(module, 'deactivate')">{{ t(moduleOperationLabelKey('deactivate', modules.operations[module.id] === 'deactivate')) }}</QButton>
              <button type="button" class="dashboard-details-link" :aria-label="`${t('home.details')}: ${module.displayName}`" @click="showDetails(module)"><QIcon name="arrowRight" :size="16" /></button>
            </div>
          </article>
        </div>
      </section>
    </template>
  </QPage>
</template>
<style scoped>
.home-shortcuts { display:flex; align-items:center; flex-wrap:wrap; gap:10px }
.home-shortcuts .dashboard-search { flex:1 1 198px; min-width:0 }
</style>
