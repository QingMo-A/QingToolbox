import { expect, it } from 'vitest'
import { mount } from '@vue/test-utils'
import LayoutEditor from './components/LayoutEditor.vue'
import { layouts, pieces } from './layout'

it('round trips presets, markup and escaped syntax', () => {
  const markup = '**{time}**{space}`{date}`\\{time}'
  expect(pieces(markup)).toEqual(['**{time}**','{space}','`{date}`','\\{','time}'])
  for (const layout of layouts) for (const text of Object.values(layout)) expect(pieces(text).join('')).toBe(text)
})
const editor = (source: string) => mount(LayoutEditor, { props: { source, labels: { time: '时间' }, busy: false, expanded: true } })
it('edits only the selected metric and keeps zero-data visibility and options', async () => {
  const source = '{time}{card.codex.remaining|hideEmpty|label=测试}'
  const wrapper = editor(source)
  await wrapper.findAll('.track button')[1].trigger('click')
  await wrapper.get('input[type=color]').setValue('#112233')
  expect(wrapper.emitted('change')?.[0]).toEqual(['{time}{card.codex.remaining|hideEmpty|label=测试|color=#112233}'])
  await wrapper.get('input[type=checkbox]').setValue(false)
  expect(wrapper.emitted('change')?.at(-1)).toEqual(['{time}{card.codex.remaining|label=测试}'])
})
it('moves a complete token and removes the selected item', async () => {
  const wrapper = editor('{time}{date}')
  const [first, last] = wrapper.findAll('.track button')
  await first.trigger('dragstart')
  await last.trigger('drop')
  expect(wrapper.emitted('change')?.[0]).toEqual(['{date}{time}'])
  await wrapper.setProps({source:'{date}{time}'})
  await wrapper.findAll('button').find(b => b.text() === '移除')!.trigger('click')
  expect(wrapper.emitted('change')?.[1]).toEqual(['{date}'])
})
it('refuses to truncate a full template', async () => {
  const wrapper = editor('a'.repeat(1024))
  await wrapper.get('button').trigger('click')
  expect(wrapper.emitted('change')).toBeUndefined()
  expect(wrapper.text()).toContain('超过 1024')
})
