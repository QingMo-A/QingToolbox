import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { invoke } from '@tauri-apps/api/core'
import InfoPopupSurface from './InfoPopupSurface.vue'
import { verificationCode } from './code'

const events = vi.hoisted(() => ({ changed: (() => {}) as () => void, unlisten: vi.fn() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async (_name: string, changed: () => void) => {
  events.changed = changed
  return events.unlisten
}) }))

type Item = { id: string; deviceName: string; appName: string; title: string; body: string; sourceDevice?: string }
const message = (id: string, body = 'Hello'): Item => ({ id, deviceName: 'Phone', appName: 'Messages', title: `Title ${id}`, body })
let items: Item[]
let wrapper: VueWrapper | null = null
const stack = () => (items.length ? { items, corner: 'rightTop', dismissSeconds: 15, animation: true, durationMs: 380, insetX: 16, insetY: 16, cardWidth: 360 } : null)
const calls = (command: string) => vi.mocked(invoke).mock.calls.filter(([name]) => name === command)
const dismissed = () => calls('dismiss_info_popup_item').map(([, args]) => (args as { id: string }).id)
const titles = () => wrapper!.findAll('.info-stack-slot').map(slot => slot.get('.q-info-popup-title').text())
const slot = (id: string) => wrapper!.get(`.info-stack-slot[data-id="${id}"]`)
const counting = (id: string) => (slot(id).get('.q-info-popup-ring-fill').element as HTMLElement).style.animationPlayState

async function show(...ids: string[]) {
  items = ids.map(id => message(id))
  wrapper = mount(InfoPopupSurface)
  await flushPromises()
  await vi.advanceTimersByTimeAsync(50)
}

describe('notification stack surface', () => {
  beforeEach(() => {
    vi.useFakeTimers(); vi.mocked(invoke).mockReset(); events.unlisten.mockClear()
    items = []
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command === 'get_info_popup_appearance') return { appearancePreset: 'qing-default', theme: 'light', language: 'zh-CN' }
      if (command === 'get_info_popup_state') return stack()
      if (command === 'dismiss_info_popup_item') items = items.filter(item => item.id !== (args as { id: string }).id)
      return undefined
    })
  })
  afterEach(() => { wrapper?.unmount(); wrapper = null; vi.useRealTimers() })

  it('only offers filtering for a forwarded item and holds its countdown', async () => {
    await show('local')
    await slot('local').trigger('contextmenu')
    expect(wrapper!.find('[role=menu]').exists()).toBe(false)
    items.push({ ...message('forwarded'), sourceDevice: 'test' })
    events.changed()
    await flushPromises()
    await vi.advanceTimersByTimeAsync(50)
    await slot('forwarded').trigger('contextmenu', { clientY: 24 })
    expect(wrapper!.get('[role=menu]').text()).toContain('Messages')
    expect(counting('forwarded')).toBe('paused')
    await wrapper!.findAll('[role=menuitem]')[2].trigger('click')
    await flushPromises()
    expect(invoke).toHaveBeenCalledWith('filter_popup', { id: 'forwarded', mode: 'app' })
  })

  it('shows the newest first, three in full, and tucks older ones behind a count', async () => {
    await show('one', 'two', 'three', 'four')
    expect(titles()).toEqual(['Title four', 'Title three', 'Title two', 'Title one'])
    expect(slot('one').attributes('style')).toContain('opacity: 0')
    expect(wrapper!.findAll('.info-stack-plate')).toHaveLength(1)
    expect(wrapper!.get('.info-stack-chip:not(.is-quiet)').text()).toBe('还有 1 条')
    const hit = calls('set_info_popup_hit_region').at(-1)![1] as { rects: unknown[]; capture: boolean }
    expect(hit.capture).toBe(false)
    expect(hit.rects.length).toBeGreaterThanOrEqual(3)
  })

  it('counts down only cards in full view and promotes a tucked card when one leaves', async () => {
    await show('one', 'two', 'three', 'four')
    expect(counting('four')).toBe('running')
    expect(counting('one')).toBe('paused')
    await vi.advanceTimersByTimeAsync(15_000)
    await vi.advanceTimersByTimeAsync(1_000)
    expect(dismissed().sort()).toEqual(['four', 'three', 'two'])
    events.changed(); await flushPromises()
    expect(counting('one')).toBe('running')
    await vi.advanceTimersByTimeAsync(16_000)
    expect(dismissed()).toContain('one')
  })

  it('holds every timer while the stack is hovered and resumes the remaining time', async () => {
    await show('one', 'two')
    await vi.advanceTimersByTimeAsync(5_000)
    await slot('two').trigger('pointerenter')
    expect(counting('one')).toBe('paused')
    expect(wrapper!.get('.info-stack-chip.is-quiet').classes()).toContain('is-shown')
    await vi.advanceTimersByTimeAsync(60_000)
    expect(dismissed()).toEqual([])
    await slot('two').trigger('pointerleave')
    await vi.advanceTimersByTimeAsync(200 + 9_000)
    expect(dismissed()).toEqual([])
    await vi.advanceTimersByTimeAsync(2_000)
    expect(dismissed().sort()).toEqual(['one', 'two'])
  })

  it('dismisses after the exit, and a card the host dropped leaves without a dismiss', async () => {
    await show('one', 'two')
    await slot('two').get('.q-info-popup-close').trigger('click')
    expect(dismissed()).toEqual([])
    await vi.advanceTimersByTimeAsync(400)
    expect(dismissed()).toEqual(['two'])
    items = []
    events.changed(); await flushPromises()
    expect(wrapper!.findAll('.info-stack-slot')).toHaveLength(0)
    expect(dismissed()).toEqual(['two'])
  })

  it('clears all at once and copies a one-time code through the host', async () => {
    items = [message('otp', '您的验证码为 482913，5 分钟内有效。'), message('other')]
    wrapper = mount(InfoPopupSurface)
    await flushPromises()
    await slot('otp').get('.q-info-popup-code').trigger('click')
    await flushPromises()
    expect(calls('copy_info_popup_text').at(-1)![1]).toEqual({ id: 'otp', text: '482913' })
    expect(slot('otp').get('.q-info-popup-code').text()).toContain('已复制')
    await slot('otp').trigger('pointerenter')
    await wrapper.get('.info-stack-chip.is-quiet').trigger('click')
    await vi.advanceTimersByTimeAsync(600)
    expect(dismissed().sort()).toEqual(['other', 'otp'])
  })

  it('cleans up listeners and timers when the window closes', async () => {
    await show('one')
    wrapper!.unmount(); wrapper = null
    await vi.advanceTimersByTimeAsync(30_000)
    expect(dismissed()).toEqual([])
    expect(events.unlisten).toHaveBeenCalledOnce()
  })
})

describe('one-time codes', () => {
  it('finds the code next to its keyword, not an earlier number', () => {
    expect(verificationCode('【招商银行】您的验证码为 482913，5 分钟内有效。')).toBe('482913')
    expect(verificationCode('2026 年活动：验证码 7731')).toBe('7731')
    expect(verificationCode('Your verification code is G-7731.')).toBe('7731')
    expect(verificationCode('123456 is your Steam code')).toBe('123456')
    expect(verificationCode('Use code A1B2C3 to sign in')).toBe('A1B2C3')
  })

  it('stays quiet without a keyword or a short digit token', () => {
    expect(verificationCode('Meeting at 1930 in room 2')).toBeNull()
    expect(verificationCode('验证码已发送，请查收')).toBeNull()
    expect(verificationCode('Order 1234567890 shipped, code inside')).toBeNull()
  })
})
