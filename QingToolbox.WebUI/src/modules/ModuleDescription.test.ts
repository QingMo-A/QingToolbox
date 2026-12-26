import { afterEach, describe, expect, it, vi } from 'vitest'
import { flushPromises, mount } from '@vue/test-utils'
import { createPinia } from 'pinia'
import ModuleDescription from './ModuleDescription.vue'
import { descriptionParts, safeDescriptionUrl } from './description'
import { useToastStore } from '../app/toastStore'

afterEach(() => vi.restoreAllMocks())
describe('module introduction text', () => {
  it('supports actual, escaped and legacy /n breaks without rewriting URL paths', () => {
    expect(descriptionParts('一/n二\\n三\r\n四')).toEqual([{ text: '一\n二\n三\n四' }])
    expect(descriptionParts('https://example.com/news/note')).toEqual([{ text: 'https://example.com/news/note', url: 'https://example.com/news/note' }])
  })
  it('renders named links and bare URLs, leaving sentence punctuation outside', () => {
    expect(descriptionParts('来源 [项目](https://example.com/repo)\nhttps://example.com/news。')).toEqual([
      { text: '来源 ' }, { text: '项目', url: 'https://example.com/repo' }, { text: '\n' },
      { text: 'https://example.com/news', url: 'https://example.com/news' }, { text: '。' },
    ])
    expect(descriptionParts('(https://example.com/a_(b)).')[1].url).toBe('https://example.com/a_(b)')
  })
  it.each(['javascript:alert(1)', 'data:text/html,x', 'file:///C:/app.exe', 'codex://x', '//example.com', 'https:example.com', 'https://user:pass@example.com', 'https://example.com\0bad', 'https://example.com/a b', 'https://example.com\\file'])('never links non-web or deceptive URLs: %s', url => {
    expect(safeDescriptionUrl(url)).toBeNull()
    expect(descriptionParts(`[来源](${url})`).some(part => part.url)).toBe(false)
  })
  it('escapes HTML and opens links through the host without selecting the parent card', async () => {
    const openExternalLink = vi.fn().mockResolvedValue(undefined)
    const parent = vi.fn()
    const container = document.createElement('div')
    document.body.appendChild(container)
    container.addEventListener('click', parent)
    const wrapper = mount(ModuleDescription, { attachTo: container, props: { text: '<img src=x onerror=alert(1)>/n[项目](https://example.com/repo)' }, global: { plugins: [createPinia()], provide: { moduleClient: { openExternalLink } } } })
    expect(wrapper.find('img').exists()).toBe(false)
    expect(wrapper.text()).toContain('<img src=x onerror=alert(1)>\n项目')
    const link = wrapper.get('a')
    expect(link.attributes('href')).toBe('https://example.com/repo')
    expect(link.attributes('rel')).toContain('noopener')
    await link.trigger('click'); await flushPromises()
    expect(openExternalLink).toHaveBeenCalledWith('https://example.com/repo')
    expect(parent).not.toHaveBeenCalled()
    wrapper.unmount()
    container.remove()
  })
  it('reports browser failures without navigating the embedded WebView', async () => {
    const pinia = createPinia()
    const wrapper = mount(ModuleDescription, { props: { text: '[项目](https://example.com)' }, global: { plugins: [pinia], provide: { moduleClient: { openExternalLink: vi.fn().mockRejectedValue(new Error('offline')) } } } })
    await wrapper.get('a').trigger('click'); await flushPromises()
    expect(useToastStore(pinia).kind).toBe('error')
    expect(useToastStore(pinia).visible).toBe(true)
    wrapper.unmount()
  })
})
