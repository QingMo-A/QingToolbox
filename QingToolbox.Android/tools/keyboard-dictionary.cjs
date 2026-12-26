// npm install --ignore-scripts --omit=optional @node-rs/jieba@2.0.4 pinyin-pro@3.29.5
const fs = require('fs'), path = require('path')
const {pinyin} = require('pinyin-pro')
const assets = path.join(__dirname, '../app/src/main/assets')
const base = path.dirname(require.resolve('@node-rs/jieba'))
const words = fs.readFileSync(path.join(base,'dict.txt'),'utf8').split('\n').map(l=>l.split(' '))
    .filter(([w,f])=>/^[一-龥]{1,6}$/.test(w) && (w.length===1 || +f>=18)).sort((a,b)=>b[1]-a[1])
const groups = new Map()
function add(key,word) {
  if(!/^[a-z]+$/.test(key)) return
  if(!groups.has(key)) groups.set(key,new Set())
  groups.get(key).add(word)
}
for(const w of '你好 你们 我们 谢谢 现在 可以 早上好 晚安 没问题 我爱你 输入法 工具箱 手机 电脑 好的 知道了 在吗 哈哈 微信 拼音 中国 中文 今天 明天'.split(' ')) words.unshift([w])
for(const [w] of words) {
  const options={toneType:'none',v:true}
  add(pinyin(w,options).replaceAll(' ',''),w)
  if(w.length===1) for(const py of pinyin(w,{...options,multiple:true,type:'array'})) add(py,w)
}
const rows=[...groups].sort(([a],[b])=>a.localeCompare(b)).map(([k,set])=>k+' '+[...set].join(' '))
fs.writeFileSync(path.join(assets,'qing-pinyin.txt'),rows.join('\n'))
console.log(words.length,groups.size,rows.find(r=>r.startsWith('nihao ')))
const license = fs.readFileSync(path.join(base,'LICENSE'),'utf8')
const py = fs.readFileSync(path.join(path.dirname(require.resolve('pinyin-pro')),'../LICENSE'),'utf8')
fs.writeFileSync(path.join(assets,'third_party/qing-pinyin.txt'),
  'Dictionary: https://github.com/fxsjy/jieba\n'+license.replace(/Copyright[^\n]+/,'Copyright (c) 2013 Sun Junyi')+
  '\n@node-rs/jieba 2.0.4\n'+license+'\npinyin-pro 3.29.5\n'+py)
