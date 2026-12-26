import {ref, computed, onMounted, nextTick, watch} from 'vue'
import {invoke, convertFileSrc} from '@tauri-apps/api/core'
import {getCurrentWindow} from '@tauri-apps/api/window'

export type Row = {path:string,title:string,ext:string,kind:string,size:number,modified:number,cover:string|null,workshop:string|null,tags:string,id:number,url:string}
type Scan={items:Row[],scenes:number,other:number,roots:string[],failed:number}
type Status={time:number,duration:number,paused:boolean,failed:boolean,ended:boolean,loaded:boolean}
function persist<T>(key:string,initial:T){
  try { const stored=localStorage.getItem(key);if(stored!==null)initial=JSON.parse(stored) }catch{}
  const item=ref(initial)
  watch(item,v=>{try{localStorage.setItem(key,JSON.stringify(v))}catch{}},{deep:true,flush:'sync'})
  return item
}
const win=getCurrentWindow()
const all=ref<Row[]>([]), workshop=ref<Row[]>([]), queue=ref<Row[]>([]), current=ref<Row>()
const history=persist<string[]>('recent',[]), likes=persist<string[]>('favorites',[])
const folders=persist<string[]>('folders',[]), roots=persist<string[]>('workshop',[])
const queueSide=persist<'left'|'right'>('queueSide','right')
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
const page=ref('workshop'),query=ref(''),busy=ref(false),info=ref<Scan>(),error=ref('')
const sort=persist('sort','new'), volume=persist('volume',55), mode=persist('mode','queue')
const paused=ref(false),time=ref(0),duration=ref(0),speed=ref(1),failed=ref(false),loading=ref(false)
const zoom=ref(1),rotation=ref(0), offset=ref([0,0]), pinned=ref(false), full=ref(false)
const screen=ref<HTMLElement>(),showQueue=ref(false)
const tabs:Record<string,string>={workshop:'创意工坊',folder:'本地媒体',video:'视频',image:'图片',audio:'音乐',heart:'我的收藏',recent:'最近打开',settings:'偏好设置'}
function unique(rows:Row[]){return [...new Map(rows.map(r=>[r.path,r])).values()]}
const catalog=computed(()=>unique([...all.value,...workshop.value]))
const visible=computed(()=>{
  const byPath=new Map(catalog.value.map(r=>[r.path,r]))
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
function tab(k:string){page.value=k;query.value='';error.value='';document.querySelector('.scroll')?.scrollTo(0,0)}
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
let revision=0, opened=0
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
    const previous=[...new Set([...likes.value,...history.value])].filter(p=>!known.has(p))
    const recent=await attach(await invoke<Row[]>('resolve',{paths:previous}))
    info.value=w;workshop.value=w.items;all.value=unique([...local.items,...recent,...queue.value.filter(r=>!r.workshop)])
    if(local.failed)note('部分本地目录不可用，请检查偏好设置')
  }catch(e){note(e)}finally{busy.value=false}
}
async function addFolder(work:boolean){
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
  if(!work)selectedFolder.value=dirs.length===1?merged.get(pathKey(dirs[0]))||'':''
  tab(work?'workshop':'folder')
  await refresh()
}
async function removeFolder(p:string,work:boolean){
  const saved=work?roots:folders
  if(!work&&p===selectedFolder.value)selectedFolder.value=''
  saved.value=saved.value.filter(s=>s!==p);await refresh()
}
async function incoming(paths?:string[]){
  const rows=await attach(await invoke<Row[]>('resolve',{paths:paths??null}))
  if(!rows.length){if(paths?.length)note('没有可打开的本地媒体文件');return}
  all.value=unique([...rows,...all.value])
  await open(rows[0],rows)
  if(rows.length===1&&rows[0].kind==='image'){
    const parent=rows[0].path.slice(0,rows[0].path.lastIndexOf('\\')+1)
    const siblings=await scan([parent],false)
    if(current.value?.path===rows[0].path&&siblings.items.length)queue.value=siblings.items.filter(r=>r.kind==='image')
  }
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
async function open(row:Row,items?:Row[]){
  remember()
  const v=++revision
  if(items)queue.value=items.slice()
  error.value='';current.value=row;time.value=duration.value=0;paused.value=false
  reset();failed.value=false;loading.value=row.kind!=='image'
  resume=positions.value[row.path]||0
  history.value=[row.path,...history.value.filter(p=>p!==row.path)].slice(0,150)
  void win.setTitle(row.title+' · Qing Player')
  await nextTick()
  if(v!==revision)return
  try{
    await place()
    if(v!==revision)return
    if(row.kind==='image'){await control('stop');return}
    await control('open',undefined,row.id)
    if(v!==revision)return
    opened=v
    await control('volume',volume.value)
    await control('rate',speed.value)
  }catch(e){if(v===revision){failed.value=true;loading.value=false;void place();note(e)}}
}
function step(delta:number){
  const n=queue.value.length;if(!n)return
  const diff=mode.value==='shuffle'&&n>1?1+Math.floor(Math.random()*(n-1)):delta
  void open(queue.value[(index.value+diff+n)%n])
}
async function back(){
  if(full.value)await fullscreen()
  remember();revision++;current.value=undefined;showQueue.value=false;loading.value=false
  await place();await control('stop');void win.setTitle('青影 · Qing Player')
}
async function fullscreen(){full.value=!full.value;await win.setFullscreen(full.value);await nextTick();void place()}
async function pin(){pinned.value=!pinned.value;await win.setAlwaysOnTop(pinned.value)}
function seek(n:number){time.value=Math.max(0,Math.min(n,duration.value));void control('seek',time.value)}
function toggle(){if(!current.value||current.value.kind==='image')return
  if(failed.value){void open(current.value);return}
  paused.value=!paused.value;void control('pause')}
function changeMode(){mode.value=({queue:'loop',loop:'shuffle',shuffle:'queue'} as Record<string,string>)[mode.value]}
function close(){remember();void win.close()}
let polling=false
async function poll(){
  const v=revision
  if(!current.value||current.value.kind==='image'||polling||failed.value||opened!==v)return
  polling=true
  try{
    const s=await invoke<Status>('status')
    if(v!==revision)return
    if(s.failed){failed.value=true;loading.value=false;void place();return}
    if(s.ended){delete positions.value[current.value.path];time.value=0
      if(mode.value==='loop')void open(current.value);else step(1);return}
    if(!s.loaded)return
    duration.value=s.duration
    if(loading.value&&resume&&s.duration>resume+5)seek(resume)
    else time.value=s.time
    paused.value=s.paused;loading.value=false
    if(Date.now()-lastSave>5000){remember();lastSave=Date.now()}
  }finally{polling=false}
}
watch(volume,n=>void control('volume',n))
watch(speed,n=>void control('rate',n))
watch([queueSide,showQueue],()=>void place(),{flush:'post'})
watch(selectedFolder,()=>document.querySelector('.library .scroll')?.scrollTo(0,0),{flush:'post'})
function keyboard(e:KeyboardEvent){
  if(e.target instanceof HTMLInputElement&&e.target.type==='search')return
  if(e.ctrlKey&&e.key.toLowerCase()==='o'){e.preventDefault();void pick();return}
  if(!current.value)return
  const image=current.value.kind==='image'
  switch(e.key){
    case 'Escape':if(full.value)void fullscreen();else void back();break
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
  onMounted(async()=>{
    const observer=new ResizeObserver(()=>void place())
    watch(screen,(el,old)=>{if(old)observer.unobserve(old);if(el)observer.observe(el)},{flush:'post'})
    window.addEventListener('resize',()=>void place())
    window.addEventListener('keydown',keyboard)
    window.addEventListener('beforeunload',remember)
    window.addEventListener('focus',()=>{if(!current.value&&page.value==='workshop'&&!busy.value)void refresh()})
    window.addEventListener('unhandledrejection',e=>note(e.reason))
    await win.listen('open-files',()=>void incoming())
    setInterval(poll,320)
    await incoming();await refresh()
  })
  return {queueSide,selectedFolder,folderOptions,localItems,win,page,tabs,visible,catalog,total,info,busy,query,sort,likes,history,queue,index,current,folders,roots,paused,time,duration,speed,mode,volume,zoom,rotation,offset,screen,showQueue,error,pinned,full,failed,loading,positions,tab,like,open,step,toggle,changeMode,control,seek,clock,size,back,pick,refresh,fullscreen,pin,addFolder,removeFolder,reset,close,defaults:()=>invoke('defaults')}
}
