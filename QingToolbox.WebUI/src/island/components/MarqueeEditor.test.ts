import { mount } from '@vue/test-utils'
import { expect, it } from 'vitest'
import MarqueeEditor from './MarqueeEditor.vue'

const value = { brightness: 100, thickness: 100, inset: 0, colors: [0x555555], custom: [0x555555] }

it('previews a dimmer band, then saves on release', async () => {
  const editor = mount(MarqueeEditor, { props: { value, busy: false } })
  const slider = editor.findAll('input[type=range]')[1]
  ;(slider.element as HTMLInputElement).value = '55'
  await slider.trigger('input')
  expect(editor.emitted('preview')?.[0]).toEqual([{ ...value, brightness: 55 }])
  expect(editor.emitted('save')).toBeUndefined()
  await slider.trigger('change')
  expect(editor.emitted('save')?.[0]).toEqual([{ ...value, brightness: 55 }])
})

it('keeps custom colors across presets and cannot remove the final color', async () => {
  const editor = mount(MarqueeEditor, { props: { value, busy: false } })
  expect(editor.get('.stops button').attributes('disabled')).toBeDefined()
  await editor.findAll('.choices button')[1].trigger('click')
  expect(editor.emitted('save')?.[0]).toEqual([{ ...value, colors: [0x398aff,0x34edd3,0x93ffab,0x26d6ff] }])
  await editor.get('.choices button:last-child').trigger('click')
  expect(editor.emitted('save')?.[1]).toEqual([value])
})
