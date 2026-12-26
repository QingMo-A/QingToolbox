import { beforeEach, describe, expect, it, vi } from 'vitest'
import { invoke } from '@tauri-apps/api/core'
import { selectDirectory, selectFiles, selectSavePath } from './hostFiles'
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
const call = vi.mocked(invoke)
const capabilities = ['fileDialog.openFiles', 'fileDialog.openDirectory', 'fileDialog.saveFile']
beforeEach(() => call.mockReset())
function allowed(result: unknown) {
  call.mockResolvedValueOnce({ hostApiCapabilities: capabilities, hostCapabilities: capabilities })
  call.mockResolvedValueOnce(result)
}
describe('shared module file-selection API', () => {
  it('returns a stable array and never supplies a module identity', async () => {
    allowed({ paths: ['D:\\中文.pdf', 'D:\\other.pdf'] })
    expect(await selectFiles({ title: 'PDF', multiple: true, filters: [{ name: 'PDF', extensions: ['pdf'] }] })).toEqual(['D:\\中文.pdf', 'D:\\other.pdf'])
    expect(call).toHaveBeenLastCalledWith('module_file_dialog', { request: { kind: 'openFiles', title: 'PDF', multiple: true, filters: [{ name: 'PDF', extensions: ['pdf'] }] } })
  })
  it('returns directory and destination strings without writing a file', async () => {
    allowed({ paths: ['D:\\output'] })
    expect(await selectDirectory()).toBe('D:\\output')
    expect(call).toHaveBeenLastCalledWith('module_file_dialog', { request: { kind: 'openDirectory' } })
    allowed({ paths: ['D:\\output\\result.pdf'] })
    expect(await selectSavePath({ defaultPath: 'result.pdf' })).toBe('D:\\output\\result.pdf')
    expect(call).toHaveBeenLastCalledWith('module_file_dialog', { request: { kind: 'saveFile', defaultPath: 'result.pdf' } })
  })
  it('normal cancellation does not become an error', async () => {
    for (const picker of [selectFiles, selectDirectory, selectSavePath]) {
      allowed(null)
      expect(await picker()).toBeNull()
    }
  })
  it('rejects older hosts and undeclared capabilities before opening a picker', async () => {
    call.mockResolvedValueOnce({})
    await expect(selectFiles()).rejects.toMatchObject({ code: 'hostCapabilityUnavailable' })
    expect(call).toHaveBeenCalledTimes(1)
    call.mockReset()
    call.mockResolvedValueOnce({ hostApiCapabilities: capabilities, hostCapabilities: ['fileDialog.openFiles'] })
    await expect(selectSavePath()).rejects.toMatchObject({ code: 'hostCapabilityNotDeclared' })
    expect(call).toHaveBeenCalledTimes(1)
  })
  it('preserves native denial errors and refuses malformed results', async () => {
    call.mockResolvedValueOnce({ hostApiCapabilities: capabilities, hostCapabilities: capabilities })
    call.mockRejectedValueOnce({ code: 'moduleNotLoaded', message: '请先加载模块。' })
    await expect(selectFiles()).rejects.toMatchObject({ code: 'moduleNotLoaded' })
    for (const result of [{ paths: [] }, { paths: [1] }, {}, { paths: [''] }]) {
      allowed(result)
      await expect(selectFiles()).rejects.toMatchObject({ code: 'fileDialogResultInvalid' })
    }
  })
})
