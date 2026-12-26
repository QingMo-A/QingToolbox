import { mount } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import FloatingBadge from './FloatingBadge.vue'

const invoke = vi.hoisted(() => vi.fn(async () => undefined))
const events = vi.hoisted(() => new Map<string, (event: { payload: unknown }) => void>())
const unlisten = vi.hoisted(() => vi.fn())
vi.mock('@tauri-apps/api/core', () => ({ invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async (event, callback) => { events.set(event, callback); return unlisten }) }))

describe('FloatingBadge', () => {
  beforeEach(() => {
    invoke.mockClear(); events.clear(); unlisten.mockClear()
    vi.stubGlobal('matchMedia', vi.fn(() => ({ matches: false })))
    vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => window.setTimeout(() => callback(performance.now()), 0))
    vi.stubGlobal('cancelAnimationFrame', (id: number) => window.clearTimeout(id))
  })
  afterEach(() => vi.unstubAllGlobals())

  it('draws a temporary check without opening the main window', async () => {
    const wrapper = mount(FloatingBadge)
    await vi.waitFor(() => expect(events.has('badge:transfer')).toBe(true))
    vi.useFakeTimers()
    try {
      const update = events.get('badge:transfer')!
      update({ payload: 'sending' })
      await wrapper.vm.$nextTick()
      expect(wrapper.find('.transfer-indicator.sending').exists()).toBe(true)
      update({ payload: 'success' })
      await wrapper.vm.$nextTick()
      expect(wrapper.find('.transfer-indicator.success path').exists()).toBe(true)
      await vi.advanceTimersByTimeAsync(1800)
      expect(wrapper.find('.transfer-indicator').exists()).toBe(false)
      expect(invoke).not.toHaveBeenCalledWith('show_main_from_floating_badge')
    } finally { wrapper.unmount(); vi.useRealTimers() }
  })

  it('shows the hovered device on a scrolled page, then restores the icon', async () => {
    const wrapper = mount(FloatingBadge)
    await vi.waitFor(() => expect(events.has('badge:targets')).toBe(true))
    events.get('badge:targets')!({payload:{items:[{id:'5', name:'Phone',platform:'android',intimate:true}],first:4,total:5,hover:4,up:true}})
    await wrapper.vm.$nextTick()
    expect(wrapper.get('.drop-tray.up .drop-row.hot').text()).toContain('Phone')
    expect(wrapper.text()).toContain('松开发送')
    events.get('badge:targets')!({payload:null})
    await wrapper.vm.$nextTick()
    expect(wrapper.find('.floating-badge').exists()).toBe(true)
    wrapper.unmount()
  })

  it('restores the main window on an undragged pointer release', async () => {
    const wrapper = mount(FloatingBadge)
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('prepare_floating_badge_window'))
    wrapper.get('button').element.dispatchEvent(new PointerEvent('pointerdown', { button: 0, screenX: 20, screenY: 20 }))
    window.dispatchEvent(new PointerEvent('pointerup'))
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('show_main_from_floating_badge'))
    wrapper.unmount()
  })

  it('leans on native motion and rebounds once without opening the main window', async () => {
    const wrapper = mount(FloatingBadge)
    await vi.waitFor(() => expect(events.has('badge:motion')).toBe(true))
    const button = wrapper.get('button').element
    const animate = vi.fn()
    Object.defineProperty(button, 'animate', { value: animate })
    button.dispatchEvent(new PointerEvent('pointerdown', { button: 0, screenX: 20 }))
    window.dispatchEvent(new PointerEvent('pointermove', { screenX: 35 }))
    events.get('badge:motion')!({payload: 1})
    await wrapper.vm.$nextTick()
    expect(button.style.getPropertyValue('--tilt')).toMatch(/^-/)
    events.get('badge:motion')!({payload: null})
    window.dispatchEvent(new PointerEvent('pointerup'))
    await wrapper.vm.$nextTick()
    expect(button.classList.contains('dragging')).toBe(false)
    expect(animate).toHaveBeenCalledTimes(1)
    expect(invoke).not.toHaveBeenCalledWith('show_main_from_floating_badge')
    wrapper.unmount()
  })

  it('starts native dragging without restoring after crossing the threshold', async () => {
    const wrapper = mount(FloatingBadge)
    wrapper.get('button').element.dispatchEvent(new PointerEvent('pointerdown', { button: 0, screenX: 20, screenY: 20 }))
    window.dispatchEvent(new PointerEvent('pointermove', { screenX: 30, screenY: 30 }))
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('start_floating_badge_drag'))
    expect(invoke).not.toHaveBeenCalledWith('show_main_from_floating_badge')
    wrapper.unmount()
  })

  it('registers listeners before readiness and acknowledges painted badge frames', async () => {
    const wrapper = mount(FloatingBadge)
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('prepare_floating_badge_window'))
    expect([...events.keys()]).toEqual(['badge:motion', 'badge:targets', 'badge:transfer', 'floating-badge:prepare', 'floating-badge:arrived'])
    events.get('floating-badge:prepare')!({ payload: { generation: 4 } })
    expect(invoke).not.toHaveBeenCalledWith('acknowledge_floating_badge_presentation', expect.anything())
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('acknowledge_floating_badge_presentation', { generation: 4, animate: true }))
    wrapper.unmount()
    expect(unlisten).toHaveBeenCalledTimes(5)
  })

  it('pulses only the current arrival and respects reduced motion', async () => {
    const wrapper = mount(FloatingBadge)
    const cancel = vi.fn()
    const animate = vi.fn(() => ({ cancel }))
    Object.defineProperty(wrapper.get('button').element, 'animate', { value: animate })
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('prepare_floating_badge_window'))
    events.get('floating-badge:prepare')!({ payload: { generation: 5 } })
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('acknowledge_floating_badge_presentation', { generation: 5, animate: true }))
    events.get('floating-badge:arrived')!({ payload: { generation: 4, animate: true } })
    expect(animate).not.toHaveBeenCalled()
    events.get('floating-badge:arrived')!({ payload: { generation: 5, animate: true } })
    expect(animate).toHaveBeenCalledTimes(1)
    vi.stubGlobal('matchMedia', () => ({ matches: true }))
    events.get('floating-badge:prepare')!({ payload: { generation: 6 } })
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('acknowledge_floating_badge_presentation', { generation: 6, animate: false }))
    events.get('floating-badge:arrived')!({ payload: { generation: 6, animate: true } })
    expect(animate).toHaveBeenCalledTimes(1)
    wrapper.unmount()
  })
})
