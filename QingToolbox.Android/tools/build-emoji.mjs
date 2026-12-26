// node tools/build-emoji.mjs emoji-test.txt (Unicode Emoji 17.0)
import { readFileSync, writeFileSync } from 'node:fs'
import { createHash } from 'node:crypto'
const data = readFileSync(process.argv[2])
if (createHash('sha256').update(data).digest('hex') !== '1d8a944f88d7952f7ef7c5167fef3c67995bcae24543949710231b03a201acda')
  throw Error('Unexpected emoji-test revision')
let group, sub
const categories = {
  'Smileys & Emotion':'表情', 'People & Body':'人物', 'Animals & Nature':'自然',
  'Food & Drink':'美食','Travel & Places':'旅行','Activities':'活动',
  'Objects':'物品','Symbols':'标志','Flags':'旗帜'
}
const pages = new Map()
for (const line of data.toString().split(/\r?\n/)) {
  if (line.startsWith('# group: ')) group = categories[line.slice(9)]
  if (line.startsWith('# subgroup: ')) sub = line.slice(12)
  if (!line.includes('; fully-qualified')) continue
  const points = line.split(';')[0].trim().split(/ +/).map(p=>parseInt(p,16))
  const text = String.fromCodePoint(...points)
  const title = sub.startsWith('hand') || sub === 'body-parts' ? '手势' :
      sub === 'heart' || sub === 'emotion' ? '心情' :
      sub === 'person-role' ? '职业' : sub === 'family' ? '家庭' :
      sub === 'person-sport' ? '运动' : group
  if (!title) throw Error(line)
  if (!pages.has(title)) pages.set(title, [[],[]])
  pages.get(title)[Number(points.some(p=>p>=0x1f3fb && p<=0x1f3ff))].push(text)
}
const rows = Array.from(pages, ([title, groups])=>[title,...groups.flat()].join(' '))
console.log(rows.map(r=>[r.split(' ')[0], r.split(' ').length-1]))
writeFileSync(new URL('../app/src/main/assets/emoji.txt',import.meta.url),rows.join('\n')+'\n')
