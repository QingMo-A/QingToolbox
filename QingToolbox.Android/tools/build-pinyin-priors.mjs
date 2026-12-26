// Usage: node tools/build-pinyin-priors.mjs path/to/jieba/dict.txt
// Same MIT-licensed data as qing-pinyin.txt. No runtime download.
import { readFileSync, writeFileSync } from 'node:fs'
import { createHash } from 'node:crypto'

const dict = readFileSync(process.argv[2])
if (createHash('sha256').update(dict).digest('hex') !== '7197c3211ddd98962b036cdf40324d1ea2bfaa12bd028e68faa70111a88e12a8')
  throw Error('Unexpected Jieba dictionary revision')
const freq = new Map(dict.toString().trim().split(/\r?\n/).map(line => {
  const [word, count] = line.split(' ')
  return [word, Number(count)]
}))
const base = new URL('../app/src/main/assets/', import.meta.url)
const rows = readFileSync(new URL('qing-pinyin.txt', base), 'utf8').trimEnd().split(/\r?\n/)
const words = rows.flatMap(row => row.split(' ').slice(1))
// One byte per token, quarter-bit precision. Prefix a digest of the token
// sequence to detect reordering independently of the checkout's line endings.
const hash = createHash('sha256').update(words.join(' ')).digest()
const weights = Buffer.from(words.map(word => Math.round(4 * Math.log2(1 + (freq.get(word) ?? 0)))))
writeFileSync(new URL('qing-pinyin.freq', base), Buffer.concat([hash, weights]))
console.log(words.length, 'tokens;', weights.filter(x => x > 0).length, 'with frequency')
