import {computed,ref,watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import type {Row} from './player'
import {directoryTracks} from './musicSearch'
import {commonsId} from './discovery'
import {capabilities,pluginWorker,callPlugin,closeSession,type LxPlugin,type LxTrack} from './lx'

export type Variant={url:string,ext:string,quality:string}
export type Song={key:string,title:string,artist:string,album:string,variants:Variant[],download:boolean,lrc:string,cover:string,lx?:LxTrack,identity?:LxTrack}
export type Source={id:string,name:string,version:string,author:string,enabled:boolean,origin:string,script:boolean,songs:Song[],plugin?:boolean,lx?:LxPlugin,searchSite?:string,includeSearch?:boolean,matchDirectory?:boolean}
type List={id:string,name:string,keys:string[]}
type Task={job:number,song:Song,variant:Variant,status:'等待中'|'下载中'|'已保存'|'失败'|'已暂停'|'已取消',bytes:number,total?:number,error?:string,path?:string}
type Document={name:string,text:string}
function clean(s:unknown,n=160){return typeof s==='string'?s.trim().slice(0,n):''}
function address(raw:string,origin:string){
  const url=new URL(raw,origin||undefined)
  if(url.protocol!=='https:'&&!(url.protocol==='http:'&&['localhost','127.0.0.1','[::1]'].includes(url.hostname))
    ||url.username||url.password||url.hash||url.href.length>4096)throw Error('请用不含账号密码的 HTTPS 直链')
  if(origin&&url.origin!==new URL(origin).origin)throw Error('远程曲库仅接受同站点的音频')
  return url
}
export function parseSource(doc:Document,origin='',id=crypto.randomUUID() as string):Source{
  let text=doc.text.replace(/^\uFEFF/,'').trim()
  const name=doc.name.split(/[/?]/).filter(Boolean).pop()||'个人曲库'
  const source:Source={id,name,version:'',author:'',enabled:true,origin,script:false,songs:[]}
  if(/\.js$/i.test(name)||text.startsWith('/**')){
    const header=text.match(/^\/\*\*([\s\S]*?)\*\//)?.[1]||''
    const field=(key:string)=>clean(header.match(new RegExp('^\\s*\\*?\\s*@'+key+'[ \\t]+([^\\r\\n]+)','m'))?.[1])
    if(!field('name'))throw Error('未识别的 JS 音源头部')
    Object.assign(source,{name:field('name'),author:field('author'),version:field('version')})
    // This parser never executes JavaScript. Only addSource can run an approved local plugin.
    if(!field('qing-library'))return {...source,script:true,enabled:false}
    text=header.match(/@qing-library[ \t]+([^\r\n]+)/)?.[1]||''
  }
  let rows:unknown[]
  if(origin&&text.startsWith('<')){
    rows=directoryTracks(text,origin)
    source.name=decodeURIComponent(new URL(origin).pathname.split('/').filter(Boolean).pop()||new URL(origin).hostname)
  }else if(text.startsWith('[')||text.startsWith('{')){
    const data=JSON.parse(text)
    source.name=clean(data?.name)||source.name
    rows=Array.isArray(data)?data:data?.tracks
  }else{
    if(/^#EXT-X-/m.test(text))throw Error('这是 HLS 分段清单，请使用歌曲列表')
    rows=[]
    let label=''
    for(const line of text.split(/\r?\n/).map(s=>s.trim())){
      if(line.startsWith('#EXTINF:'))label=line.slice(line.indexOf(',')+1)
      else if(line&&!line.startsWith('#')){
        const parts=label.split(' - ')
        rows.push({artist:parts.length>1?parts.shift():'',title:parts.join(' - '),url:line})
        label=''
      }
    }
  }
  if(!Array.isArray(rows)||!rows.length||rows.length>5000)throw Error('曲库需要 1 至 5000 首歌曲')
  const seen=new Set<string>()
  for(const [i,item] of rows.entries()){
    const r=item as Record<string,unknown>
    const files=Array.isArray(r?.variants)?r.variants:[r]
    if(!files.length||files.length>8)throw Error('每首歌需要 1 至 8 个音质版本')
    const variants:Variant[]=files.map(file=>{
      if(!clean(file?.url))throw Error('第 '+(i+1)+' 首缺少地址')
      const url=address(file.url,origin)
      const ext=(clean(file.ext)||url.pathname.split('.').pop()||'').toLowerCase()
      if(!/^(mp3|flac|wav|m4a|ogg|opus|aac)$/.test(ext))throw Error('第 '+(i+1)+' 首格式不支持，请检查扩展名')
      return {url:url.href,ext,quality:clean(file.quality,40)||ext.toUpperCase()}
    })
    const file=new URL(variants[0].url).pathname.split('/').pop()||''
    const title=clean(r.title)||clean(decodeURIComponent(file).replace(/\.[^.]+$/,''))||'未命名'
    const key='qing:'+id+':'+(clean(r.id)||encodeURIComponent(variants[0].url))
    if(seen.has(key))continue
    seen.add(key)
    const cover=typeof r.cover==='string'&&r.cover.length<524288&&/^data:image\/(?:png|jpeg|webp);base64,[a-zA-Z0-9+/]+=*$/.test(r.cover)?r.cover:''
    const idText=Number.isSafeInteger(r.id)?String(r.id):clean(r.id)
    const platform=clean(r.source)
    const site=new URL(variants[0].url).origin
    const identity=idText&&platform&&variants.every(v=>new URL(v.url).origin===site)?{id:idText,source:platform,site}:undefined
    source.songs.push({key,title,artist:clean(r.artist),album:clean(r.album),variants,download:r.download===true,lrc:clean(r.lrc,65536),cover,identity})
  }
  return source
}

function saved<T>(key:string,initial:T){
  try{return (JSON.parse(localStorage.getItem('music:'+key)||'null')??initial) as T}catch{return initial}
}
export const sources=ref(saved<Source[]>('sources',[]))
export const lists=ref(saved<List[]>('lists',[]))
export const choices=ref(saved<Record<string,number>>('quality',{}))
export const tasks=ref<Task[]>([])
export const problem=ref('')
export const destination=ref('')
export const downloaded=ref<Row[]>([])
export const cacheJob=ref<number>()
export const cachePhase=ref<'resolve'|'buffer'|'stream'|''>('')
const finished=new Set<number>()
export const cacheBytes=ref(0)
export const cacheTotal=ref(0)
export const section=ref('discover')
export const filter=ref('')
export const selected=ref('')
export const songs=computed(()=>sources.value.flatMap(s=>s.enabled?s.songs:[]))
export const catalog=computed(()=>new Map(songs.value.map(s=>[s.key,s])))
for(const [key,state] of Object.entries({lists,quality:choices})){
  watch(state,value=>{
    try{localStorage.setItem('music:'+key,JSON.stringify(value))}catch{problem.value='保存失败，请释放本地存储空间'}
  },{deep:true})
}
export function saveSources(next:Source[]){
  try{localStorage.setItem('music:sources',JSON.stringify(next))}
  catch{throw Error('曲库太大，未保存。请缩小曲单或移除不用的音源')}
  for(const old of sources.value){
    if(!old.lx)continue
    const updated=next.find(s=>s.id===old.id)
    if(!updated?.enabled||updated.lx?.api!==old.lx.api||updated.lx?.code!==old.lx.code)closeSession(old.id)
  }
  sources.value=next
}
const linksId='my-audio-links'
export function keepRecordings(items:Song[]){
  if(!items.length)return
  const existing=sources.value.find(s=>s.id===commonsId)
  if(existing&&!existing.enabled)throw Error('请先在音源管理启用「公开录音」')
  const all=new Map(existing?.songs.map(s=>[s.key,s]))
  for(const s of items)all.set(s.key,s)
  const library:Source={id:commonsId,name:'公开录音',version:'',author:'Wikimedia Commons',
    enabled:true,origin:'',script:false,songs:[...all.values()]}
  saveSources(existing?sources.value.map(s=>s===existing?library:s):[library,...sources.value])
}
export function addLink(raw:string){
  const url=address(raw.trim(),'')
  const found=sources.value.find(s=>s.id===linksId)
  const source=parseSource({name:'音频链接',text:JSON.stringify([{url:url.href,download:true}])},'',linksId)
  const song=source.songs[0]
  const existing=found?.songs.find(s=>s.key===song.key)
  if(!existing){
    if(found&&found.songs.length>=5000)throw Error('音频链接已满，请先移除旧链接')
    source.songs=[song,...(found?.songs||[])]
  }else source.songs=found!.songs
  saveSources(found?sources.value.map(s=>s.id===linksId?source:s):[source,...sources.value])
  selected.value=linksId
  section.value='tracks'
  filter.value=''
  return existing||song
}
export function isAudioLink(raw:string){
  try{return /\.(mp3|flac|wav|m4a|ogg|opus|aac)$/i.test(new URL(raw).pathname)}catch{return false}
}
export function librarySite(value:string){
  const site=address(value,'')
  if(site.pathname!=='/'||site.search)throw Error('解析站点只填域名和端口，例如 https://music.example.org')
  return site.origin
}
export async function addSource(url:string,replace?:Source,apiInput=''){
  const origin=url?address(url,'').href:''
  const doc=await invoke<Document|null>('music_source',{url:origin||null})
  if(!doc)return
  const directory=origin&&doc.text.trimStart().startsWith('<')
  let parsed=parseSource(doc,origin,replace?.id)
  const existing=replace||sources.value.find(s=>s.id!==linksId&&s.id!==commonsId&&(origin?s.origin===origin:!s.origin&&s.name===parsed.name&&s.version===parsed.version))
  if(existing&&!replace&&!window.confirm('已经有同名音源，要更新曲目吗？'))return
  if(existing)parsed=parseSource(doc,origin,existing.id)
  let item=parsed
  if(directory&&window.confirm('这是你的音乐目录吗？\n允许下载其中的 '+item.songs.length+' 首音频到本机？取消则仅播放。')){
    for(const song of item.songs)song.download=true
  }
  if(!origin&&parsed.script){
    const header=doc.text.trim().match(/^\/\*\*([\s\S]*?)\*\//)?.[1]||''
    if(/^\s*\*?\s*@qing-plugin[ \t]+1\s*$/m.test(header)){
      const host=header.match(/^\s*\*?\s*@origin[ \t]+(\S+)/m)?.[1]
      if(!host)throw Error('青影插件未声明个人曲库 @origin')
      const site=address(host,'').origin
      if(!window.confirm('运行「'+parsed.name+'」生成曲单？\n仅在播放或下载时访问 '+site+'。请确认这是你有权使用的曲库。'))return
      const text=await pluginWorker(doc.text)
      const library=parseSource({name:'tracks.json',text},site+'/',parsed.id)
      item={...parsed,songs:library.songs,enabled:true,script:false,plugin:true}
    }else{
      let api=apiInput.trim()?librarySite(apiInput.trim()):existing?.lx?.api
      if(!window.confirm('在隔离环境中检测「'+parsed.name+'」的 LX 接口？\n'+(api?'允许此脚本向 '+api+' 请求授权曲库数据。':'首次联网前会单独确认解析站点。')))return
      let updateUrl:string|undefined
      const result=await pluginWorker(doc.text,{mode:'init'},api,(origin,check)=>{
        if(check){
          if(!window.confirm('允许「'+parsed.name+'」检查版本？\n'+origin+'\n仅允许读取声明的版本信息，不会自动下载或运行新版脚本。'))return false
          updateUrl=check
          return true
        }
        if(!window.confirm('「'+parsed.name+'」请求连接以下解析站点：\n'+origin+'\n仅在你信任该服务并有权访问其曲库时允许。'))return false
        api=origin
        return true
      })
      const supported=capabilities(result)
      item={...parsed,lx:{code:doc.text,sources:supported,api,updateUrl,updateNotice:JSON.parse(result).qingUpdate}}
      if(existing?.lx&&(existing.songs.length||existing.searchSite)){
        if(existing.searchSite&&!supported.some(s=>s.search))throw Error('新版插件不支持原来的搜索接口，已保留原版本')
        const compatible=existing.songs.every(s=>supported.some(c=>c.source===s.lx?.source&&
          (c.source==='local'||s.variants.every(v=>c.qualities.includes(v.quality)))))
        if(!compatible)throw Error('新版插件不支持已绑定的音源或音质，已保留原版本')
        item={...item,songs:existing.songs,script:false,enabled:existing.enabled,searchSite:existing.searchSite,includeSearch:existing.includeSearch,matchDirectory:existing.matchDirectory}
      }else{
        // Optional single-file bundle for private LX libraries. Only inspect
        // a local header; a remote list cannot enable plugin execution.
        const embedded=header.match(/^\s*\*?\s*@qing-catalog[ \t]+([^\r\n]+)/m)?.[1]
        if(embedded){
          const bound=lxCatalog(item,embedded)
          const first=bound.songs[0]
          if(!window.confirm('连接「'+bound.name+'」自带的 '+bound.songs.length+' 首录音？\n解析站点：'+bound.lx!.api+'\n音频站点：'+first.lx!.site+'\n确认允许查询此曲库后将验证首曲地址。'))return
          await resolveAudio(first,first.variants[0],bound)
          item=bound
        }
      }
    }
  }
  if(existing?.songs.length&&item.script)throw Error('不能用未绑定曲单的脚本替换已有曲库')
  if(existing&&!existing.script&&!item.script)item.enabled=existing.enabled
  saveSources(existing?sources.value.map(s=>s.id===existing.id?item:s):[...sources.value,item])
  if(!item.script&&item.enabled){section.value='tracks';selected.value=item.id;filter.value=''}
  else section.value='sources'
  return item
}

// Retain the original per-track download flag and only expose compatible variants.
export function compatibleLibrary(target:Source,library:Source){
  if(!target.lx||library.id===target.id||!library.enabled||!library.songs.length)return
  let origin=''
  const tracks=[]
  for(const s of library.songs){
    const entry=s.lx||s.identity
    if(!entry||!entry.site||origin&&origin!==entry.site)return
    const spec=target.lx.sources.find(p=>p.source===entry.source)
    if(!spec)return
    const qualities=spec.qualities.filter(q=>s.variants.some(v=>v.quality===q||
      (!s.lx&&v.ext==='flac'&&q==='flac'&&v.quality==='FLAC')))
    if(spec.source!=='local'&&!qualities.length)return
    origin=entry.site
    tracks.push({id:entry.id,source:entry.source,title:s.title,artist:s.artist,album:s.album,
      qualities,ext:s.variants[0].ext,download:s.download,lrc:s.lrc})
  }
  return {origin,tracks}
}
export function bindLibrary(source:Source,text:string,link:string,platform:string){
  if(!link||!text.trimStart().startsWith('<'))return lxCatalog(source,text)
  const root=address(link,'')
  const tracks=directoryTracks(text,root.href).map(song=>{
    const file=decodeURIComponent(new URL(song.url).pathname.split('/').pop()!)
    const dot=file.lastIndexOf('.')
    return {id:file.slice(0,dot),title:song.title,artist:song.artist,ext:file.slice(dot+1).toLowerCase()}
  })
  return lxCatalog(source,JSON.stringify({origin:root.origin,source:platform,tracks}))
}
export function lxCatalog(source:Source,text:string):Source{
  if(!source.lx)throw Error('请先导入 LX 插件')
  const data=JSON.parse(text)
  if(typeof data?.origin!=='string'||!data.origin.trim())throw Error('请在 JSON 曲单的 origin 中填写个人音频站点')
  const origin=address(data.origin.trim(),'')
  if(origin.pathname!=='/'||origin.search)throw Error('origin 仅填写站点，例如 https://music.example.org')
  const site=origin.origin
  if(!Array.isArray(data?.tracks)||!data.tracks.length||data.tracks.length>5000)throw Error('请选择包含 origin 和 1 至 5000 首歌曲的 JSON 曲单')
  const songs:Song[]=[]
  const seen=new Set<string>()
  for(const [index,row] of data.tracks.entries()){
    const line='曲单第 '+(index+1)+' 首：'
    const code=clean(row?.source)||clean(data.source)||(source.lx.sources.length===1?source.lx.sources[0].source:'')
    const spec=source.lx.sources.find(s=>s.source===code)
    if(!spec)throw Error(line+'请指定插件支持的 source')
    if(typeof row?.id==='string'&&row.id.length>160)throw Error(line+'曲目 ID 过长')
    const id=Number.isSafeInteger(row?.id)?String(row.id):clean(row?.id)
    const title=clean(row?.title)||clean(row?.name)
    if(!id||!title)throw Error(line+'缺少 id 或歌名')
    const key='qing:'+source.id+':lx:'+encodeURIComponent(site)+':'+code+':'+encodeURIComponent(id)
    if(seen.has(key))throw Error(line+'曲目 ID 重复')
    seen.add(key)
    const qualities=code==='local'?['原音质']:spec.qualities.filter(q=>row.qualities===undefined||
      Array.isArray(row.qualities)&&row.qualities.includes(q))
    if(!qualities.length)throw Error(line+'没有与插件匹配的音质')
    const variants=qualities.map(quality=>({
      quality,url:key+':'+quality,ext:quality.startsWith('flac')?'flac':clean(row.ext)||'mp3',
    }))
    songs.push({key,title,artist:clean(row.artist)||clean(row.singer),album:clean(row.album),
      download:row.download===true,lrc:clean(row.lrc,65536),cover:'',variants,lx:{site,id,source:code}})
  }
  const api=data.api?librarySite(data.api):source.lx.api||site
  return {...source,lx:{...source.lx,api},songs,enabled:true,script:false,searchSite:undefined}
}

export function connectSearch(source:Source,site:string,api:string,includeSearch=false,matchDirectory=false){
  if(!source.lx?.sources.some(s=>s.search))throw Error('该脚本仅支持播放地址解析')
  const connected={...source,includeSearch,matchDirectory,searchSite:librarySite(site),lx:{...source.lx,api:librarySite(api)},script:false,enabled:true}
  if(!sources.value.some(s=>s.id===source.id))throw Error('插件已移除')
  if(source.songs.some(s=>s.lx?.site!==connected.searchSite))throw Error('已有曲单使用其他音频站点，请单独导入插件')
  saveSources(sources.value.map(s=>s.id===source.id?connected:s))
  selected.value=connected.id
  section.value='tracks'
  filter.value=''
}

export async function searchRemote(source:Source,platform:string,keyword:string,page:number){
  if(!source.enabled||!source.searchSite||!source.lx?.sources.some(s=>s.source===platform&&s.search))
    throw Error('请先连接可搜索的曲库')
  const word=keyword.trim()
  if(!word||word.length>120)throw Error('请输入 1 至 120 字的搜索词')
  const text=await callPlugin(source.id,source.lx,{mode:'search',request:{
    source:platform,action:'search',info:{keyword:word,page,limit:40}
  }})
  const data=JSON.parse(text)
  const rows=Array.isArray(data)?data:data?.items
  if(!Array.isArray(rows)||rows.length>100)throw Error('搜索结果格式异常或超过单页上限')
  if(!rows.length)return {songs:[],more:false}
  const tracks=rows.map(row=>({
    ...row,id:row?.id??row?.songmid??row?.songId,source:platform,album:row?.album??row?.albumName,
    download:row?.download===true
  }))
  const parsed=lxCatalog(source,JSON.stringify({origin:source.searchSite,tracks}))
  return {songs:parsed.songs,more:data.hasMore===true}
}

export function rememberHits(source:Source,hits:Song[]){
  if(!sources.value.includes(source)||!source.enabled)throw Error('音源已更改，请重新搜索')
  const byKey=new Map(source.songs.map(s=>[s.key,s]))
  for(const song of hits)byKey.set(song.key,song)
  const next={...source,songs:[...byKey.values()]}
  saveSources(sources.value.map(s=>s.id===source.id?next:s))
}

export async function resolveAudio(song:Song,v:Variant,owner?:Source){
  if(!song.lx)return v
  const target=owner||sources.value.find(s=>s.enabled&&song.key.startsWith('qing:'+s.id+':'))
  if(!target?.lx||!target.songs.some(s=>s.key===song.key&&s.variants.some(a=>a.url===v.url)))throw Error('插件已停用或曲单已更新')
  const {site,id,source}=song.lx
  const text=await callPlugin(target.id,target.lx,{mode:'resolve',request:{source,action:'musicUrl',
    info:{type:source==='local'?null:v.quality,musicInfo:{name:song.title,singer:song.artist,albumName:song.album,songmid:id,songId:id,id,source}}}})
  const result=JSON.parse(text)
  if(result?.error||result?.code!=null&&result.code!==200)throw Error('音源未能提供此音质的录音，请切换音质或检查曲库权限')
  const raw=typeof result==='string'?result:result?.url
  if(typeof raw!=='string'||!raw.trim())throw Error('LX 未返回音频地址')
  const url=address(raw,site+'/')
  if(url.pathname==='/'&&!url.search)throw Error('LX 返回的是站点首页，不是音频地址')
  const ext=(url.pathname.match(/\.([a-z0-9]+)$/i)?.[1]||v.ext).toLowerCase()
  if(!/^(mp3|flac|wav|m4a|ogg|opus|aac)$/.test(ext))throw Error('LX 返回了不支持的音频格式')
  return {...v,url:url.href,ext}
}

export function variant(s:Song){return s.variants[choices.value[s.key]]||s.variants[0]}
export function onlineRow(s:Song):Row{
  return {path:s.key,online:true,title:s.title,tags:[s.artist,s.album].join(' '),kind:'audio',size:0,
    modified:0,ext:variant(s).ext,id:-1,url:s.cover,cover:s.cover?'inline':null,workshop:null}
}
export const onlineItems=computed(()=>songs.value.map(onlineRow))
let seq=0
export function cancelCache(){
  if(cacheJob.value!==undefined)void invoke('music_cancel',{job:cacheJob.value})
  cacheJob.value=undefined
  cachePhase.value=''
}
export async function prepare(row:Row){
  const s=catalog.value.get(row.path)
  if(!s)throw Error('音源已停用或曲目已移除')
  const job=++seq
  cacheJob.value=job
  cachePhase.value='resolve'
  let streaming=false
  cacheBytes.value=cacheTotal.value=0
  try{
    const {url,ext}=await resolveAudio(s,variant(s))
    if(cacheJob.value!==job)throw Error('已取消播放')
    if(s.lx&&!catalog.value.get(row.path)?.variants.some(item=>item.url===variant(s).url))throw Error('曲单已更新，请重新播放')
    cachePhase.value='buffer'
    const file=await invoke<Row|{stream:number,size:number}>('music_fetch',{url,ext,job,save:null,progressive:true})
    if(cacheJob.value!==job)throw Error('已取消播放')
    if('stream' in file){
      if(file.stream!==job)throw Error('音频任务不匹配')
      streaming=!finished.has(job)
      cachePhase.value='stream'
      cacheTotal.value=file.size
      return {id:job,ext,size:file.size,lrc:s.lrc,stream:true}
    }
    const [id]=await invoke<number[]>('sources',{paths:[file.path]})
    if(id==null)throw Error('缓存未就绪')
    return {id,ext,size:file.size,lrc:s.lrc,stream:false}
  }finally{
    finished.delete(job)
    if(cacheJob.value===job&&!streaming){cacheJob.value=undefined;cachePhase.value=''}
  }
}
export async function folder(choose=false){
  try{destination.value=await invoke<string>('music_folder',{choose})}
  catch(e){problem.value=String(e)}
}
export function progress(p:{job:number,bytes:number,total?:number,done?:boolean,error?:string}){
  if(p.done){
    if(cacheJob.value!==p.job)return
    if(cachePhase.value==='buffer')finished.add(p.job)
    else {cacheJob.value=undefined;cachePhase.value=''}
    return
  }
  if(cacheJob.value===p.job){cacheBytes.value=p.bytes;cacheTotal.value=p.total||0}
  const t=tasks.value.find(t=>t.job===p.job)
  if(t){t.bytes=p.bytes;t.total=p.total}
}
export function enqueue(items:Song[]){
  for(const s of items){
    const v=variant(s)
    if(!s.download||tasks.value.some(t=>t.variant.url===v.url&&['下载中','等待中','已暂停'].includes(t.status)))continue
    tasks.value.push({song:s,variant:v,job:++seq,status:'等待中',bytes:0})
  }
  section.value='downloads'
  void pump()
}
let running=false
export function change(t:Task,status:'已暂停'|'已取消'|'等待中'){
  if(t.status==='下载中')void invoke('music_cancel',{job:t.job})
  t.status=status
  if(status==='等待中'){t.job=++seq;t.error='';t.bytes=0;void pump()}
}
async function pump(){
  if(running)return
  running=true
  try{
    while(true){
      const t=tasks.value.find(t=>t.status==='等待中')
      if(!t)break
      const {song,variant,job}=t
      t.status='下载中'
      try{
        const {url,ext}=await resolveAudio(song,variant)
        if(t.status!=='下载中'||job!==t.job)continue
        if(song.lx&&!catalog.value.get(song.key)?.download)throw Error('当前曲库未授权下载')
        const file=await invoke<Row>('music_fetch',{job,url,ext,save:[song.artist,song.title].filter(Boolean).join(' - ')})
        if(t.status!=='下载中'||job!==t.job)continue
        t.status='已保存';t.path=file.path;t.bytes=file.size
        const [id]=await invoke<number[]>('sources',{paths:[file.path]})
        downloaded.value.unshift({...file,id,url:''})
      }catch(e){
        if(t.status==='下载中'&&job===t.job){t.error=String(e);t.status='失败'}
      }
    }
  }finally{running=false}
}
