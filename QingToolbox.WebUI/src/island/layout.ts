import { widgets } from './widgets'

export const layouts = [
  { name: '日常', customText: '{icon.clock} {time}{space}{ring.devices.battery|hideEmpty}', peekText: '{date} · 周{weekday}', expandedText: '{card.devices.battery|hideEmpty}\n{devices.list}' },
  { name: '编程', customText: '{time}{space}{ring.codex.remaining}', peekText: '{codex.state|状态未知}{space}{codex.remaining|暂无额度}', expandedText: '{card.codex.primary.remaining}{card.codex.secondary.remaining}\n主额度重置{space}{codex.primary.reset|—}\n次额度重置{space}{codex.secondary.reset|—}' },
  { name: '设备', customText: '{ring.devices.battery|hideEmpty}{space}在线 {devices.online}', peekText: '{devices.battery|暂无电量}', expandedText: '{card.devices.battery|hideEmpty}\n{devices.list}' },
  { name: '专注', customText: '{icon.clock} {time}{space}{countdown|待计时}', peekText: '{task|暂无任务}', expandedText: '**{date}**\n计时器{space}{stopwatch|—}\n倒计时{space}{countdown|—}' },
]

// Keep escaped braces, code and formatted spans intact when rearranging the row.
export function pieces(source: string) {
  const parts: string[] = []
  const token = /\\[\s\S]|\{\{|\}\}|(`|\*{1,3}|_{1,3}|~~).+?\1|\{[^{}\n]*\}|\n/g
  let start = 0
  for (const m of source.matchAll(token)) {
    if (m.index > start) parts.push(source.slice(start, m.index))
    parts.push(m[0])
    start = m.index + m[0].length
  }
  if (start < source.length) parts.push(source.slice(start))
  return parts
}

export function describe(raw: string, labels: Record<string,string>) {
  if (raw === '\n') return '↵ 换行'
  if (!raw.trim()) return '间距'
  if (!raw.startsWith('{') || !raw.endsWith('}')) return raw
  const body = raw.slice(1,-1)
  const key = body.split('|')[0]
  const metric = widgets(body, {})?.[0] ?? widgets(key, {})?.[0]
  if (metric) return metric.label + (metric.mode === 'icon' ? ' 图标' : metric.mode === 'card' ? ' 卡片' : ' 圆环')
  return labels[key] || raw
}

export function option(raw: string, key: string, value: string) {
  const [head, ...tail] = raw.slice(1,-1).split('|')
  const rest = tail.filter(entry => entry.split('=')[0] !== key)
  if (value) rest.push(key + '=' + value)
  return '{' + [head, ...rest].join('|') + '}'
}
