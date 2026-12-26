import { describe,it,expect } from 'vitest'
import { eventShortcut,shortcutError,resolveShortcut } from './shortcuts'
import { defaults } from './model'
const event=(key:string,code:string,ctrlKey=false,shiftKey=false,altKey=false)=>({key,code,ctrlKey,shiftKey,altKey,metaKey:false,isComposing:false})
describe('local drawing shortcuts',()=>{
 it('normalizes physical letter keys and modifiers',()=>{expect(eventShortcut(event('b','KeyB'))).toBe('B');expect(eventShortcut(event('B','KeyB',true,true))).toBe('Ctrl+Shift+B')})
 it('reserves Alt for color sampling and ignores modifiers on their own',()=>{expect(eventShortcut(event('b','KeyB',false,false,true))).toBeNull();expect(eventShortcut(event('Control','ControlLeft',true))).toBeNull()})
 it('rejects duplicates and recovery/browser combinations',()=>{expect(shortcutError('pen','L',defaults.shortcuts)).toContain('直线');expect(shortcutError('pen','Ctrl+Shift+D',defaults.shortcuts)).not.toBe('');expect(shortcutError('pen','Ctrl+B',defaults.shortcuts)).toBe('')})
 it('dispatches configured tools, not stale default keys',()=>{const s={...defaults,shortcuts:{...defaults.shortcuts,pen:'Ctrl+B'}};expect(resolveShortcut(s,event('b','KeyB',true) as KeyboardEvent)).toBe('pen');expect(resolveShortcut(s,event('b','KeyB') as KeyboardEvent)).toBeUndefined();expect(resolveShortcut(s,event('G','KeyG') as KeyboardEvent)).toBe('bucket')})
})
