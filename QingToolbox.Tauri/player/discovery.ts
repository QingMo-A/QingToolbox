import {requestLibrary} from './lx'
import type {Song} from './online'
import type {Row} from './player'
import {ref} from 'vue'

// Keep the result page while the playback view replaces the library.
export const discovery=ref({provider:'playable',word:'',submitted:'',next:0,
  items:[] as Listing[],recordings:[] as Song[]})

export type Listing={id:number,title:string,artist:string,album:string,seconds:number}
export const bookmarks=ref<Listing[]>([])
try{
  const saved=JSON.parse(localStorage.getItem('music:bookmarks')||'[]')
  if(Array.isArray(saved))bookmarks.value=saved.filter(s=>Number.isSafeInteger(s?.id)&&s.id>0&&
    typeof s.title==='string'&&typeof s.artist==='string'&&typeof s.album==='string')
}catch{}
export function toggleBookmark(item:Listing){
  const next=bookmarks.value.some(s=>s.id===item.id)?bookmarks.value.filter(s=>s.id!==item.id):[item,...bookmarks.value]
  try{localStorage.setItem('music:bookmarks',JSON.stringify(next))}catch{throw Error('本地空间不足，未能更改收藏')}
  bookmarks.value=next
}
export const commonsId='public-commons'
const commons='https://commons.wikimedia.org'
const netease='https://music.163.com'
function clean(value:unknown){
  return typeof value==='string'?value.trim().slice(0,200):''
}
async function query(site:string,path:string,word:string,offset:number){
  if(!word.trim()||word.length>120||!Number.isSafeInteger(offset)||offset<0||offset>10000)
    throw Error('请输入 1 至 120 字的搜索词，或缩小搜索范围')
  const res=await requestLibrary(site,{url:site+path,options:{timeout:10000}})
  if(res.statusCode===429)throw Error('搜索太频繁，请稍后再试')
  if(res.statusCode!==200)throw Error('搜索服务返回 HTTP '+res.statusCode)
  try{return JSON.parse(res.text)}catch{throw Error('搜索服务没有返回有效的曲目数据')}
}
export async function findRecordings(input:string,offset=0){
  const word=input.trim()
  const path='/w/api.php?action=query&format=json&formatversion=2&generator=search&gsrsearch='+
    encodeURIComponent(word+' filetype:audio')+'&gsrnamespace=6&gsrlimit=40&gsroffset='+offset+
    '&prop=imageinfo&iiprop=url%7Cmime%7Cextmetadata&iiextmetadatafilter=LicenseShortName%7CCopyrighted'
  const data=await query(commons,path,word,offset)
  if(data?.error?.code==='cirrussearch-too-busy-error')throw Error('公开录音服务繁忙，请稍后重试')
  if(!data||data.error||data.query?.pages&&!Array.isArray(data.query.pages))throw Error('公开录音搜索暂不可用')
  const songs:Song[]=[]
  const seen=new Set<number>()
  const pages=(data.query?.pages||[]).slice(0,40).sort((a:any,b:any)=>a?.index-b?.index)
  for(const page of pages){
    const file=page?.imageinfo?.[0],meta=file?.extmetadata
    const license=meta?.LicenseShortName?.value
    if(license!=='CC0'&&!(license==='Public domain'&&String(meta?.Copyrighted?.value).toLowerCase()==='false'))continue
    if(!Number.isSafeInteger(page.pageid)||page.pageid<1||seen.has(page.pageid)||!file.url)continue
    let url:URL
    try{url=new URL(file.url)}catch{continue}
    if(url.origin!=='https://upload.wikimedia.org'||url.username||url.password||url.hash||url.search||
       !url.pathname.startsWith('/wikipedia/commons/')||url.href.length>4096)continue
    const suffix=url.pathname.match(/\.(flac|mp3|ogg|oga|wav|opus|m4a|aac)$/i)?.[1].toLowerCase()
    if(!suffix||!/^audio\/|^application\/ogg$/.test(file.mime))continue
    const ext=suffix==='oga'?'ogg':suffix
    const title=clean(page.title).replace(/^File:/,'').replace(/\.\w+$/,'').replaceAll('_',' ')
    if(!title)continue
    seen.add(page.pageid)
    songs.push({key:'qing:'+commonsId+':'+page.pageid,title,artist:'Wikimedia Commons',
      album:license==='CC0'?'CC0':'公有领域',cover:'',lrc:'',download:true,
      variants:[{url:url.href,ext,quality:ext.toUpperCase()}]})
  }
  const next=data.continue?.gsroffset
  return {songs,next:Number.isSafeInteger(next)&&next>offset&&next<=10000?next:0}
}

