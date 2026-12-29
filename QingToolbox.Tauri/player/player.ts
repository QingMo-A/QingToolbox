import {ref, computed, onMounted, onUnmounted, nextTick, watch} from 'vue'
import {invoke, convertFileSrc} from '@tauri-apps/api/core'
import {getCurrentWindow} from '@tauri-apps/api/window'
import {onlineItems,prepare,cancelCache,progress,downloaded} from './online'

export type Row = {online?:boolean,path:string,title:string,ext:string,kind:string,size:number,modified:number,cover:string|null,workshop:string|null,tags:string,id:number,url:string}
type Scan={items:Row[],scenes:number,other:number,roots:string[],failed:number}
type Status={time:number,duration:number,paused:boolean,failed:boolean,ended:boolean,loaded:boolean}
function persist<T>(key:string,initial:T){
  try { const stored=localStorage.getItem(key);if(stored!==null)initial=JSON.parse(stored) }catch{}
  const item=ref(initial)
  watch(item,v=>{try{localStorage.setItem(key,JSON.stringify(v))}catch{}},{deep:true,flush:'sync'})
  return item
}
const win=getCurrentWindow()
type LyricLine={at:number,text:string}
export const lyrics=ref<LyricLine[]>([])
export const showLyrics=persist('showLyrics',true)
const all=ref<Row[]>([]), workshop=ref<Row[]>([]), current=ref<Row>()
// The gallery owns its own cursor. Browsing it never replaces mpv's session.
const media=ref<Row>(), mediaQueue=ref<Row[]>([]), gallery=ref<Row[]>([])
const queue=computed(()=>current.value?.kind==='image'?gallery.value:mediaQueue.value)
const transportQueue=computed(()=>media.value?.kind==='audio'
  ?mediaQueue.value.filter(row=>row.kind==='audio'):mediaQueue.value)
