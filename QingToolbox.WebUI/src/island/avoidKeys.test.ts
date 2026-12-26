import { describe, expect, it } from 'vitest'
import { chordFor, chordName } from './avoidKeys'

describe('island hold shortcut', () => {
  it('supports standalone modifiers and both Windows keys', () => {
    expect(chordFor(new KeyboardEvent('keydown', { ctrlKey: true, keyCode: 17 }))).toEqual([17])
    expect(chordFor(new KeyboardEvent('keydown', { metaKey: true, keyCode: 92 }))).toEqual([91])
  })
  it('names a stored chord in familiar order and rejects unsupported keys', () => {
    const event = new KeyboardEvent('keydown', { ctrlKey: true, shiftKey: true, keyCode: 72 })
    expect(chordName(chordFor(event).sort((a,b) => a - b))).toBe('Ctrl + Shift + H')
    expect(chordName([18,119])).toBe('Alt + F8')
    expect(chordFor(new KeyboardEvent('keydown', { keyCode: 229 }))).toEqual([])
  })
})
