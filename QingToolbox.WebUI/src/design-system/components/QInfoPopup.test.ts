import { describe, expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import QInfoPopup from './QInfoPopup.vue'

const card = { deviceName: 'Phone', appName: 'Messages', title: 'Title', label: 'Body', closeLabel: 'Dismiss' }
const fill = (wrapper: ReturnType<typeof mount>) =>
  (wrapper.get('.q-info-popup-ring-fill').element as HTMLElement).style

describe('QInfoPopup', () => {
  it('renders every message field as text', () => {
    const wrapper = mount(QInfoPopup, { props: { ...card, title: '<code>', label: '<script>alert(1)</script>' } })
    expect(wrapper.get('.q-info-popup-device').text()).toBe('Phone')
    expect(wrapper.get('.q-info-popup-app').text()).toBe('Messages')
    expect(wrapper.get('.q-info-popup-title').text()).toBe('<code>')
    expect(wrapper.get('.q-info-popup-label').text()).toBe('<script>alert(1)</script>')
    expect(wrapper.html()).not.toContain('<script>alert(1)</script>')
    expect(wrapper.get('.q-info-popup-mark').text()).toBe('M')
  })

  it('marks module messages with the module, not the "模块 · id" channel', () => {
    const wrapper = mount(QInfoPopup, { props: { ...card, deviceName: 'qing convert', appName: '模块 · qing.convert' } })
    expect(wrapper.get('.q-info-popup-mark').text()).toBe('Q')
  })

  it('closes, copies the whole message and copies a detected code', async () => {
    const wrapper = mount(QInfoPopup, { props: { ...card, copyLabel: 'Copy', code: '482913', codeLabel: 'Copy code', copiedLabel: 'Copied' } })
    await wrapper.get('.q-info-popup-close').trigger('click')
    expect(wrapper.emitted('close')).toHaveLength(1)
    await wrapper.get('.q-info-popup-copy').trigger('click')
    await wrapper.get('.q-info-popup-code').trigger('click')
    expect(wrapper.emitted('copy')).toEqual([['Title\nBody'], ['482913']])
    expect(wrapper.get('.q-info-popup-code').text()).toBe('Copy code482913')
    await wrapper.setProps({ copied: true })
    expect(wrapper.get('.q-info-popup-code').text()).toBe('Copied482913')
  })

  it('drains the close ring over the display time and holds it with the timer', async () => {
    const wrapper = mount(QInfoPopup, { props: { ...card, countdownMs: 15_000 } })
    expect(fill(wrapper).animationDuration).toBe('15000ms')
    expect(fill(wrapper).animationPlayState).toBe('running')
    await wrapper.setProps({ countdownPaused: true })
    expect(fill(wrapper).animationPlayState).toBe('paused')
  })

  it('omits the ring when there is no display time', () => {
    for (const countdownMs of [undefined, 0]) {
      const wrapper = mount(QInfoPopup, { props: { ...card, countdownMs } })
      expect(wrapper.find('.q-info-popup-ring').exists()).toBe(false)
      expect(wrapper.find('.q-info-popup-close').exists()).toBe(true)
    }
  })
})