export const imageFailed=ref(false)
export const audio=computed(()=>media.value?.kind==='audio'&&!failed.value?media.value:undefined)
const history=persist<string[]>('recent',[]), likes=persist<string[]>('favorites',[])
const folders=persist<string[]>('folders',[]), roots=persist<string[]>('workshop',[])
const queueSide=persist<'left'|'right'>('queueSide','right')
export const software=persist('softwareDecode',false)
export const showInfo=ref(false)
export type Tool='sub'|'audio'|'picture'
export const tool=ref<Tool>()
export const sessionId=ref(0)
export const trackVersion=ref(0)
export const autoSub=persist('autoSub',true)
export const neutral={brightness:0,contrast:0,saturation:0,gamma:0,hue:0}
export const picture=persist('pictureV1',{output:'auto' as 'auto'|'sdr'|'hdr',...neutral})
export function toggleTool(next?:Tool){
  tool.value=next===tool.value?undefined:next
  if(tool.value){showInfo.value=false;showQueue.value=false}
}
export function toggleInfo(){
  tool.value=undefined
  showInfo.value=!showInfo.value
  if(showInfo.value)showQueue.value=false
}
export async function setDecoder(force:boolean){
  if(current.value?.kind==='video'&&!failed.value){
    try{await invoke('control',{action:'decoder',software:force})}
    catch(e){note(e);return}
  }
  software.value=force
}
export function retrySoftware(){
  if(current.value?.kind==='video')void open(current.value,undefined,false,true)
}
const selectedFolder=persist('selectedFolder','')
const localItems=ref<Row[]>([])
function pathKey(path:string){return path.replaceAll('/','\\').replace(/\\+$/,'').toLowerCase()}
const localByFolder=computed(()=>{
  const groups=new Map<string,Row[]>()
  for(const item of localItems.value){
    const key=pathKey(item.path.slice(0,item.path.lastIndexOf('\\')))
    if(!groups.has(key))groups.set(key,[])
    groups.get(key)!.push(item)
  }
  return groups
})
const folderOptions=computed(()=>folders.value.map(path=>({
  path,count:localByFolder.value.get(pathKey(path))?.length||0,
})))
const localView=computed(()=>selectedFolder.value?localByFolder.value.get(pathKey(selectedFolder.value))||[]:localItems.value)
const positions=persist<Record<string,number>>('positions',{})
const page=ref('home'),query=ref(''),busy=ref(false),info=ref<Scan>(),error=ref('')
const sort=persist('sort','new'), volume=persist('volume',55), mode=persist('mode','queue')
const paused=ref(false),time=ref(0),duration=ref(0),speed=ref(1),failed=ref(false),loading=ref(false)
const zoom=ref(1),rotation=ref(0), offset=ref([0,0]), pinned=ref(false), full=ref(false)
const screen=ref<HTMLElement>(),showQueue=ref(false)
const tabs:Record<string,string>={home:'主页',online:'在线音乐',workshop:'创意工坊',folder:'本地媒体',video:'视频',image:'图片',audio:'音乐',heart:'我的收藏',recent:'最近打开',settings:'偏好设置'}
function unique(rows:Row[]){return [...new Map(rows.map(r=>[r.path,r])).values()]}
const catalog=computed(()=>unique([...all.value,...workshop.value]))
const visible=computed(()=>{
  const byPath=new Map([...catalog.value,...onlineItems.value].map(r=>[r.path,r]))
  const paths=page.value==='heart'?likes.value:page.value==='recent'?history.value:null
  const rows=paths?paths.map(p=>byPath.get(p)).filter((r):r is Row=>!!r):
    page.value==='workshop'?workshop.value:page.value==='folder'?localView.value:catalog.value.filter(r=>r.kind===page.value)
  const needle=query.value.toLowerCase().trim()
  const filtered=rows.filter(r=>!needle||[r.title,r.ext,r.tags,r.workshop].join(' ').toLowerCase().includes(needle))
  if(!paths) filtered.sort((a,b)=>sort.value==='name'?a.title.localeCompare(b.title,'zh'):sort.value==='size'?b.size-a.size:b.modified-a.modified)
  return filtered
})
const total=computed(()=>size(visible.value.reduce((s,r)=>s+r.size,0)))
const index=computed(()=>queue.value.findIndex(r=>r.path===current.value?.path))
function size(n:number){const i=Math.min(3,Math.floor(Math.log(Math.max(1,n))/Math.log(1024)));return (n/1024**i).toFixed(i===0?0:1)+' '+['B','KB','MB','GB'][i]}
function clock(n:number){return [Math.floor(n/3600),Math.floor(n/60)%60,Math.floor(n%60)].slice(n>=3600?0:1).map(i=>String(i).padStart(2,'0')).join(':')}
function tab(k:string){
  page.value=k;query.value='';error.value=''
  document.querySelector('.scroll')?.scrollTo?.(0,0)
  if(k!=='home'&&!info.value&&!busy.value)void refresh()
}
function like(row:Row){likes.value=likes.value.includes(row.path)?likes.value.filter(p=>p!==row.path):[row.path,...likes.value]}
function note(e:unknown){error.value=String(e);setTimeout(()=>{if(error.value===String(e))error.value=''},5200)}
async function attach(rows:Row[]){
  if(!rows.length)return rows
  const ids=await invoke<number[]>('sources',{paths:rows.flatMap(r=>[r.path,r.cover||r.path])})
  rows.forEach((r,i)=>{r.id=ids[i*2]; r.url=r.cover||r.kind==='image'?convertFileSrc(String(ids[i*2+1]),'qingmedia'):''})
  return rows
}
async function scan(paths:string[]|null,work:boolean){
  const result=await invoke<Scan>('library',{roots:paths,workshop:work})
  await attach(result.items);return result
}
let revision=0, opened=0, galleryRevision=0
async function refresh(){
  if(busy.value)return
  busy.value=true
  try{
    const found=await scan(null,true)
    const extra=roots.value.filter(p=>!found.roots.includes(p))
    const w=extra.length?await scan([...found.roots,...extra],true):found
    const local=await scan(folders.value,false)
    localItems.value=local.items
    if(!folders.value.includes(selectedFolder.value))selectedFolder.value=''
    const known=new Set([...w.items,...local.items].map(r=>r.path))
    const previous=[...new Set([...likes.value,...history.value])].filter(p=>!p.startsWith('qing:')&&!known.has(p))
    const recent=await attach(await invoke<Row[]>('resolve',{paths:previous}))
    info.value=w;workshop.value=w.items;all.value=unique([...local.items,...recent,...queue.value.filter(r=>!r.workshop&&!r.online)])
    if(local.failed&&page.value!=='home')note('部分本地目录不可用，请检查偏好设置')
  }catch(e){if(page.value!=='home')note(e)}finally{busy.value=false}
}
async function addFolder(work:boolean,stay=false){
  if(busy.value)return
  busy.value=true
  let dirs:string[]
  try{dirs=await invoke<string[]>('pick',{directory:true})}
  finally{busy.value=false}
  if(!dirs.length)return
  const saved=work?roots:folders
  const merged=new Map(saved.value.map(path=>[pathKey(path),path]))
  for(const dir of dirs)if(!merged.has(pathKey(dir)))merged.set(pathKey(dir),dir)
  saved.value=[...merged.values()]
  if(!work&&!stay)selectedFolder.value=dirs.length===1?merged.get(pathKey(dirs[0]))||'':''
  const loaded=!!info.value
  if(!stay)tab(work?'workshop':'folder')
  if(loaded||stay)await refresh()
}
async function removeFolder(p:string,work:boolean){
  const saved=work?roots:folders
  if(!work&&p===selectedFolder.value)selectedFolder.value=''
  saved.value=saved.value.filter(s=>s!==p);await refresh()
}
let request=0
async function incoming(paths?:string[]){
  const id=++request
  const rows=await attach(await invoke<Row[]>('resolve',{paths:paths??null}))
  if(id!==request)return
  if(!rows.length){if(paths?.length)note('没有可打开的本地媒体文件');return}
  all.value=unique([...rows,...all.value])
  await open(rows[0],rows,rows.length===1)
}
async function pick(){const paths=await invoke<string[]>('pick',{directory:false});if(paths.length)await incoming(paths)}
function control(action:string,value?:number,id?:number){return invoke('control',{action,value:value??null,id:id??null})}
function place(){
  const r=screen.value?.getBoundingClientRect()
  const rect=r&&current.value?.kind==='video'&&!failed.value?[r.x,r.y,r.width,r.height].map(v=>Math.round(v*devicePixelRatio)):null
  return invoke('place',{rect})
}
function remember(){
  const r=current.value;if(!r||r.kind!=='video'||!duration.value)return
  if(time.value>5&&time.value<duration.value-5)positions.value[r.path]=time.value
  else delete positions.value[r.path]
}
function reset(){zoom.value=1;rotation.value=0;offset.value=[0,0]}
let resume=0,lastSave=0
async function expandDirectory(row:Row,v:number){
  const image=row.kind==='image'
  const valid=()=>v===(image?galleryRevision:revision)
  const parent=row.path.slice(0,row.path.lastIndexOf('\\')+1)
  if(!parent)return
  const {items}=await invoke<Scan>('library',{roots:[parent],workshop:false})
  if(!valid())return
  const siblings=items.filter(r=>r.kind===row.kind)
  const selected=siblings.findIndex(r=>pathKey(r.path)===pathKey(row.path))
  if(selected<0)return
  siblings[selected]=row
  await attach(siblings)
  if(valid())(image?gallery:mediaQueue).value=siblings
}
let clickTimer:number|undefined
function cancelClick(){
  window.clearTimeout(clickTimer)
  clickTimer=undefined
}
export function playerClick(){
  if(!current.value||current.value.kind==='image'||failed.value)return
  if(clickTimer!==undefined){
    cancelClick()
    void fullscreen()
  }else{
    clickTimer=window.setTimeout(()=>{clickTimer=undefined;toggle()},250)
  }
}
function leaveVideo(){
  if(media.value?.kind!=='video')return
  remember()
  revision++
  media.value=undefined
  mediaQueue.value=[]
  loading.value=false
  return control('stop')
}
function show(row:Row){
  cancelClick()
  galleryRevision++
  if(row.kind==='image'||(row.kind==='audio'&&tool.value!=='audio'))tool.value=undefined
  if(row.kind==='image')showInfo.value=false
  error.value=''
  current.value=row
  reset()
  void win.setTitle(row.title+' · Qing Player')
}
export function showAudio(){
  if(!audio.value||current.value===audio.value)return
  showQueue.value=false
  show(audio.value)
}
async function open(row:Row,items?:Row[],expand=false,forceSoftware=false,background=false){
  const list=items??queue.value
  history.value=[row.path,...history.value.filter(p=>p!==row.path)].slice(0,150)
  if(row.kind==='image'){
    const stopped=leaveVideo()
    gallery.value=list
    imageFailed.value=false
    show(row)
    if(expand)void expandDirectory(row,galleryRevision).catch(note)
    await Promise.all([place(),stopped])
    return
  }
  remember()
  cancelCache()
  const v=++revision
  sessionId.value=v
  media.value=row
  mediaQueue.value=list
  if(!background)show(row)
  if(expand)void expandDirectory(row,v).catch(e=>{if(v===revision)note(e)})
  time.value=duration.value=0;paused.value=false
  lyrics.value=[]
  if(row.kind==='audio'&&!row.online){
    void invoke<LyricLine[]>('lyrics',{id:row.id}).then(lines=>{
      if(v===revision)lyrics.value=lines||[]
    }).catch(()=>{/* A missing or unreadable sidecar must never interrupt playback. */})
  }
  failed.value=false;loading.value=true
  resume=positions.value[row.path]||0
  await nextTick()
  if(v!==revision)return
  try{
    await place()
    if(v!==revision)return
    let streaming=false
    if(row.online){
      await control('stop')
      if(v!==revision)return
      const file=await prepare(row)
      if(v!==revision)return
      streaming=file.stream
      Object.assign(media.value,{id:file.id,ext:file.ext,size:file.size})
      if(file.lrc)void invoke<LyricLine[]>('music_lyrics',{text:file.lrc}).then(lines=>{
        if(v===revision)lyrics.value=lines
      }).catch(()=>{})
    }
    await invoke('control',{action:streaming?'stream':'open',id:row.id,displayName:row.online?row.title:null,software:forceSoftware||software.value,sessionId:v,picture:{...picture.value}})
    if(v!==revision)return
    opened=v
    await control('volume',volume.value)
    await control('rate',speed.value)
  }catch(e){if(v===revision){cancelCache();failed.value=true;loading.value=false;void place();void control('stop');note(e)}}
}
function adjacent(list:Row[],at:number,delta:number){
  const n=list.length
  const diff=mode.value==='shuffle'&&n>1?1+Math.floor(Math.random()*(n-1)):delta
  return list[(at+diff+n)%n]
}
function step(delta:number){
  if(queue.value.length)void open(adjacent(queue.value,index.value,delta))
}
function advance(delta:number,repeat=false){
  const row=media.value, list=transportQueue.value
  if(!row||!list.length)return
  const next=repeat?row:adjacent(list,list.findIndex(r=>r.path===row.path),delta)
  void open(next,mediaQueue.value,false,false,current.value!==row)
}
async function back(){
  cancelClick()
  tool.value=undefined
  const stopped=leaveVideo()
  galleryRevision++
  gallery.value=[]
  current.value=undefined;showQueue.value=false;showInfo.value=false;error.value=''
  await Promise.all([place(),stopped,win.setTitle('青影 · Qing Player'),full.value?fullscreen():undefined])
}
async function home(){
  request++
  tab('home')
  if(current.value)await back()
}
async function reopen(){
  try{await home()}catch{error.value='返回首页失败，请检查播放器状态'}
  await nextTick()
  await invoke('reveal_home')
}
async function fullscreen(){
  cancelClick()
  const next=!full.value
  await win.setFullscreen(next)
  full.value=next
  await nextTick();void place()
}
async function pin(){pinned.value=!pinned.value;await win.setAlwaysOnTop(pinned.value)}
function seek(n:number){time.value=Math.max(0,Math.min(n,duration.value));void control('seek',time.value)}
function toggle(){cancelClick();if(!current.value||current.value.kind==='image'||current.value.online&&loading.value)return
  if(failed.value){void open(current.value);return}
  paused.value=!paused.value;void control('pause')}
