import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { createPinia, setActivePinia } from 'pinia'
import { createMemoryHistory, createRouter } from 'vue-router'
import HomePage from './HomePage.vue'
import { useAppStore } from '../app/store'
import { useModuleStore } from '../app/moduleStore'
import type { ModuleSnapshotItem } from '../contracts/modules'
import {useSettingsStore}from'../app/settingsStore'
const chinese=()=>useSettingsStore().complete({generatedAt:new Date().toISOString(),language:{code:'system',effectiveCode:'zh-CN',displayName:'System',options:[{code:'system',displayName:'System',nativeName:'跟随系统'},{code:'zh-CN',displayName:'Chinese',nativeName:'简体中文'},{code:'en-US',displayName:'English',nativeName:'English'}]},showLogsInSidebar:true,mainWindowCloseBehavior:'Ask',closeBehaviorMessage:'',launchAtLogin:false,canConfigureLaunchAtLogin:true,canRepairStartup:false,startupPresentationMode:'FloatingBadge',startupBackend:'None',startupStatus:'Unavailable',startupMessage:''})

const mounted: VueWrapper[] = []
afterEach(() => mounted.splice(0).forEach(wrapper => wrapper.unmount()))

function moduleItem(index: number, overrides: Partial<ModuleSnapshotItem> = {}): ModuleSnapshotItem {
  return { id: `module.${index}`, displayName: `Module ${index}`, displayDescription: `Description ${index}`, version: '1.0.0', author: 'Qing', runtimeType: 'InProcess', loadMode: 'Manual', runtimeState: 'NotLoaded', isValid: true, errorCount: 0, errors: [], permissions: [], minimumHostVersion: '0.2', isUserInstalled: true, canRemove: true, canLoad: true, canActivate: false, canOpen: false, canDeactivate: false, canUnload: false, isBusy: false, isExecutionBlocked: false, isStartupEnabled: false, startupAuthorizationState: 'NotEnabled', canChangeStartupAuthorization: true, isStartupAuthorizationBusy: false, updateStatus: 'NotChecked', targetVersion: null, releaseNotes: null, isFromStaleCache: false, canCheckForUpdate: true, isUpdateCheckBusy: false, canDownloadUpdate: false, downloadStatus: 'NotDownloaded', isDownloadActive: false, downloadBytesReceived: 0, downloadExpectedBytes: 0, canInstallVerifiedUpdate: false, ...overrides }
}

async function page(options: { bridge?: string; status?: 'idle'|'loading'|'ready'|'error'; items?: ModuleSnapshotItem[]; hasSnapshot?: boolean; getSnapshot?: ReturnType<typeof vi.fn>; open?: ReturnType<typeof vi.fn>; deactivate?: ReturnType<typeof vi.fn> } = {}) {
  const pinia = createPinia(); setActivePinia(pinia)
  const app = useAppStore(); app.bridge = options.bridge ?? 'Connected'; app.mode = 'Development'
  app.snapshot = { environmentKind: 'Development', environmentDisplayName: 'Development', hostVersion: '0.2.0-alpha', protocolVersion: 4, totalModuleCount: 0, validModuleCount: 0, runningModuleCount: 0, generatedAt: new Date().toISOString() }
  const modules = useModuleStore(); modules.status = options.status ?? 'ready'; modules.modules = options.items ?? []
  const hasSnapshot = options.hasSnapshot ?? (modules.status === 'ready' || modules.modules.length > 0)
  modules.lastUpdatedAt = hasSnapshot ? new Date().toISOString() : null
  const getSnapshot = options.getSnapshot ?? vi.fn(async () => ({ generatedAt: new Date().toISOString(), modules: [] }))
  const router = createRouter({ history: createMemoryHistory(), routes: [{ path: '/', component: HomePage }, { path: '/modules', component: { template: '<div />' } }, { path: '/running', component: { template: '<div />' } }, { path: '/settings', component: { template: '<div />' } }] })
  await router.push('/'); await router.isReady()
  const wrapper = mount(HomePage, { global: { plugins: [pinia, router], provide: { moduleClient: { getSnapshot, open: options.open ?? vi.fn(), deactivate: options.deactivate ?? vi.fn() } } } })
  mounted.push(wrapper)
  return { wrapper, app, modules, router, getSnapshot }
}

