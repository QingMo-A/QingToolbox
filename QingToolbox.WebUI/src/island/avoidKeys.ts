const names: Record<number,string> = {
  8:'Backspace',9:'Tab',13:'Enter',16:'Shift',17:'Ctrl',18:'Alt',32:'Space',
  33:'Page Up',34:'Page Down',35:'End',36:'Home',37:'←',38:'↑',39:'→',40:'↓',
  45:'Insert',46:'Delete',91:'Win',106:'Num *',107:'Num +',109:'Num -',110:'Num .',111:'Num /',
  186:';',187:'=',188:',',189:'-',190:'.',191:'/',192:'`',219:'[',220:'\\',221:']',222:"'",
}
function keyName(k: number) {
  if (k >= 112 && k <= 135) return 'F' + (k - 111)
  if (k >= 96 && k <= 105) return 'Num ' + (k - 96)
  if (k >= 48 && k <= 57 || k >= 65 && k <= 90) return String.fromCharCode(k)
  return names[k]
}
export function chordName(keys: number[]) {
  const order = [17,18,16,91]
  return [...order.filter(k => keys.includes(k)), ...keys.filter(k => !order.includes(k))].map(keyName).join(' + ')
}
export function chordFor(e: KeyboardEvent) {
  const keys = [e.ctrlKey && 17, e.altKey && 18, e.shiftKey && 16, e.metaKey && 91].filter((k): k is number => !!k)
  const k = e.keyCode === 92 ? 91 : e.keyCode
  if (!keyName(k)) return []
  if (!keys.includes(k)) keys.push(k)
  return keys
}
