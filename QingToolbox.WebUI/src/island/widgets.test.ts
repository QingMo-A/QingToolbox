import { expect, it } from 'vitest'
import { renderRich } from './richText'
import { widgets } from './widgets'

it('renders provider percentages separately from a monetary balance', () => {
  const data = { 'claude.remaining': '0%', 'gemini.remaining': '73%', 'deepseek.balance': '¥12.30（缓存）' }
  expect(widgets('card.claude.remaining', data)).toMatchObject([{ percent: 0 }])
  expect(widgets('card.gemini.remaining', data)).toMatchObject([{ percent: 73 }])
  expect(widgets('card.deepseek.remaining|hideEmpty', data)).toMatchObject([{ amount: '¥12.30', stale: true, percent: null }])
})

it('preserves 0, distinguishes missing and cached metrics', () => {
  const values = { 'codex.remaining': '0%（缓存）' }
  expect(widgets('card.codex.remaining|hideEmpty|color=#123456', values)).toMatchObject([{ percent: 0, stale: true, color: 0x123456 }])
  expect(widgets('ring.claude.remaining|hideEmpty', values)).toEqual([])
  expect(widgets('card.gemini.remaining', values)).toMatchObject([{ percent: null }])
  expect(widgets('ring.codex.remaining|size=-1', values)).toBeUndefined()
})
it('renders phone readings separately without interpreting device names as templates', () => {
  const values = { 'devices.phone.0.name': '{time}', 'devices.phone.0.battery': '81% 充电中',
    'devices.phone.1.name': 'B', 'devices.phone.1.battery': '32%' }
  expect(widgets('card.devices.battery', values)).toMatchObject([{ label: '{time}', percent: 81 }, { label: 'B', percent: 32 }])
})
it('keeps icons and cards inline with styles, escapes and the last spacer', () => {
  const [line] = renderRich('**{icon.codex}**{space}`{icon.gemini}`{space}{card.codex.secondary.remaining}', { 'codex.secondary.remaining': '46%' }, '').lines
  expect(line.left).toMatchObject([{ kind: 'widget', style: { bold: true } }, { kind: 'text', text: '{icon.gemini}' }])
  expect(line.right).toMatchObject([{ kind: 'widget', data: { percent: 46 } }])
})
