import { mount, flushPromises } from '@vue/test-utils'
import { it, expect, vi } from 'vitest'
import AdbConsole from './AdbConsole.vue'
import { displayDirectory } from './displayDirectory'
import { invoke } from '@tauri-apps/api/core'

vi.mock('@tauri-apps/api/core', () => ({
  Channel: class {},
  invoke: vi.fn(async (name, args) => {
    if (name === 'adb_console_catalog') return [['shell wm size','屏幕分辨率','size']]
    if (name === 'start_android_remote') {
      args.progress.onmessage({session:'one',state:'active',serial:'phone1'})
      return new Promise(() => {})
    }
    return 'result'
  })
}))
it('formats verbatim local and UNC paths only for display', () => {
  expect(displayDirectory('\\\\?\\I:\\codex日常任务工作区')).toBe('I:\\codex日常任务工作区')
  expect(displayDirectory('\\\\?\\UNC\\host\\dir')).toBe('\\\\host\\dir')
  expect(displayDirectory('\\\\?\\Volume{abc}\\')).toBe('\\\\?\\Volume{abc}\\')
  expect(displayDirectory(null)).toBe('')
})
it('keeps direct connection available without showing a pairing QR automatically', async () => {
  const w = mount(AdbConsole,{props:{peerId:'phone1', zh:true}, global:{stubs:{QButton:{template:'<button><slot/></button>'}}}})
  await flushPromises()
  await w.get('.toolbar button').trigger('click')
  await flushPromises()
  const request = vi.mocked(invoke).mock.calls.findLast(([name]) => name === 'start_android_remote')
  const args = request?.[1] as {progress:{onmessage:(state:object)=>void}}
  args.progress.onmessage({session:'one',state:'pair',qr:'test'})
  await flushPromises()
  expect(w.find('input[placeholder="连接端口"]').exists()).toBe(true)
  expect(w.find('.pair svg').exists()).toBe(false)
  await w.get('.pair button').trigger('click')
  expect(w.find('.pair svg').exists()).toBe(true)
  w.unmount()
})
it('completes without executing, recalls history and disconnects on close', async () => {
  const w = mount(AdbConsole,{props:{peerId:'phone1', zh:true}, global:{stubs:{QButton:{template:'<button><slot/></button>'}}}})
  await flushPromises()
  await w.get('.toolbar button').trigger('click')
  await flushPromises()
  expect(invoke).toHaveBeenCalledWith('start_android_remote',expect.objectContaining({peerId:'phone1',quality:'adb-console'}))
  const field = w.get('input')
  await field.setValue('adb shell wm')
  await field.trigger('keydown',{key:'Tab'})
  expect(field.element.value).toBe('adb shell wm size ')
  expect(invoke).not.toHaveBeenCalledWith('adb_console_run', expect.anything())
  await w.get('form').trigger('submit')
  await flushPromises()
  expect(invoke).toHaveBeenCalledWith('adb_console_run',{session:'one',line:'adb shell wm size'})
  await field.trigger('keydown',{key:'ArrowUp'})
  expect(field.element.value).toBe('adb shell wm size')
  await field.setValue('adb shell')
  await w.get('form').trigger('submit')
  await field.setValue('pwd')
  await w.get('form').trigger('submit')
  await flushPromises()
  expect(invoke).toHaveBeenCalledWith('adb_console_run',{session:'one',line:'shell pwd'})
  w.unmount()
  expect(invoke).toHaveBeenCalledWith('remote_pair_input',{session:'one',code:''})
})
