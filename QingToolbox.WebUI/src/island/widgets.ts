export const brands = {
  codex: ['Codex', 0xb69cff], claude: ['Claude', 0xffa47d], gemini: ['Gemini', 0x69ead2],
  deepseek: ['DeepSeek', 0x65bdf5], phone: ['手机', 0x69ead2],
} as const
export interface Widget {
  mode: string; name: string; label: string; color: number; size: number; thickness: number
  center: string; percent: number | null; stale: boolean
  amount?: string | null
}
export function widgets(body: string, values: Record<string, string | null>): Widget[] | undefined {
  const [head, ...options] = body.split('|')
  const match = /^(icon|ring|card)\.(codex|claude|gemini|deepseek|devices)(.*)$/.exec(head)
  if (!match) return
  const [, mode, provider, suffix] = match
  const name = provider === 'devices' ? 'phone' : provider as keyof typeof brands
  if (mode === 'icon' ? suffix || name === 'phone' : name === 'phone' ? suffix !== '.battery'
    : suffix !== '.remaining' && !(name === 'codex' && ['.primary.remaining', '.secondary.remaining'].includes(suffix))) return
  const [title, color] = brands[name]
  const label = title + (suffix === '.primary.remaining' ? ' 主' : suffix === '.secondary.remaining' ? ' 次' : '')
  const data: Widget = { mode, name, label, color, center: 'auto', size: 0, thickness: 0, stale: false, percent: null }
  let hide = false, custom = false
  for (const option of options) {
    const index = option.indexOf('=')
    const k = index < 0 ? option : option.slice(0, index)
    const v = index < 0 ? 'true' : option.slice(index + 1)
    if (k === 'color' && /^#[0-9a-f]{6}$/i.test(v)) data.color = parseInt(v.slice(1), 16)
    else if ((k === 'size' || k === 'thickness') && /^\d+$/.test(v) && +v <= 255)
      data[k] = k === 'size' ? Math.min(80, Math.max(12, +v)) : Math.min(6, Math.max(1, +v))
    else if (k === 'center' && ['auto', 'icon', 'percent'].includes(v)) data.center = v
    else if (k === 'label') { custom = true; data.label = Array.from(v).slice(0, 16).join('') }
    else if (k === 'hideEmpty' && ['true', 'false'].includes(v)) hide = v === 'true'
    else return
  }
  if (mode === 'icon') return [data]
  const items: Widget[] = []
  for (let i = 0; i < 16; i++) {
    const phone = name === 'phone' ? values[`devices.phone.${i}.name`] : null
    if (i && phone == null) break
    const raw = values[phone == null ? provider + suffix : `devices.phone.${i}.battery`]
    const item = { ...data }
    if (phone != null && !custom) item.label = Array.from(phone).slice(0, 16).join('')
    const metric = /^(\d+)%(（缓存）| 充电中)?$/.exec(raw ?? '')
    if (metric && +metric[1] <= 100) { item.percent = +metric[1]; item.stale = metric[2] === '（缓存）' }
    if (name === 'deepseek' && values['deepseek.balance']) {
      item.amount = values['deepseek.balance'].replace(/（缓存）$/, '')
      item.stale = values['deepseek.balance'].endsWith('（缓存）')
    }
    if (!hide || item.percent != null || item.amount) items.push(item)
  }
  return items
}
