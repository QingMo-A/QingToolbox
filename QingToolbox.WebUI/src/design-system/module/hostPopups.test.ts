import { beforeEach, describe, expect, it, vi } from 'vitest'
import { invoke } from '@tauri-apps/api/core'
import { showDialog, showNotification } from './hostPopups'
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
const call = vi.mocked(invoke), caps = ['notification.show', 'dialog.show']
const dialog = { title: '修改备注', labels: ['本地备注'], inputs: [{ id: 'name', label: '备注' }], buttons: [{ id: 'save', label: '确定' }] }
beforeEach(() => call.mockReset())
function allow(result: unknown) { call.mockResolvedValueOnce({ hostApiCapabilities: caps, hostCapabilities: caps }); call.mockResolvedValueOnce(result) }
describe('manifest-gated host popup SDK', () => {
  it('enqueues a notification without caller-controlled identity', async () => {
    allow({ id: 'module-popup-1' })
    expect(await showNotification({ title: '完成', message: '已完成转换' })).toEqual({ id: 'module-popup-1' })
    expect(call).toHaveBeenLastCalledWith('module_show_notification', { request: { title: '完成', message: '已完成转换' } })
  })
  it('returns the button and input values, or null on close', async () => {
    allow({ buttonId: 'save', values: { name: '我的手机' } })
    expect(await showDialog(dialog)).toEqual({ buttonId: 'save', values: { name: '我的手机' } })
    expect(call).toHaveBeenLastCalledWith('module_show_dialog', { request: dialog })
    allow(null); expect(await showDialog(dialog)).toBeNull()
  })
  it('fails before IPC on old hosts or missing declarations', async () => {
    call.mockResolvedValueOnce({}); await expect(showDialog(dialog)).rejects.toMatchObject({ code: 'hostCapabilityUnavailable' })
    expect(call).toHaveBeenCalledTimes(1); call.mockReset()
    call.mockResolvedValueOnce({ hostApiCapabilities: caps, hostCapabilities: ['notification.show'] })
    await expect(showDialog(dialog)).rejects.toMatchObject({ code: 'hostCapabilityNotDeclared' }); expect(call).toHaveBeenCalledTimes(1)
  })
  it('refuses forged buttons/fields and retains native error codes', async () => {
    for (const result of [{ buttonId: 'other', values: { name: 'x' } }, { buttonId: 'save', values: {} }, { buttonId: 'save', values: { name: 'x', extra: 'x' } }, { buttonId: 'save', values: { name: 1 } }]) {
      allow(result); await expect(showDialog(dialog)).rejects.toMatchObject({ code: 'moduleUiResultInvalid' })
    }
    allow({}); await expect(showNotification({ title: '完成', message: '' })).rejects.toMatchObject({ code: 'moduleUiResultInvalid' })
    call.mockResolvedValueOnce({ hostApiCapabilities: caps, hostCapabilities: caps }).mockRejectedValueOnce({ code: 'moduleDialogBusy' })
    await expect(showDialog(dialog)).rejects.toMatchObject({ code: 'moduleDialogBusy' })
  })
})