describe('HomePage launcher', () => {
  it('greets with the date and a one-line module summary', async () => {
    const { wrapper } = await page({ items: [moduleItem(1, { runtimeState: 'Running' }), moduleItem(2)] })
    expect(wrapper.get('.dashboard-welcome h1').text()).toMatch(/^Good (morning|afternoon|evening)$/)
    expect(wrapper.get('.dashboard-welcome-copy p').text()).toBe('2 modules installed · 1 running')
    expect(wrapper.text()).not.toContain('0.2.0-alpha')
  })
  it('reactively localizes without another module request', async () => {
    const x = await page({ items: [moduleItem(1, { runtimeState: 'Running' })] })
    chinese(); await x.wrapper.vm.$nextTick()
    expect(x.wrapper.get('.dashboard-welcome h1').text()).toMatch(/^(早上好|中午好|下午好|晚上好)$/)
    expect(x.wrapper.text()).toContain('当前运行'); expect(x.wrapper.text()).toContain('添加模块')
    expect(x.getSnapshot).not.toHaveBeenCalled()
  })
  it('requests one snapshot for connected idle state', async () => { const getSnapshot = vi.fn(async () => ({ generatedAt: new Date().toISOString(), modules: [] })); await page({ status: 'idle', getSnapshot }); await flushPromises(); expect(getSnapshot).toHaveBeenCalledTimes(1) })
  it.each(['ready', 'loading', 'error'] as const)('does not automatically refresh from %s state', async status => { const getSnapshot = vi.fn(); await page({ status, getSnapshot }); await flushPromises(); expect(getSnapshot).not.toHaveBeenCalled() })
  it('lists running modules first in the launcher, then by name', async () => {
    const { wrapper } = await page({ items: [moduleItem(3), moduleItem(1), moduleItem(2, { runtimeState: 'Running' })] })
    expect(wrapper.findAll('.dashboard-tile:not(.is-add) strong').map(x => x.text())).toEqual(['Module 2', 'Module 1', 'Module 3'])
    expect(wrapper.get('.dashboard-tile.is-running').text()).toContain('Running')
  })
  it('opens an openable module straight from its tile', async () => {
    const running = moduleItem(1, { runtimeState: 'Running', canOpen: true, canLoad: false })
    const open = vi.fn(async () => ({ generatedAt: new Date().toISOString(), modules: [running] }))
    const { wrapper, router } = await page({ items: [running], open })
    await wrapper.get('.dashboard-tile').trigger('click'); await flushPromises()
    expect(open).toHaveBeenCalledWith('module.1')
    expect(router.currentRoute.value.path).toBe('/')
  })
  it('sends a module that cannot open to its details', async () => {
    const { wrapper, modules, router } = await page({ items: [moduleItem(1)] })
    await wrapper.get('.dashboard-tile').trigger('click'); await flushPromises()
    expect(modules.selectedModuleId).toBe('module.1')
    expect(router.currentRoute.value.path).toBe('/modules')
  })
  it('shows attention only when something needs it, and routes to the issues filter', async () => {
    const quiet = await page({ items: [moduleItem(1)] })
    expect(quiet.wrapper.find('.dashboard-attention').exists()).toBe(false)
    const { wrapper, modules, router } = await page({ items: [moduleItem(1), moduleItem(2, { errorCount: 1 }), moduleItem(3, { isExecutionBlocked: true })] })
    expect(wrapper.get('.dashboard-attention').text()).toContain('2 modules need your attention')
    await wrapper.get('.dashboard-attention').trigger('click'); await flushPromises()
    expect(modules.stateFilter).toBe('issues'); expect(modules.selectedModuleId).toBe('module.2')
    expect(router.currentRoute.value.path).toBe('/modules')
  })
  it('lists every running module with open, stop and details', async () => {
    const items = [1, 2, 3, 4].map(index => moduleItem(index, { runtimeState: 'Running', canOpen: true, canDeactivate: true }))
    const deactivate = vi.fn(async () => ({ generatedAt: new Date().toISOString(), modules: items }))
    const { wrapper, modules, router } = await page({ items, deactivate })
    expect(wrapper.findAll('.dashboard-running-list article')).toHaveLength(4)
    await wrapper.findAll('.dashboard-running-list article')[0].findAll('.q-button')[1].trigger('click'); await flushPromises()
    expect(deactivate).toHaveBeenCalledWith('module.1')
    await wrapper.findAll('.dashboard-details-link')[1].trigger('click'); await flushPromises()
    expect(modules.selectedModuleId).toBe('module.2'); expect(router.currentRoute.value.path).toBe('/modules')
  })
  it('hides the running panel when nothing runs but always offers to add a module', async () => {
    const { wrapper } = await page()
    expect(wrapper.find('.dashboard-running').exists()).toBe(false)
    expect(wrapper.get('.dashboard-tile.is-add').attributes('href')).toBe('/modules')
    expect(wrapper.text()).toContain('Import a module to get started.')
  })
  it('opens the command palette from the search field', async () => {
    const listener = vi.fn(); window.addEventListener('qing:open-command-palette', listener)
    const { wrapper } = await page()
    await wrapper.get('.dashboard-search').trigger('click')
    expect(listener).toHaveBeenCalledTimes(1)
    window.removeEventListener('qing:open-command-palette', listener)
  })
  it('keeps an old snapshot visible and marks it stale after refresh failure', async () => { const { wrapper } = await page({ status: 'error', items: [moduleItem(1)], hasSnapshot: true }); expect(wrapper.get('.dashboard-stale-notice').text()).toContain('last available snapshot'); expect(wrapper.text()).toContain('Module 1') })
  it('keeps an old snapshot visible when the bridge disconnects', async () => { const { wrapper } = await page({ bridge: 'Unavailable', items: [moduleItem(1)], hasSnapshot: true }); expect(wrapper.text()).toContain('Module 1'); expect(wrapper.text()).toContain('disconnected') })
  it('waits for the host before the first snapshot', async () => { const { wrapper } = await page({ bridge: 'Connecting', status: 'idle', hasSnapshot: false }); expect(wrapper.find('.dashboard-waiting').exists()).toBe(true) })
  it('offers a retry when the first snapshot fails', async () => { const getSnapshot = vi.fn(async () => ({ generatedAt: new Date().toISOString(), modules: [] })); const { wrapper } = await page({ status: 'error', hasSnapshot: false, getSnapshot }); await wrapper.get('.dashboard-full-error button').trigger('click'); await flushPromises(); expect(getSnapshot).toHaveBeenCalledTimes(1) })
})