function changeMode(){mode.value=({queue:'loop',loop:'shuffle',shuffle:'queue'} as Record<string,string>)[mode.value]}
function close(){cancelClick();remember();void win.close()}
let polling=false
async function poll(){
  const v=revision
  const row=media.value
  if(!row||polling||failed.value||opened!==v)return
  polling=true
  try{
    const s=await invoke<Status>('status',{canSkip:transportQueue.value.length>1})
    if(v!==revision)return
    if(s.failed){cancelCache();failed.value=true;loading.value=false;void place();return}
    if(s.ended){delete positions.value[row.path];time.value=0
      advance(1,mode.value==='loop');return}
    if(!s.loaded)return
    if(loading.value&&autoSub.value&&row.kind==='video'){
      void invoke<number>('subtitle_files',{sessionId:v,automatic:true}).then(n=>{
        if(v===revision&&n)trackVersion.value++
      }).catch(()=>{/* Missing or invalid sidecars must not interrupt playback. */})
    }
    duration.value=s.duration
    if(loading.value&&resume&&s.duration>resume+5)seek(resume)
    else time.value=s.time
    paused.value=s.paused;loading.value=false
    if(Date.now()-lastSave>5000){remember();lastSave=Date.now()}
  }finally{polling=false}
}
watch(()=>downloaded.value.length,()=>{
  const file=downloaded.value[0]
  if(!file)return
  const dir=file.path.slice(0,file.path.lastIndexOf('\\'))
  if(dir&&!folders.value.some(p=>pathKey(p)===pathKey(dir)))folders.value.push(dir)
  localItems.value=unique([file,...localItems.value])
  all.value=unique([file,...all.value])
})
watch(volume,n=>void control('volume',n))
watch(speed,n=>void control('rate',n))
watch([queueSide,showQueue,showInfo,tool],()=>void place(),{flush:'post'})
watch(selectedFolder,()=>document.querySelector('.library .scroll')?.scrollTo(0,0),{flush:'post'})
function keyboard(e:KeyboardEvent){
  if(e.ctrlKey&&e.key.toLowerCase()==='q'){e.preventDefault();remember();void invoke('quit_player');return}
  if(e.ctrlKey&&e.key==='Home'){e.preventDefault();void home();return}
  if(e.target instanceof HTMLInputElement&&e.target.type==='search')return
  if(e.ctrlKey&&e.key.toLowerCase()==='o'){e.preventDefault();void pick();return}
  if(!current.value){
    if(e.key==='Escape'&&page.value!=='home')void home()
    return
  }
  const image=current.value.kind==='image'
  if(e.key!=='Escape'&&e.target instanceof HTMLElement&&e.target.closest('.playback-tools button,.playback-tools input'))return
  if(!image&&!e.ctrlKey&&!e.altKey&&e.key.toLowerCase()==='i'){
    if(!e.repeat)toggleInfo()
    e.preventDefault();return
  }
  switch(e.key){
    case 'Escape':if(tool.value)tool.value=undefined;else if(showInfo.value)showInfo.value=false;else if(full.value)void fullscreen();else void back();break
    case ' ':toggle();break
    case 'f':void fullscreen();break
    case 'ArrowLeft':image?step(-1):seek(time.value-5);break
    case 'ArrowRight':image?step(1):seek(time.value+5);break
    case 'ArrowUp':volume.value=Math.min(100,volume.value+5);break
    case 'ArrowDown':volume.value=Math.max(0,volume.value-5);break
    case '.':if(!image)void control('frame');break
    default:return
  }
  e.preventDefault()
}
export function usePlayer(){
  let timer:number|undefined
  const unlisten:Array<()=>void>=[]
  onUnmounted(()=>{cancelClick();window.clearInterval(timer);unlisten.forEach(f=>f())})
  onMounted(async()=>{
    const observer=new ResizeObserver(()=>void place())
    watch(screen,(el,old)=>{if(old)observer.unobserve(old);if(el)observer.observe(el)},{flush:'post'})
    window.addEventListener('resize',()=>void place())
    window.addEventListener('keydown',keyboard)
    window.addEventListener('beforeunload',remember)
    window.addEventListener('focus',()=>{if(!current.value&&page.value==='workshop'&&!busy.value)void refresh()})
    window.addEventListener('unhandledrejection',e=>note(e.reason))
    unlisten.push(await win.listen('open-files',()=>void incoming()))
    unlisten.push(await win.listen('player-shutdown',()=>{
      remember()
      cancelClick()
      cancelCache()
      revision++
      window.clearInterval(timer)
    }))
    unlisten.push(await win.listen<Parameters<typeof progress>[0]>('music-progress',({payload})=>progress(payload)))
    unlisten.push(await win.listen('go-home',()=>void reopen()))
    unlisten.push(await win.listen('video-click',()=>{
      if(current.value?.kind==='video')playerClick()
    }))
    unlisten.push(await win.listen<{action:string,position:number}>('media-command',({payload})=>{
      if(!media.value||failed.value)return
      cancelClick()
      switch(payload.action){
        case 'play':case 'pause':
          paused.value=payload.action==='pause'
          void control(paused.value?'pause-on':'pause-off')
          break
        case 'next':case 'previous':if(transportQueue.value.length>1)advance(payload.action==='next'?1:-1);break
        case 'seek':seek(payload.position);break
      }
    }))
    timer=window.setInterval(poll,160)
    await incoming()
  })
  return {queueSide,selectedFolder,folderOptions,localItems,win,page,tabs,visible,catalog,total,info,busy,query,sort,likes,history,queue,index,current,folders,roots,paused,time,duration,speed,mode,volume,zoom,rotation,offset,screen,showQueue,error,pinned,full,failed,loading,positions,tab,like,open,step,toggle,changeMode,control,seek,clock,size,back,pick,refresh,fullscreen,pin,addFolder,removeFolder,reset,close,defaults:()=>invoke('defaults')}
}