export async function findListings(input:string,offset=0){
  const word=input.trim()
  const data=await query(netease,'/api/search/get?s='+encodeURIComponent(word)+'&type=1&limit=20&offset='+offset,word,offset)
  if(data?.code!==200||!data.result)throw Error('网易云歌曲目录暂不可用')
  const rows=data.result.songs??[]
  if(!Array.isArray(rows))throw Error('歌曲目录格式异常')
  const items:Listing[]=[]
  for(const row of rows.slice(0,20)){
    if(!Number.isSafeInteger(row?.id)||row.id<=0||!clean(row.name))continue
    const artist=Array.isArray(row.artists)?row.artists.map((a:any)=>clean(a?.name)).filter(Boolean).join(' / '):''
    items.push({id:row.id,title:clean(row.name),artist,album:clean(row.album?.name),
      seconds:Number.isFinite(row.duration)&&row.duration>0?Math.round(row.duration/1000):0})
  }
  return {items,next:rows.length&&offset+rows.length<data.result.songCount?offset+rows.length:0}
}

const norm=(v:string)=>v.normalize('NFKC').toLowerCase().replace(/[\s\p{P}]/gu,'')
export const preferred=ref<Record<string,string>>({})
try{
  const data=JSON.parse(localStorage.getItem('music:preferred')||'{}')
  preferred.value=Object.fromEntries(Object.entries(data).filter(([id,path])=>
    /^\d+$/.test(id)&&typeof path==='string'&&path.length<4096)) as Record<string,string>
}catch{}
export function preferRecording(id:number,path?:string){
  const next={...preferred.value}
  if(path)next[id]=path
  else delete next[id]
  try{localStorage.setItem('music:preferred',JSON.stringify(next))}catch{throw Error('本地空间不足，未保存录音关联')}
  preferred.value=next
}
// Resolve only against the current library. A saved preference never grants file access.
export function recordingIndex(local:Row[],songs:Song[]){
  const files=new Map<string,Row>(),byName=new Map<string,Row>()
  const keys=new Map<string,Song>(),ids=new Map<string,Song>(),titles=new Map<string,Song>()
  for(const row of local){
    if(row.kind!=='audio')continue
    files.set(row.path,row)
    const file=norm(row.title.replace(/[-_]\d{5,}$/,''))
    if(!byName.has(file))byName.set(file,row)
    if(row.tags)byName.set(file+norm(row.tags),row)
  }
  for(const s of songs){
    keys.set(s.key,s)
    const identity=s.lx||s.identity
    if(identity?.source==='wy'&&!ids.has(identity.id))ids.set(identity.id,s)
    const key=norm(s.title)+'/'+norm(s.artist)
    if(!titles.has(key))titles.set(key,s)
  }
  return (item:Listing):{row?:Row,song?:Song}=>{
    const path=preferred.value[item.id]
    if(path){
      const row=files.get(path)
      if(row)return {row}
      const song=keys.get(path)
      if(song)return {song}
    }
    const title=norm(item.title),artist=norm(item.artist)
    const row=title&&artist&&(byName.get(title+artist)||byName.get(artist+title))
    if(row)return {row}
    return {song:ids.get(String(item.id))||(title&&artist?titles.get(title+'/'+artist):undefined)}
  }
}
export function matchMusic(item:Listing,local:Row[],songs:Song[]){
  return recordingIndex(local,songs)(item)
}
