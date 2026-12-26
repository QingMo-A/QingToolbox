import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { invoke } from '@tauri-apps/api/core'
import { PhysicalPosition } from '@tauri-apps/api/dpi'
import type { DragDropEvent } from '@tauri-apps/api/webviewWindow'
import { open, save } from '@tauri-apps/plugin-dialog'
import { createPinia } from 'pinia'
import DeviceTransferPanel from './DeviceTransferPanel.vue'

const native = vi.hoisted(() => ({ listen: vi.fn(), cleanup: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/webviewWindow', () => ({ getCurrentWebviewWindow: () => ({ onDragDropEvent: native.listen }) }))
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(), save: vi.fn() }))

const wrappers: VueWrapper[] = []
let dropHandler: (event: { payload: DragDropEvent }) => void
beforeEach(() => {
  vi.useFakeTimers()
  vi.stubGlobal('devicePixelRatio', 1)
  native.listen.mockImplementation(async handler => { dropHandler = handler; return native.cleanup })
})
afterEach(() => {
  wrappers.splice(0).forEach(wrapper => wrapper.unmount())
  vi.mocked(invoke).mockReset()
  vi.mocked(open).mockReset()
  vi.mocked(save).mockReset()
  native.listen.mockReset()
  native.cleanup.mockReset()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

function transferState() {
  const peer = {
    serviceName: 'QingTransfer Android', displayName: 'PHONE', deviceId: 'phone-discovery-id',
    platform: 'android', addresses: ['192.168.1.20'], online: true,
  }
  return {
    discovery: { running: true, peers: [peer] },
    session: { state: 'Connected', peer },
    incomingConnection: null,
    incomingFile: { name: 'photo.png', size: 1024 } as { name: string; size: number } | null,
    receive: { defaultDirectory: null, useDefaultDirectory: false, autoAccept: false },
    transfer: null,
    lastCompleted: null,
    lastError: null,
  }
}

function outgoingState() { return { ...transferState(), incomingFile: null } }
const device = { id: 'paired-record-id', name: 'PHONE' }
const target = { deviceId: 'phone-discovery-id', platform: 'android', addresses: ['192.168.1.20'] }

function mockOutgoing() {
  vi.mocked(invoke).mockImplementation(async command => command === 'get_device_transfer_target' ? target : outgoingState())
}

function panel(incoming: boolean, files?: string[]) {
  const wrapper = mount(DeviceTransferPanel, {
    props: { device, incoming, files },
    global: {
      plugins: [createPinia()],
      stubs: {
        QModal: { props: ['busy'], template: '<section><slot /><footer><slot name="actions" /></footer><button class="modal-x" :disabled="busy" @click="$emit(\'close\')">×</button></section>' },
        QButton: { template: '<button><slot /></button>' },
        DeviceReceiveSettings: true,
      },
    },
  })
  wrappers.push(wrapper)
  return wrapper
}

function actions() { return vi.mocked(invoke).mock.calls.filter(([command]) => command === 'invoke_device_transfer') }

describe('DeviceTransferPanel', () => {
  it('reports the current file and percentage to the island without exposing file paths', async () => {
    let started = false
    let waiting = true
    vi.mocked(invoke).mockImplementation(async command => {
      if (command === 'get_device_transfer_target') return target
      if (command === 'invoke_device_transfer') started = true
      if (!started) return outgoingState()
      return { ...outgoingState(), startedFileId: 'one', outgoingId: 'one',
        transfer: { receiving: false, phase: waiting ? 'WaitingAcceptance' : 'Sending', total: 250, completed: 120 } }
    })
    panel(false, ['D:/a.png', 'D:/b.pdf'])
    await flushPromises()
    await vi.advanceTimersByTimeAsync(1000)
    expect(invoke).toHaveBeenCalledWith('quick_transfer_feedback', { phase: 'progress', index: 1, total: 2, percent: null })
    waiting = false
    await vi.advanceTimersByTimeAsync(1000)
    expect(invoke).toHaveBeenCalledWith('quick_transfer_feedback', { phase: 'progress', index: 1, total: 2, percent: 48 })
  })
  it.each([null, 'rejected'])('waits for the entire quick batch before reporting its outcome (%s)', async firstError => {
    let id = 0
    vi.mocked(invoke).mockImplementation(async command => {
      if (command === 'get_device_transfer_target') return target
      if (command === 'invoke_device_transfer') return { ...outgoingState(), startedFileId: String(++id) }
      return { ...outgoingState(), outgoingResult: { id: String(id), error: id === 1 ? firstError : null } }
    })
    const wrapper = panel(false, ['D:/a.png', 'D:/b.pdf'])
    const feedback = () => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'quick_transfer_feedback').map(([, args]) => args)
    await flushPromises()
    await vi.advanceTimersByTimeAsync(1000)
    expect(id).toBe(2)
    expect(feedback()).toEqual([{ phase: 'sending' }])
    await vi.advanceTimersByTimeAsync(1500)
    expect(feedback()).toEqual([{ phase: 'sending' }, { phase: firstError ? 'attention' : 'success' }])
    expect(!!wrapper.emitted('close')).toBe(!firstError)
  })
  it('starts the badge batch with its selected peer and leaves the second file queued', async () => {
    vi.mocked(invoke).mockImplementation(async command => command === 'get_device_transfer_target' ? target : { ...outgoingState(), startedFileId: 'one' })
    const wrapper = panel(false, ['D:/a.png', 'D:/b.pdf'])
    await flushPromises()
    await vi.advanceTimersByTimeAsync(500)
    expect(actions()).toEqual([['invoke_device_transfer', { peerId: device.id, action: { kind: 'sendFile', path: 'D:/a.png' } }]])
    expect(wrapper.text()).toContain('b.pdf')
    expect(open).not.toHaveBeenCalled()
  })
  it('opens a drop zone without a picker, second pairing, or technical connection status', async () => {
    vi.mocked(invoke).mockResolvedValue({ ...outgoingState(), lastError: 'old rejection', lastCompleted: 'previous.png' })
    const wrapper = panel(false)
    await flushPromises()
    expect(wrapper.get('.transfer-drop-zone').text()).toContain('Drop files into this window')
    expect(open).not.toHaveBeenCalled()
    expect(invoke).not.toHaveBeenCalledWith('get_device_transfer_target', expect.anything())
    expect(actions()).toHaveLength(0)
    expect(wrapper.text()).not.toMatch(/Connected|Searching|old rejection|Transfer successful/)
  })

  it('keeps the drop zone open when the user cancels the file picker', async () => {
    mockOutgoing()
    vi.mocked(open).mockResolvedValue(null)
    const wrapper = panel(false)
    await flushPromises()
    await wrapper.get('.transfer-drop-zone').trigger('click')
    await flushPromises()
    expect(open).toHaveBeenCalledWith(expect.objectContaining({ multiple: true, directory: false }))
    expect(wrapper.find('.transfer-drop-zone').exists()).toBe(true)
    expect(wrapper.emitted('close')).toBeUndefined()
    expect(actions()).toHaveLength(0)
  })

  it('sends the chosen file immediately to the paired identity with no sender confirmation', async () => {
    mockOutgoing()
    vi.mocked(open).mockResolvedValue('C:\\photo.png')
    const wrapper = panel(false)
    await flushPromises()
    await wrapper.get('.transfer-drop-zone').trigger('click')
    await flushPromises()
    expect(invoke).toHaveBeenCalledWith('get_device_transfer_target', { peerId: device.id })
    expect(invoke).toHaveBeenCalledWith('invoke_device_transfer', {
      peerId: device.id, action: { kind: 'sendFile', path: 'C:\\photo.png' },
    })
    expect(wrapper.text()).not.toContain('Send file')
    expect(vi.mocked(invoke).mock.calls.some(([command]) => /module/.test(command))).toBe(false)
  })

  it('accepts a native file drop anywhere in the window', async () => {
    mockOutgoing()
    vi.stubGlobal('devicePixelRatio', 2)
    const wrapper = panel(false)
    await flushPromises()
    dropHandler({ payload: { type: 'enter', paths: ['D:\\报告.pdf'], position: new PhysicalPosition(300, 300) } })
    await flushPromises()
    expect(wrapper.get('.transfer-drop-zone').classes()).toContain('is-drag-over')
    expect(wrapper.text()).toContain('Release to add to queue')
    dropHandler({ payload: { type: 'drop', paths: ['D:\\报告.pdf'], position: new PhysicalPosition(300, 300) } })
    await flushPromises()
    expect(invoke).toHaveBeenCalledWith('invoke_device_transfer', {
      peerId: device.id, action: { kind: 'sendFile', path: 'D:\\报告.pdf' },
    })
    expect(open).not.toHaveBeenCalled()
  })

  it('ignores browser drag names and clears hover on leave', async () => {
    mockOutgoing()
    const wrapper = panel(false)
    await flushPromises()
    dropHandler({ payload: { type: 'over', position: new PhysicalPosition(150, 150) } })
    await flushPromises()
    expect(wrapper.get('.transfer-drop-zone').classes()).toContain('is-drag-over')
    dropHandler({ payload: { type: 'leave' } })
    await wrapper.get('.transfer-drop-zone').trigger('drop', { dataTransfer: { files: [{ name: 'untrusted.txt' }] } })
    await flushPromises()
    expect(wrapper.get('.transfer-drop-zone').classes()).not.toContain('is-drag-over')
    expect(actions()).toHaveLength(0)
  })

  it('sends dropped and picked files in order, continues after rejection, and keeps one session', async () => {
    let activeId: string | null = null
    let result: { id: string; error: string | null } | null = null
    const sent: string[] = []
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === 'get_device_transfer_target') return target
      const action = (args as { action?: { kind: string; path: string } } | undefined)?.action
      if (action?.kind === 'sendFile') {
        sent.push(action.path)
        activeId = String(sent.length)
        return { ...outgoingState(), startedFileId: activeId, outgoingId: activeId }
      }
      return { ...outgoingState(), outgoingId: activeId, outgoingResult: result,
        transfer: activeId ? { name: sent.at(-1), completed: 0, total: 4, receiving: false, phase: 'WaitingAcceptance' } : null }
    })
    const wrapper = panel(false)
    await flushPromises()
    dropHandler({ payload: { type: 'drop', paths: ['C:/a.txt', 'C:/b.txt'], position: new PhysicalPosition(10, 10) } })
    await flushPromises()
    expect(sent).toEqual(['C:/a.txt'])
    vi.mocked(open).mockResolvedValue(['C:/c.txt', 'C:/d.txt'])
    await wrapper.get('.transfer-drop-zone').trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('d.txt')
    expect(sent).toEqual(['C:/a.txt'])
    for (const id of ['1', '2', '3', '4']) {
      result = { id, error: id === '2' ? 'Rejected by recipient' : null }
      activeId = null
      await vi.advanceTimersByTimeAsync(500)
    }
    expect(sent).toEqual(['C:/a.txt', 'C:/b.txt', 'C:/c.txt', 'C:/d.txt'])
    expect(wrapper.text()).toContain('Rejected by recipient')
    expect(wrapper.findAll('.transfer-queue .sent')).toHaveLength(3)
    expect(actions().every(([, args]) => (args as { action: { kind: string } }).action.kind === 'sendFile')).toBe(true)
  })

  it('opens the temporary channel using only the paired record id, then sends automatically', async () => {
    let connected = false
    const next = outgoingState()
    const idle = { ...next, session: { state: 'Idle', peer: null } }
    vi.mocked(open).mockResolvedValue('C:\\photo.png')
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === 'get_device_transfer_target') return target
      if (command === 'invoke_device_transfer' && (args as { action: { kind: string } }).action.kind === 'connect') connected = true
      return connected ? next : idle
    })
    const wrapper = panel(false)
    await flushPromises()
    await wrapper.get('.transfer-drop-zone').trigger('click')
    await flushPromises()
    expect(invoke).toHaveBeenCalledWith('invoke_device_transfer', { peerId: device.id, action: { kind: 'connect' } })
    expect(wrapper.text()).toContain('Preparing transfer')
    expect(wrapper.text()).not.toMatch(/Connected|Searching/)
    await vi.advanceTimersByTimeAsync(500)
    expect(invoke).toHaveBeenCalledWith('invoke_device_transfer', { peerId: device.id, action: { kind: 'sendFile', path: 'C:\\photo.png' } })
  })

  it('does not use or disconnect a temporary session belonging to a different device', async () => {
    const other = { ...outgoingState(), session: { state: 'Connecting', peer: { ...transferState().session.peer, deviceId: 'other-device' } } }
    vi.mocked(invoke).mockImplementation(async command => command === 'get_device_transfer_target' ? target : other)
    vi.mocked(open).mockResolvedValue('C:\\photo.png')
    const wrapper = panel(false)
    await flushPromises()
    await wrapper.get('.transfer-drop-zone').trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('File transfer is connected to another device.')
    expect(actions()).toHaveLength(0)
    wrapper.unmount()
    await flushPromises()
    expect(actions()).toHaveLength(0)
  })

  it('uses the host-authenticated incoming offer without rediscovering or opening a picker', async () => {
    vi.mocked(invoke).mockResolvedValue(transferState())
    const wrapper = panel(true)
    await flushPromises()
    expect(invoke).not.toHaveBeenCalledWith('get_device_transfer_target', expect.anything())
    expect(wrapper.text()).toContain('photo.png')
    expect(wrapper.find('.transfer-drop-zone').exists()).toBe(false)
    expect(open).not.toHaveBeenCalled()
  })

  it('preserves receiver approval and its save-file selector', async () => {
    vi.mocked(invoke).mockResolvedValue(transferState())
    vi.mocked(save).mockResolvedValue('D:\\received.png')
    const wrapper = panel(true)
    await flushPromises()
    const accept = wrapper.findAll('button').find(button => button.text() === 'Save')!
    await accept.trigger('click')
    await flushPromises()
    expect(save).toHaveBeenCalledWith(expect.objectContaining({ defaultPath: 'photo.png' }))
    expect(invoke).toHaveBeenCalledWith('invoke_device_transfer', { peerId: device.id, action: { kind: 'acceptIncomingFile', destinationPath: 'D:\\received.png' } })
  })

  it('shows a waiting incoming offer instead of starting an outgoing send', async () => {
    vi.mocked(invoke).mockResolvedValue({ ...transferState(), incomingRequest: device })
    const wrapper = panel(false)
    await flushPromises()
    expect(wrapper.text()).toContain('photo.png')
    expect(open).not.toHaveBeenCalled()
    expect(actions()).toHaveLength(0)
  })

  it('handles an offer arriving while the outgoing picker is open without sending into it', async () => {
    let picked = false
    vi.mocked(open).mockImplementation(async () => { picked = true; return 'C:\\photo.png' })
    vi.mocked(invoke).mockImplementation(async command => {
      if (command === 'get_device_transfer_target') return target
      return { ...outgoingState(), incomingFile: picked ? transferState().incomingFile : null, incomingRequest: picked ? device : null }
    })
    const wrapper = panel(false)
    await flushPromises()
    await wrapper.get('.transfer-drop-zone').trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('Receive photo.png')
    expect(wrapper.text()).toContain('Queued')
    expect(actions()).toHaveLength(0)
  })

  it('shows recipient acceptance separately and queues additional drops', async () => {
    let started = false
    vi.mocked(open).mockResolvedValue('C:\\photo.png')
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === 'get_device_transfer_target') return target
      if (command === 'invoke_device_transfer' && (args as { action: { kind: string } }).action.kind === 'sendFile') started = true
      return { ...outgoingState(), startedFileId: started ? '1' : undefined, outgoingId: started ? '1' : null, transfer: started ? { name: 'photo.png', completed: 0, total: 1024, receiving: false, phase: 'WaitingAcceptance' } : null }
    })
    const wrapper = panel(false)
    await flushPromises()
    await wrapper.get('.transfer-drop-zone').trigger('click')
    await flushPromises()
    expect(wrapper.text()).toContain('Waiting for the recipient')
    expect(wrapper.text()).toContain('0 B / 1 KB')
    expect(wrapper.text()).not.toContain('Connected')
    dropHandler({ payload: { type: 'drop', paths: ['C:\\second.txt'], position: new PhysicalPosition(150, 150) } })
    await flushPromises()
    expect(actions()).toHaveLength(1)
    expect(wrapper.text()).toContain('second.txt')
    expect(wrapper.get('footer button:last-child').text()).toBe('Cancel sending')
    await wrapper.get('footer button:last-child').trigger('click')
    await vi.advanceTimersByTimeAsync(2000)
    expect(actions()).toHaveLength(2)
    expect(actions()[1][1]).toEqual({ peerId: device.id, action: { kind: 'disconnect' } })
    expect(wrapper.emitted('close')).toHaveLength(1)
  })

  it('lets the title bar cancel a running send without starting the next file', async () => {
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === 'get_device_transfer_target') return target
      if (!args) return outgoingState()
      return { ...outgoingState(), startedFileId: '1', outgoingId: '1',
        transfer: { name: 'a.png', completed: 50, total: 100, receiving: false, phase: 'Transferring' } }
    })
    const wrapper = panel(false, ['D:/a.png', 'D:/b.pdf'])
    await flushPromises()
    await vi.advanceTimersByTimeAsync(500)
    expect(wrapper.get('progress').attributes('value')).toBe('50')
    await wrapper.get('.modal-x').trigger('click')
    await vi.advanceTimersByTimeAsync(2000)
    expect(invoke).not.toHaveBeenCalledWith('quick_transfer_feedback', { phase: 'success' })
    expect(actions()).toHaveLength(2)
    expect(actions()[1][1]).toEqual({ peerId: device.id, action: { kind: 'disconnect' } })
    expect(wrapper.emitted('close')).toHaveLength(1)
  })

  it('formats receiving progress with automatic units', async () => {
    vi.mocked(invoke).mockResolvedValue({
      ...outgoingState(),
      transfer: { name: 'photo.png', completed: 1536 * 1024, total: 20 * 1024 ** 2, receiving: true, phase: 'Transferring' },
    })
    const wrapper = panel(true)
    await flushPromises()
    expect(wrapper.text()).toContain('1.5 MB / 20 MB')
    expect(wrapper.text()).not.toContain('字节')
    expect(wrapper.get('progress').attributes('value')).toBe(String(1536 * 1024))
    expect(wrapper.get('progress').attributes('max')).toBe(String(20 * 1024 ** 2))
  })

  it('shows success for a completed outgoing file', async () => {
    let started = false
    vi.mocked(open).mockResolvedValue('C:\\photo.png')
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === 'get_device_transfer_target') return target
      if (command === 'invoke_device_transfer' && (args as { action: { kind: string } }).action.kind === 'sendFile') started = true
      return { ...outgoingState(), startedFileId: started ? '1' : undefined,
        outgoingResult: started ? { id: '1', error: null } : null, lastError: 'stale connection detail' }
    })
    const wrapper = panel(false)
    await flushPromises()
    await wrapper.get('.transfer-drop-zone').trigger('click')
    await flushPromises()
    await vi.advanceTimersByTimeAsync(500)
    expect(wrapper.get('.transfer-success').text()).toContain('Transfer successful')
    expect(wrapper.text()).not.toMatch(/Connected|stale connection detail/)
    expect(wrapper.findAll('.transfer-queue .sent')).toHaveLength(1)
  })

  it('does not send if the picker resolves after unmounting and stops native listening', async () => {
    mockOutgoing()
    let resolvePicker!: (path: string) => void
    vi.mocked(open).mockImplementation(() => new Promise(resolve => { resolvePicker = resolve }))
    const wrapper = panel(false)
    await flushPromises()
    await wrapper.get('.transfer-drop-zone').trigger('click')
    wrapper.unmount()
    resolvePicker('C:\\late.png')
    await flushPromises()
    expect(actions()).toHaveLength(0)
    expect(native.cleanup).toHaveBeenCalledTimes(1)
  })

  it('cleans up a native listener whose registration resolves after unmounting', async () => {
    mockOutgoing()
    let resolveListen!: (cleanup: () => void) => void
    native.listen.mockImplementation(() => new Promise(resolve => { resolveListen = resolve }))
    const wrapper = panel(false)
    await flushPromises()
    wrapper.unmount()
    resolveListen(native.cleanup)
    await flushPromises()
    expect(native.cleanup).toHaveBeenCalledTimes(1)
  })
})
