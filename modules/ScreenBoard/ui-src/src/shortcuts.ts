import { tools, type Settings } from './model'

export const actions = [...tools.map(t => ({id:t.id as string,name:t.name})), ...Object.entries({undo:'撤销',redo:'重做',clear:'清空',pass:'绘画 / 操作桌面',hide:'收起画板'}).map(([id,name])=>({id,name}))]
const reserved = new Set(['Ctrl+Shift+D','Ctrl+Shift+Z','Ctrl+R','Ctrl+Shift+R','Ctrl+W','Ctrl+F4'])
export function eventShortcut(e: Pick<KeyboardEvent,'key'|'code'|'ctrlKey'|'shiftKey'|'altKey'|'metaKey'|'isComposing'>): string | null {
  if(e.altKey||e.metaKey||e.isComposing)return null
  let key = e.code?.replace(/^Key(?=[A-Z]$)|^Digit(?=\d$)/g,'') || e.key.toUpperCase()
  if(e.code==='Space'||e.key===' ')key='Space'
  if(e.key==='Tab')key='Tab'
  if(!/^(?:[A-Z0-9]|F[1-4]|F[6-9]|F10|F11|Space|Tab)$/.test(key))return null
  return (e.ctrlKey?'Ctrl+':'')+(e.shiftKey?'Shift+':'')+key
}
export function shortcutError(action: string, key: string, assigned: Record<string,string>): string {
  if(!key)return ''
  if(reserved.has(key))return '此组合为画板返回、重做或浏览器保留键，请换一个。'
  const existing=actions.find(a=>a.id!==action&&assigned[a.id]===key)
  return existing?`已被“${existing.name}”使用，请换一个。`:''
}
export function resolveShortcut(s:Settings,e:KeyboardEvent):string|undefined {
  const key=eventShortcut(e);if(!key)return
  return actions.find(a=>s.shortcuts?.[a.id]===key)?.id ?? (key==='Ctrl+Shift+Z'?'redo':undefined)
}
export function isTyping(target: EventTarget|null):boolean {
  return target instanceof HTMLElement && (target.isContentEditable||!!target.closest('input,textarea,select,[contenteditable=true]'))
}
