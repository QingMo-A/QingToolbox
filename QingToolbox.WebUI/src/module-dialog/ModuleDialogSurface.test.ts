import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { invoke } from '@tauri-apps/api/core'
import ModuleDialogSurface from './ModuleDialogSurface.vue'
const events = vi.hoisted(() => ({ changed: () => {}, unlisten: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async (_event: string, changed: () => void) => { events.changed = changed; return events.unlisten }) }))
vi.mock('../presentation/fontPresentation', () => ({ applyFontPresentation: vi.fn(async () => true) }))
const base = { id: 'host-module-dialog-1', moduleId: 'test.module', moduleName: 'Test Module', appearancePreset: 'greenline', theme: 'dark', closeLabel: '关闭弹窗', request: { title: '修改备注', labels: ['<b>纯文本</b>'], inputs: [{ id: 'name', label: '备注', value: '原备注', maxLength: 80 }], buttons: [{ id: 'save', label: '确定', variant: 'primary' }] } }
let current = { ...base }, wrapper: VueWrapper | undefined
const completeCalls = () => vi.mocked(invoke).mock.calls.filter(([name]) => name === 'complete_module_dialog')
beforeEach(() => {
  document.body.innerHTML = ''; vi.useFakeTimers(); vi.mocked(invoke).mockReset(); events.unlisten.mockClear(); current = { ...base }
  vi.mocked(invoke).mockImplementation(async name => name === 'get_module_dialog' ? current : undefined)
})
afterEach(() => { wrapper?.unmount(); wrapper = undefined; document.body.innerHTML = ''; vi.useRealTimers() })
describe('host-owned module dialog surface', () => {
  it('uses shared controls, displays provenance and renders labels as text', async () => {
    wrapper = mount(ModuleDialogSurface); await flushPromises()
    expect(document.querySelector('.module-dialog-source')?.textContent).toContain('test.module')
    expect(document.querySelector('.module-dialog-text')?.textContent).toBe('<b>纯文本</b>')
    expect(document.querySelector('.module-dialog-text b')).toBeNull()
    expect(document.querySelector('input')?.getAttribute('maxlength')).toBe('80')
    expect(document.documentElement.dataset.theme).toBe('dark')
    const input = document.querySelector('input')!; input.value = '新备注'; input.dispatchEvent(new Event('input', { bubbles: true }))
    ;(document.querySelector('.q-button') as HTMLButtonElement).click(); await flushPromises()
    expect(completeCalls()).toHaveLength(0)
    await vi.advanceTimersByTimeAsync(220)
    expect(completeCalls()).toEqual([['complete_module_dialog', { id: base.id, result: { buttonId: 'save', values: { name: '新备注' } } }]])
  })
  it('updates themes without overwriting draft input, and close returns null', async () => {
    wrapper = mount(ModuleDialogSurface); await flushPromises()
    const input = document.querySelector('input')!; input.value = '未提交'; input.dispatchEvent(new Event('input', { bubbles: true }))
    current = { ...base, theme: 'light', appearancePreset: 'aurora-flow' }; events.changed(); await flushPromises()
    expect(document.documentElement.dataset.theme).toBe('light'); expect(input.value).toBe('未提交')
    ;(document.querySelector('.q-modal-close') as HTMLButtonElement).click(); await flushPromises(); await vi.advanceTimersByTimeAsync(220)
    expect(completeCalls()).toEqual([['complete_module_dialog', { id: base.id, result: null }]])
    wrapper.unmount(); wrapper = undefined; expect(events.unlisten).toHaveBeenCalledOnce()
  })
  it('dims only the calling window, answers Enter with the primary button and keeps outside clicks', async () => {
    current = { ...base, ownerRect: { x: 12, y: 40, width: 640, height: 480 } } as typeof base
    wrapper = mount(ModuleDialogSurface); await flushPromises()
    expect(document.documentElement.style.getPropertyValue('--module-dialog-owner-width')).toBe('640px')
    expect(document.documentElement.style.getPropertyValue('--module-dialog-owner-y')).toBe('40px')
    const input = document.querySelector('input')!
    expect(document.activeElement).toBe(input)
    ;(document.querySelector('.q-modal-layer') as HTMLElement).dispatchEvent(new MouseEvent('click', { bubbles: true }))
    await vi.advanceTimersByTimeAsync(500)
    expect(completeCalls()).toHaveLength(0)
    input.value = '回车提交'; input.dispatchEvent(new Event('input', { bubbles: true }))
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))
    await flushPromises(); await vi.advanceTimersByTimeAsync(220)
    expect(completeCalls()).toEqual([['complete_module_dialog', { id: base.id, result: { buttonId: 'save', values: { name: '回车提交' } } }]])
  })
  it('reports renderer initialization failure so the native request can be released', async () => {
    vi.mocked(invoke).mockRejectedValueOnce({ code: 'stateUnavailable' })
    const warning = vi.spyOn(console, 'warn').mockImplementation(() => {})
    try {
      wrapper = mount(ModuleDialogSurface); await flushPromises()
      expect(invoke).toHaveBeenCalledWith('module_dialog_initialization_failed')
      expect(document.querySelector('[role=dialog]')).toBeNull()
    } finally { warning.mockRestore() }
  })
})
