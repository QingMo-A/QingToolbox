<script setup lang="ts">
import {computed,onMounted,onUnmounted,ref,watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import type {Row} from './player'
import G from './Glyph.vue'
import {addSource,saveSources,sources,lists,choices,onlineRow,songs,variant,tasks,enqueue,change,section,selected,filter,folder,destination,problem,type Song} from './online'
import {addLink,isAudioLink,bindLibrary,resolveAudio,connectSearch,rememberHits,searchRemote,librarySite,type Source} from './online'
import {searchTracks} from './musicSearch'
import {LxUpdateRequired} from './lx'
import Discover from './Discover.vue'
import {compatibleLibrary} from './online'
import {bookmarks,toggleBookmark,discovery,recordingIndex} from './discovery'
const props=defineProps<{likes:string[],playing?:string,local:Row[],scanning?:boolean}>()
const emit=defineEmits<{play:[row:Row,items:Row[]],like:[row:Row],folder:[]}>()
const pages=[['tracks','曲库'],['discover','搜歌'],['liked','收藏'],['lists','歌单'],['downloads','下载'],['sources','音源管理']]
const pageIcons:Record<string,string>={tracks:'disc',discover:'search',liked:'heart',lists:'queue',downloads:'download',sources:'settings'}
const platforms:Record<string,string>={wy:'网易云',kw:'酷我',kg:'酷狗',mg:'咪咕',tx:'QQ 音乐',local:'本地'}
const url=ref(''),saving=ref(false),draft=ref(''),adding=ref<Song>(),listId=ref(''),limit=ref(80)
const notice=ref('')
const updateProblem=ref('')
const api=ref(''),linking=ref(''),catalogUrl=ref(''),bindingPlatform=ref('')
const enabled=computed(()=>sources.value.filter(s=>s.enabled))
const direct=computed(()=>isAudioLink(url.value.trim()))
const configuring=ref(''),audioSite=ref(''),resolver=ref(''),platform=ref('')
const remote=computed(()=>section.value==='tracks'?enabled.value.find(s=>s.id===selected.value&&s.searchSite):undefined)
const includeSearch=ref(false)
const matchDirectory=ref(false)
const providers=computed(()=>remote.value?.lx?.sources.filter(s=>s.search)||[])
const hitKeys=ref<string[]>(),searching=ref(false),more=ref(false),page=ref(0)
let epoch=0
function resetSearch(){
  epoch++;hitKeys.value=undefined;more.value=false;page.value=0;searching.value=false
}
watch([section,filter,selected,platform],resetSearch,{flush:'sync'})
watch([selected,section],()=>{platform.value=providers.value[0]?.source||''},{immediate:true})
onUnmounted(resetSearch)
function configure(source:Source){
  includeSearch.value=source.includeSearch??false
  matchDirectory.value=source.matchDirectory??false
  configuring.value=configuring.value===source.id?'':source.id
  audioSite.value=source.searchSite||source.songs[0]?.lx?.site||source.lx?.api||''
  resolver.value=source.lx?.api||''
  linking.value=''
}
function connect(source:Source){
  void run(async()=>{
    const site=librarySite(audioSite.value.trim())
    const apiSite=librarySite(resolver.value.trim()||site)
    if(!window.confirm('允许「'+source.name+'」向 '+apiSite+' 提交搜索词和曲目查询？\n音频仅从 '+site+' 播放或下载。'))return
    connectSearch(source,site,apiSite,includeSearch.value,matchDirectory.value)
    platform.value=providers.value[0]?.source||''
    configuring.value=''
    startDiscovery('',sources.value.find(s=>s.id===source.id))
    notice.value='已连接「'+source.name+'」，搜歌后点歌名播放。'
  })
}
async function search(append=false){
  if(section.value==='tracks'&&!selected.value&&filter.value.trim()){
    startDiscovery(filter.value.trim())
    return
  }
  const target=remote.value
  if(!target||!filter.value.trim()||searching.value)return
  const token=++epoch
  searching.value=true
  problem.value=notice.value=''
  try{
    const next=append?page.value+1:1
    const result=await searchRemote(target,platform.value,filter.value,next)
    if(token!==epoch)return
    if(result.songs.length)rememberHits(target,result.songs)
    const previous=append?hitKeys.value||[]:[]
    hitKeys.value=[...new Set([...previous,...result.songs.map(s=>s.key)])]
    more.value=result.more&&hitKeys.value.length>previous.length
    page.value=next
  }catch(e){if(token===epoch)problem.value=String(e).replace(/^Error: /,'')}
  finally{if(token===epoch)searching.value=false}
}
const liked=computed(()=>new Set(props.likes))
const localHits=computed(()=>section.value==='liked'||section.value==='tracks'&&!selected.value&&filter.value.trim()?
  searchTracks(props.local.filter(r=>r.kind==='audio'&&(section.value!=='liked'||liked.value.has(r.path))),filter.value):[])
const match=computed(()=>recordingIndex(props.local,songs.value))
const savedPages=computed(()=>section.value==='liked'?searchTracks(bookmarks.value,filter.value).map(item=>{
  const {row,song}=match.value(item)
  return {item,playable:row||(song?onlineRow(song):undefined)}
}):[])
const byId=computed(()=>new Map(songs.value.map(s=>[s.key,s])))
const list=computed(()=>lists.value.find(l=>l.id===listId.value)||lists.value[0])
const filtered=computed(()=>{
  if(remote.value&&hitKeys.value)return hitKeys.value.map(k=>byId.value.get(k)).filter((s):s is Song=>!!s)
  let items=songs.value
  if(section.value==='lists')items=(list.value?.keys||[]).map(k=>byId.value.get(k)).filter((s):s is Song=>!!s)
  else if(section.value==='liked')items=items.filter(s=>liked.value.has(s.key))
  else if(selected.value)items=items.filter(s=>s.key.startsWith('qing:'+selected.value+':'))
  return searchTracks(items,filter.value)
})
const results=computed(()=>[...filtered.value.map(onlineRow),...localHits.value])
watch([section,filter,selected,listId],()=>{limit.value=80})
const available=computed(()=>filtered.value.filter(s=>s.download))
const active=computed(()=>tasks.value.filter(t=>['等待中','下载中'].includes(t.status)).length)
function go(key:string){section.value=key;filter.value='';notice.value='';problem.value=''}
const initialQuery=ref('')
function startDiscovery(word='',source?:Source){
  if(source){
    const search=source.searchSite&&source.lx?.sources.find(p=>p.search)
    const target=search?source.id+':'+search.source:source.enabled&&source.songs.length?'library:'+source.id:'playable'
    if(discovery.value.provider!==target)discovery.value={provider:target,word:'',submitted:'',next:0,items:[],recordings:[]}
  }
  initialQuery.value=word
  go('discover')
}
async function run(work:()=>Promise<unknown>){
  updateProblem.value=problem.value=notice.value=''
  saving.value=true
  try{await work()}catch(e){
    problem.value=e instanceof SyntaxError?'无法识别曲单，请检查 JSON 格式':String(e).replace(/^Error: /,'')
    if(e instanceof LxUpdateRequired)updateProblem.value=problem.value
  }
  finally{saving.value=false}
}
function load(link='',source?:typeof sources.value[number]){
  void run(async()=>{
    const s=await addSource(link,source,api.value)
    if(!s)return
    url.value=''
    api.value=''
    const library=s.script&&s.lx&&!s.lx.sources.some(p=>p.search)?sources.value.filter(lib=>compatibleLibrary(s,lib)):[]
    if(library.length){
      reuse.value=s.id
      libraryId.value=library[0].id
      notice.value='找到 '+library.length+' 个兼容曲库。确认使用后，点歌时由此脚本提供播放地址。'
    }else if(s.lx&&s.enabled&&s.songs.length&&!s.searchSite){
      startDiscovery('',s)
    }else if(s.lx?.sources.some(p=>p.search)&&!s.searchSite){
      section.value='sources'
      configure(s)
      notice.value='脚本支持搜索。确认下方的曲库站点即可开始搜歌。'
    }else notice.value=s.script?(s.lx?'已识别 '+s.lx.sources.length+' 个音源。此脚本只解析曲目地址，未找到匹配的曲库。请导入自己的曲目清单，或选择支持搜索的插件。':'请从本机重新导入脚本检测。'):'已载入 '+s.songs.length+' 首歌曲'
    if(s.lx?.updateNotice)notice.value=s.lx.updateNotice+'，当前版本已完成初始化。'+notice.value
  })
}
const reuse=ref(''),libraryId=ref('')
const compatible=computed(()=>{
  const target=sources.value.find(s=>s.id===reuse.value)
  return target?sources.value.filter(s=>compatibleLibrary(target,s)):[]
})
function bind(source:typeof sources.value[number],link='',library?:Source){
  void run(async()=>{
    const data=library&&compatibleLibrary(source,library)
    if(library&&!data)throw Error('曲库已更改，请重新选择')
    const file=data?{text:JSON.stringify(data)}:await invoke<{text:string}|null>('music_source',{url:link.trim()||null})
    if(!file)return
    const next=bindLibrary(source,file.text,link.trim(),bindingPlatform.value)
    const sample=next.songs[0]
    if(!window.confirm('将 '+next.songs.length+' 首歌曲绑定到「'+source.name+'」？\n解析接口：'+next.lx!.api+'\n音频站点：'+sample.lx!.site+'\n确认允许脚本查询此曲库，并有权使用这些音频。'))return
    await resolveAudio(sample,sample.variants[0],next)
    if(!sources.value.includes(source)||library&&!sources.value.includes(library))throw Error('音源已更改，请重试')
    saveSources(sources.value.map(s=>s.id===source.id?next:s))
    reuse.value=linking.value=catalogUrl.value=''
    selected.value=source.id
    filter.value=''
    section.value='tracks'
    if(library)startDiscovery('',next)
    notice.value='已连接 '+next.songs.length+' 首歌曲，首曲地址解析通过。'
  })
}
function modify(index:number,action:'toggle'|'remove'|'up'){
  void run(async()=>{
    const copy=[...sources.value],s=copy[index]
    if(action==='remove'){
      if(!window.confirm('移除「'+s.name+'」？已下载的本地文件会保留。'))return
      copy.splice(index,1)
    }else if(action==='up'){copy.splice(index,1);copy.splice(index-1,0,s)}
    else copy[index]={...s,enabled:!s.enabled}
    saveSources(copy)
    selected.value=''
  })
}
function clearCache(){
  void run(async()=>{notice.value='已清理 '+mb(await invoke<number>('clear_music_cache'))+' 播放缓存'})
}
function mb(n:number){return (n/1048576).toFixed(1)+' MB'}
function play(s:Song){
  const items=results.value
  emit('play',items.find(r=>r.path===s.key)!,items)
}
function useLink(action:'play'|'download'|'add'){
  void run(async()=>{
    const song=addLink(url.value)
    url.value=''
    if(action==='play'){
      const row=onlineRow(song)
      emit('play',row,[row])
    }
    if(action==='download')enqueue([song])
    if(action==='add')notice.value='已加入「音频链接」'
  })
}
function add(id:string){
  const to=lists.value.find(l=>l.id===id)
  if(!to||!adding.value)return
  if(!to.keys.includes(adding.value.key))to.keys.push(adding.value.key)
  notice.value='已加入「'+to.name+'」'
  adding.value=undefined
  listId.value=id
}
function create(){
  if(!draft.value.trim())return
  const id=crypto.randomUUID()
  lists.value.push({id,name:draft.value.trim(),keys:[]})
  listId.value=id;draft.value=''
  add(id)
}
function removeList(){
  if(!list.value||!window.confirm('删除歌单「'+list.value.name+'」？不会删除歌曲。'))return
  lists.value=lists.value.filter(l=>l.id!==list.value?.id)
  listId.value=''
}
onMounted(()=>{void folder()})
</script>
<template>
<section class="library cloud">
  <div class="heading"><h1>在线音乐</h1>
    <form class="search" v-if="!['downloads','sources','discover'].includes(section)" @submit.prevent="search()">
      <G name="search"/><input v-model="filter" type="search" aria-label="搜索曲库" :placeholder="remote?'歌名或歌手，回车在线搜索':section==='tracks'&&!selected?'筛选本地，回车在线搜歌':'歌曲、歌手或专辑'">
      <button v-if="remote||section==='tracks'&&!selected" :disabled="searching||!filter.trim()">{{searching?'搜索中…':remote?'搜歌':'联网搜索'}}</button>
    </form>
  </div>
  <div class="switch">
    <button v-for="[key,name] in pages" :key="key" :aria-pressed="section===key" @click="key==='discover'?startDiscovery():go(key)"><G :name="pageIcons[key]"/>{{name}}<b v-if="key==='downloads'&&active">{{active}}</b></button>
  </div>
  <div v-if="problem||notice" role="status" class="notice" :class="{bad:problem}">
    <span>{{problem||notice}}</span>
    <button v-if="problem&&problem===updateProblem" :disabled="saving" @click="load()">选择新版 JS</button>
    <button title="关闭消息" @click="problem=notice=''"><G name="close"/></button>
  </div>
  <div class="scroll body" :key="section">
    <form v-if="section==='sources'||section==='tracks'&&!filter&&!remote" class="bar links" @submit.prevent="direct?useLink('play'):load(url.trim())">
      <input v-model="url" type="url" required placeholder="HTTPS 音乐目录、音频直链或曲单地址" aria-label="音频或曲单地址">
      <template v-if="direct">
        <button class="cta" :disabled="saving"><G name="play"/>播放</button>
        <button type="button" :disabled="saving" @click="useLink('download')"><G name="download"/>下载</button>
        <button type="button" :disabled="saving" @click="useLink('add')">加入曲库</button>
        <small>仅用于你有权播放或下载的音频。链接将保存在本机。</small>
      </template>
      <button v-else :disabled="saving||!url.trim()">{{saving?'读取中…':'连接曲库'}}</button>
    </form>
    <Discover v-if="section==='discover'" :query="initialQuery" :local="local" :likes="likes" :playing="playing" :scanning="scanning" @folder="emit('folder')"
      @manage="go('sources')" @submitted="initialQuery=''" @play="(r,items)=>emit('play',r,items)" @like="r=>emit('like',r)" @add="s=>{adding=s;draft=''}"/>
    <template v-else-if="section==='sources'||(!enabled.length&&section==='tracks'&&!filter)">
      <div class="intro" :class="{compact:section==='sources'}">
        <div class="grooves" v-if="section!=='sources'" aria-hidden="true"><i></i></div>
        <h2>{{section==='sources'?'我的音源':'把喜欢的音乐放在一起'}}</h2>
        <p>{{section==='sources'?enabled.length+' 个已启用 · '+sources.filter(s=>s.script).length+' 个待连接':'导入曲单或连接自己的音乐目录，随时播放和收藏。'}}</p>
        <div class="bar"><button class="cta" :disabled="saving" @click="load()"><G name="open"/>导入曲单或插件</button>
          <button v-if="section!=='sources'" class="cta" @click="startDiscovery()"><G name="search"/>在线搜歌</button></div>
      </div>
      <details class="advanced"><summary>LX 解析站点{{api?' · '+api:'（可选）'}}</summary>
        <label class="api">LX 解析站点（可选）<input v-model="api" type="url" placeholder="https://api.example.org" :disabled="saving"></label>
        <small class="api-help">初始化时能识别完整网址。使用相对地址或独立解析站点时可在这里指定。</small>
      </details>
      <details class="guide"><summary>格式说明与曲单示例</summary>
      <p class="help">支持 MP3、FLAC、WAV、M4A、OGG、Opus、AAC 直链，以及 JSON、M3U、M3U8 曲单。地址保存在本机，请勿填入密钥。</p>
      <details><summary>怎样使用 LX 音源？</summary>
        <p>标有「可搜歌」的脚本：确认站点后选中曲库，按回车在线搜索。标有「仅解析」的脚本：绑定已有曲单或文件名与歌曲 ID 一致的目录。脚本未提供搜索时，不会自动连接其他平台。</p>
        <p>把示例中的 origin 改为你的音频站点，source 改为插件列出的音源。仅将获准保存的歌曲标为 download: true。</p>
        <pre>{{JSON.stringify({origin:'https://music.example.org',source:'local',tracks:[{id:'01',title:'我的录音',artist:'我',ext:'wav',download:true}]},null,2)}}</pre>
      </details>
      <details><summary>如何准备个人曲单？</summary>
        <p>把下面的内容保存为 UTF-8 的 library.json，替换为自己的音频直链。远程曲单也可使用同站相对路径。只有获准下载的曲目标记 download 为 true。</p>
        <pre>{{JSON.stringify({name:'我的录音',tracks:[{id:'01',title:'第一段录音',artist:'我',url:'https://example.org/01.wav',download:true}]},null,2)}}</pre>
      </details>
      <details><summary>青影 JS 曲单插件示例</summary>
        <p>将示例保存为 .js，改成自己的站点和文件名后导入。确认后在隔离环境中生成曲单。插件不能自行联网或读取本机文件，只允许同站音频。</p>
        <pre>/**
 * @name 我的录音
 * @qing-plugin 1
 * @origin https://example.org
 */
function getTracks() {
  return ['01', '02'].map(id => ({
    title: '录音 ' + id, url: '/' + id + '.wav', download: true
  }))
}</pre>
      </details>
      </details>
      <template v-for="(s,i) in sources" :key="s.id">
      <div class="line provider">
        <div class="tile" :class="{pending:s.script}"><G :name="s.script?'link':'online'"/></div>
        <div class="meta"><strong :title="s.name">{{s.name}} <em>{{s.version}}</em></strong>
          <small v-if="s.lx?.updateNotice">{{s.lx.updateNotice}} · 当前版本已初始化</small>
          <small v-if="s.lx" class="capabilities"><span v-for="c in s.lx.sources" :key="c.source" :title="c.qualities.join(' / ')||'原音质'">{{platforms[c.source]||c.source}}</span></small>
          <small v-if="s.lx?.api" :title="s.lx.api">解析 · {{s.lx.api}}</small>
          <small>{{s.script?(s.lx?(s.lx.sources.some(c=>c.search)?'可搜歌 · 待连接':'仅解析地址 · 脚本本身不含歌曲'):'旧脚本记录 · 请重新导入本机 JS 检测'):(s.searchSite?'在线搜索 · ':s.plugin?'插件曲单 · ':'')+s.songs.length+' 首 · '+(s.enabled?'已启用':'已停用')}}</small>
        </div>
        <div class="actions">
        <button v-if="s.lx?.sources.some(c=>c.search)" :disabled="saving" @click="reuse='';configure(s)">{{s.searchSite?'站点设置':'连接搜索'}}</button>
        <button v-if="s.enabled&&(s.searchSite||s.songs.length)" @click="startDiscovery('',s)">搜索此曲库</button>
        <button v-if="s.lx&&!s.searchSite&&configuring!==s.id" :disabled="saving" @click="bind(s)">{{s.script?'导入曲目清单':'更换曲单'}}</button>
        <button v-if="s.lx&&!s.searchSite&&configuring!==s.id" :disabled="saving" @click="reuse='';linking=linking===s.id?'':s.id;catalogUrl='';configuring='';bindingPlatform=s.lx.sources[0].source">{{linking===s.id?'收起':'连接目录'}}</button>
        <button v-if="s.lx&&!s.searchSite&&enabled.some(src=>src.id!==s.id&&src.songs.length)" :disabled="saving" @click="linking=configuring=libraryId='';reuse=reuse===s.id?'':s.id">{{reuse===s.id?'收起曲库':'已有曲库'}}</button>
        <button v-if="s.origin" title="刷新曲库" :disabled="saving" @click="load(s.origin,s)"><G name="refresh"/></button>
        <button v-if="i&&!s.script" title="提高优先级" @click="modify(i,'up')">上移</button>
        <button v-if="!s.script" @click="modify(i,'toggle')">{{s.enabled?'停用':'启用'}}</button>
        <button :disabled="saving" title="移除音源" @click="modify(i,'remove')"><G name="close"/></button>
        </div>
      </div>
      <form v-if="s.lx&&reuse===s.id" class="bar configure" @submit.prevent="libraryId&&bind(s,'',compatible.find(c=>c.id===libraryId))">
        <template v-if="compatible.length">
          <select v-model="libraryId" aria-label="兼容曲库" required>
            <option disabled value="">选择已有曲库</option>
            <option v-for="c in compatible" :key="c.id" :value="c.id">{{c.name}} · {{c.songs.length}} 首</option>
          </select>
          <button :disabled="saving||!libraryId">使用此曲库</button>
        </template>
        <small v-else>暂无兼容曲库。需要相同平台的曲目 ID、可用音质和同一音频站点。</small>
      </form>
      <form v-if="s.lx&&configuring===s.id" class="bar configure" @submit.prevent="connect(s)">
        <label>音频站点<input v-model="audioSite" type="url" placeholder="https://music.example.org" required></label>
        <label>解析站点<input v-model="resolver" type="url" placeholder="默认与音频同站"></label>
        <label class="include-search"><input type="checkbox" v-model="includeSearch">在「可直接播放」中也向此音源发送搜索词</label>
        <label class="include-search"><input type="checkbox" v-model="matchDirectory">搜索网易云目录时也向此音源发送搜索词，自动匹配录音</label>
        <button class="cta" :disabled="saving">连接并搜歌</button>
      </form>
      <form v-if="s.lx&&linking===s.id" class="bar" @submit.prevent="bind(s,catalogUrl)">
        <select v-if="s.lx.sources.length>1" v-model="bindingPlatform" aria-label="目录对应的音源"><option v-for="p in s.lx.sources" :key="p.source" :value="p.source">{{p.source}}</option></select>
        <input v-model="catalogUrl" type="url" required placeholder="HTTPS 目录或曲单地址" aria-label="授权曲单网址">
        <button :disabled="saving||!catalogUrl.trim()">读取并绑定</button>
        <small style="width:100%">目录文件名（不含扩展名）用作曲目 ID，需与插件一致。目录绑定默认仅播放。</small>
      </form>
      </template>
      <div v-if="!sources.length&&section==='sources'" class="blank"><G name="online"/>还没有音源，导入本地 JS 或粘贴曲库地址即可开始。</div>
      <button class="clean" :disabled="saving" @click="clearCache">清理播放缓存</button>
    </template>
    <template v-else-if="section==='downloads'">
      <div class="bar"><div class="meta"><strong>下载目录</strong><small :title="destination">{{destination}}</small></div><button :disabled="!!active" @click="folder(true)"><G name="folder"/>更改</button></div>
      <p class="help">下载完成后自动加入本地媒体。暂停后继续会重新传输。退出青影将结束未完成的任务。</p>
      <div v-if="!tasks.length" class="blank"><G name="download"/>暂无下载任务</div>
      <div v-for="t in tasks" class="line" :key="t.job">
        <div class="meta"><strong>{{t.song.title}} · {{t.variant.quality}}</strong>
          <small :title="t.path||t.error">{{t.status}} · {{t.error||t.path||mb(t.bytes)+(t.total?' / '+mb(t.total):'')}}</small>
          <progress v-if="t.status==='下载中'" :value="t.total?t.bytes:undefined" :max="t.total||1"/>
        </div>
        <button v-if="['等待中','下载中'].includes(t.status)" @click="change(t,'已暂停')">暂停</button>
        <button v-if="['已暂停','失败'].includes(t.status)" @click="change(t,'等待中')">{{t.status==='失败'?'重试':'继续'}}</button>
        <button v-if="!['已保存','已取消'].includes(t.status)" @click="change(t,'已取消')">取消</button>
      </div>
    </template>
    <template v-else>
      <form v-if="section==='lists'" class="bar" @submit.prevent="create">
        <select v-if="list" :value="list.id" @change="listId=($event.target as HTMLSelectElement).value" aria-label="当前歌单"><option v-for="l in lists" :value="l.id" :key="l.id">{{l.name}}</option></select>
        <button type="button" v-if="list" @click="removeList" title="删除歌单"><G name="close"/></button>
        <input v-model="draft" placeholder="新歌单名称" maxlength="50" required><button>创建</button>
      </form>
      <div class="bar">
        <select v-if="section==='tracks'" v-model="selected" aria-label="选择曲库">
          <option value="">全部曲库</option><option v-for="s in enabled" :key="s.id" :value="s.id">{{s.name}}</option>
        </select>
        <select v-if="providers.length>1" v-model="platform" aria-label="搜索平台"><option v-for="p in providers" :key="p.source" :value="p.source">{{p.source}}</option></select>
        <small class="meta">{{results.length}} 首{{savedPages.length?' · '+savedPages.length+' 个歌曲页':''}}</small>
        <button v-if="results.length" class="cta" @click="emit('play',results[0],results)"><G name="play"/>全部播放</button>
        <button v-if="available.length" @click="enqueue(available)" :title="'下载当前筛选中允许保存的 '+available.length+' 首歌曲'">全部下载 ({{available.length}})</button>
      </div>
      <div v-for="{item,playable} in savedPages" :key="item.id" class="line song">
        <span class="tile" style="--h:162"><G name="online"/></span>
        <span class="meta"><strong>{{item.title}}</strong><small>{{item.artist}} · 网易云歌曲页</small></span>
        <button v-if="playable" @click="emit('play',playable,[playable])">播放</button>
        <button title="在浏览器打开网易云歌曲页" @click="run(()=>invoke('music_page',{id:item.id}))">官网 ↗</button>
        <button title="取消收藏歌曲页" class="liked" aria-pressed="true" @click="run(async()=>toggleBookmark(item))"><G name="heart"/></button>
      </div>
      <div v-if="!results.length&&!savedPages.length" class="blank"><G name="audio"/>{{searching?'正在搜索…':remote&&!hitKeys?'输入歌名或歌手，按回车在线搜索':filter?'没有匹配的音乐':section==='liked'?'点歌曲旁的爱心，收藏会出现在这里':section==='lists'?'在曲库中点 + 将歌曲加入歌单':'请添加或启用个人曲库'}}
        <button v-if="!remote" @click="go(enabled.length?'tracks':'sources')">{{enabled.length?'浏览曲库':'管理音源'}}</button>
      </div>
      <div class="line song" v-for="(s,i) in filtered.slice(0,limit)" :class="{live:playing===s.key}" :key="s.key">
        <button class="track" :title="'播放 '+s.title" @click="play(s)">
          <span class="tile" :style="{'--h':(s.title.charCodeAt(0)*13+i*19)%360}"><img v-if="s.cover" :src="s.cover" alt="" loading="lazy"><G v-else :name="playing===s.key?'volume':'play'"/></span>
          <span class="meta"><strong>{{s.title}}</strong><small>{{[s.artist,s.album].filter(Boolean).join(' · ')||'个人曲库'}}</small></span>
          <span>播放</span>
        </button>
        <select v-if="s.variants.length>1" aria-label="播放和下载音质" :value="choices[s.key]||0" @change="choices[s.key]=Number(($event.target as HTMLSelectElement).value)">
          <option v-for="(v,j) in s.variants" :key="v.url" :value="j">{{v.quality}}</option>
        </select>
        <small v-else>{{variant(s).quality}}</small>
        <button title="收藏歌曲" :aria-pressed="liked.has(s.key)" :class="{liked:liked.has(s.key)}" @click="emit('like',onlineRow(s))"><G name="heart"/></button>
        <button v-if="section==='lists'&&list" title="从歌单移除" @click="list.keys=list.keys.filter(k=>k!==s.key)"><G name="close"/></button>
        <button v-else title="添加到歌单" @click="adding=s;draft=''"><G name="open"/></button>
        <button :title="s.download?'下载歌曲':'曲库未授权下载'" :disabled="!s.download" @click="enqueue([s])"><G name="download"/>{{s.download?'下载':'仅播放'}}</button>
      </div>
      <div v-for="row in localHits.slice(0,Math.max(0,limit-filtered.length))" class="line song" :key="row.path" :class="{live:playing===row.path}">
        <button class="track" :title="'播放 '+row.title" @click="emit('play',row,results)">
          <span class="tile" style="--h:165"><G name="play"/></span>
          <span class="meta"><strong>{{row.title}}</strong><small>本地音乐 · {{row.ext.toUpperCase()}}</small></span>
        </button>
        <button title="收藏本地歌曲" :aria-pressed="liked.has(row.path)" :class="{liked:liked.has(row.path)}" @click="emit('like',row)"><G name="heart"/></button>
      </div>
      <button v-if="results.length>limit" class="clean" @click="limit+=80">显示更多</button>
      <button v-else-if="more" class="clean" :disabled="searching" @click="search(true)">{{searching?'搜索中…':'下一页'}}</button>
    </template>
  </div>
  <div v-if="adding" class="veil" @click.self="adding=undefined" @keydown.esc.stop="adding=undefined">
    <div role="dialog" aria-label="添加到歌单" class="dialog">
      <div class="bar"><strong class="meta">添加到歌单</strong><button title="取消" @click="adding=undefined"><G name="close"/></button></div>
      <button v-for="l in lists" :key="l.id" class="choice" @click="add(l.id)"><G name="queue"/>{{l.name}}</button>
      <form class="bar" @submit.prevent="create"><input v-model="draft" maxlength="50" placeholder="新歌单名称" required><button>新建并加入</button></form>
    </div>
  </div>
</section>
</template>
<style scoped>
.cloud{--soft:color-mix(in srgb,var(--tint) 11%,transparent);padding:24px clamp(14px,3vw,35px) 0;position:relative;container-type:inline-size}
.heading,.switch,.bar,.line,.track,.search,.notice{display:flex;align-items:center;gap:10px}
.heading,.notice{justify-content:space-between}
.switch{gap:clamp(10px,2.7cqw,28px);border-bottom:1px solid var(--line);margin-top:10px;overflow-x:auto;flex:none}
.switch svg{width:16px;height:16px}
.switch button:last-child{margin-left:auto}
.switch button{padding:10px 0 12px;color:var(--muted);border-radius:0;border-bottom:2px solid transparent;white-space:nowrap}
.switch button[aria-pressed=true]{color:var(--a);border-color:var(--tint);font-weight:650}
.switch b{font-size:11px}
.cloud button:hover{background:var(--soft)}
.body{flex:1;min-height:0;padding:18px 2px 32px;overflow:auto}
.search,input:not([type=search]),.bar button,.blank button,.clean{border:1px solid var(--line);border-radius:10px;background:var(--panel);padding:9px 12px}
.search{padding:0 10px;color:var(--muted)}
input:not([type=search]){min-width:60px;flex:1}
input::placeholder{color:var(--muted)}
.intro{position:relative;isolation:isolate;overflow:hidden;border-radius:20px;background:radial-gradient(circle at 80% 70%,#51d7c757,transparent 62%),linear-gradient(120deg,#142731,#16212e);padding:30px;color:white;margin-bottom:18px}
.intro small{color:#8df8da;letter-spacing:3px;font-size:10px;font-weight:700}
.intro h2{margin:14px 0 7px;font-size:24px}
.intro p{color:#d7e9e9;font-size:13px;margin-bottom:18px}
.api{display:flex;align-items:center;gap:8px;flex-wrap:wrap;font-size:13px}
.api input{max-width:305px}
.api{margin-top:13px}
.api-help{display:block;margin-top:6px}
.intro.compact{display:grid;grid-template-columns:1fr auto;align-items:center;column-gap:12px;padding:20px 24px;border-radius:16px}
.compact h2{margin:0;font-size:19px}
.compact p{margin:6px 0 0}
.compact .bar{grid-column:2;grid-row:1/3;margin:0}
.body:has(.compact){display:flex;flex-direction:column}
.body:has(.compact)>*{flex:none}
.body:has(.compact) .intro{order:-2}
.guide{order:2}
.advanced{overflow-wrap:anywhere}
.line.provider{padding:16px;gap:12px;border:1px solid var(--line);border-radius:16px;background:var(--panel);margin-bottom:10px}
.actions{display:flex;flex-wrap:wrap;align-items:center;justify-content:flex-end;gap:3px;margin-left:auto}
.actions button:first-child:not(:only-child){background:var(--soft);color:var(--a)}
@container(max-width:720px){.provider .actions{width:100%;border-top:1px solid var(--line);padding-top:8px}}
.provider .tile{width:45px;height:45px;border-radius:14px}
.provider .pending{color:light-dark(#9c5218,#ffd191);background:#edab4722}
.provider em{font-style:normal;font-size:12px;color:var(--muted);font-weight:500}
.provider button{padding:8px;font-size:13px}
.provider .capabilities{display:flex;gap:5px;flex-wrap:wrap;margin:7px 0}
.capabilities span{background:var(--soft);padding:2px 6px;border-radius:5px}
.body .clean{align-self:start;margin:5px 0 12px}
.body .song:hover{background:var(--panel);border-radius:12px}
.body .song .track{gap:14px}
@container(max-width:640px){.switch svg{display:none}.provider .meta{flex-basis:70%}.provider .tile{width:36px;height:36px}.intro.compact{padding:16px}.heading .search{max-width:63%}.heading h1{font-size:22px}.search input{flex:1}}
.grooves{width:clamp(180px,36cqw,340px);aspect-ratio:1;position:absolute;right:-3%;top:9%;border-radius:50%;background:repeating-radial-gradient(#10222a 0 2px,#27383d 2.5px 3px);box-shadow:0 18px 35px #051313aa,0 0 0 1px #a9fcfa52;display:grid;place-items:center;z-index:-1}
.grooves:after,.grooves i{content:"";position:absolute;border-radius:50%;inset:0;background:conic-gradient(#fff0,#a7f4ef46 10%,#fff0 30% 50%,#a7f4ef46 61%,#fff0 79%)}
.grooves i{inset:32%;background:radial-gradient(#0b202b 5%,#83edd5 6%,#58c3ba 72%);border:3px solid #15272d}
.cloud .cta,.cloud .cta:hover{background:#93eed5;color:#103328;border:0;font-weight:650;padding:10px 16px}
.help,details,.notice{font-size:13px;color:var(--muted);margin:10px 0 16px}
summary{cursor:pointer;color:var(--a)}
pre{padding:12px;overflow:auto;background:var(--panel);border-radius:12px}
.notice{padding:0 10px;background:var(--soft);border-radius:10px;margin-bottom:0;overflow-wrap:anywhere}
.notice span{flex:1;padding:9px 0}
.notice button{flex:none;white-space:nowrap}
.bad{color:light-dark(#ac233b,#ffafaa)}
.bar{flex-wrap:wrap;margin-bottom:11px}
.configure{background:var(--soft);padding:16px;border-radius:14px;align-items:end}
.line:not(.song){flex-wrap:wrap}
.line:not(.song) .meta{min-width:145px}
.configure label{display:grid;flex:1;gap:6px;min-width:175px;font-size:12px}
.configure .include-search{display:flex;align-items:center;flex-basis:100%;order:1;cursor:pointer}
.configure .include-search input{width:16px;height:16px;min-width:0;flex:none;accent-color:var(--a)}
.search button{white-space:nowrap;color:var(--a);font-weight:600}
.search input{min-width:0}
.links small{width:100%;color:var(--muted)}
.links input[type=url]{min-width:min(205px,100%)}
select{max-width:155px;text-overflow:ellipsis}
.meta{min-width:0;text-align:left;flex:1}
.meta strong,.meta small{display:block;text-overflow:ellipsis;overflow:hidden;white-space:nowrap}
.meta small{margin-top:4px}
.meta .capabilities{white-space:normal;overflow-wrap:anywhere;color:var(--a)}
.line{padding:10px 0;border-bottom:1px solid var(--line);gap:5px;min-height:62px}
.tile{display:grid;place-items:center;flex:none;width:40px;height:40px;border-radius:11px;color:var(--a);background:var(--soft)}
.song .tile{background:linear-gradient(138deg,hsl(var(--h) 49% 45%),hsl(calc(var(--h) + 46) 44% 23%));color:white}
.tile img{width:40px;height:40px;object-fit:cover;border-radius:inherit}
.track{min-width:0;flex:1;padding:3px}
.live strong{color:var(--a)}
.clean{margin-top:20px}
progress{display:block;width:100%;height:5px;margin-top:8px;accent-color:var(--tint)}
.blank{min-height:180px;display:grid;align-content:center;justify-items:center;gap:14px;color:var(--muted)}
.blank svg{width:34px;height:34px}
.veil{position:absolute;inset:0;background:#050f1c6b;display:grid;place-items:center;z-index:2}
.dialog{background:light-dark(#f9fbff,#17232e);border:1px solid var(--line);padding:18px;border-radius:18px;box-shadow:0 12px 64px #0004;width:min(360px,96%);max-height:90%;overflow:auto}
.choice{width:100%;justify-content:flex-start;overflow-wrap:anywhere;margin-bottom:7px}
@container(max-width:560px){.grooves{right:-100px;opacity:.55}.line button{padding:6px}.switch{gap:13px}.intro{padding:21px}.bar button{padding:8px}.line select{max-width:80px}}
</style>
