<script setup lang="ts">
import {computed,ref,onMounted,onUnmounted,nextTick} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {discovery as state,findListings,findRecordings,recordingIndex,bookmarks,toggleBookmark,preferRecording,preferred,type Listing} from './discovery'
import {searchTracks} from './musicSearch'
import {addLink,isAudioLink,onlineRow,keepRecordings,songs,sources,catalog,enqueue,choices,searchRemote,rememberHits,variant,type Song} from './online'
import type {Row} from './player'
import G from './Glyph.vue'
const props=defineProps<{query:string,local:Row[],likes:string[],playing?:string,scanning?:boolean}>()
const emit=defineEmits<{play:[row:Row,items:Row[]],like:[row:Row],add:[song:Song],submitted:[],manage:[],folder:[]}>()
const busy=ref(false),error=ref(''),input=ref<HTMLInputElement>()
const plugins=computed(()=>sources.value.flatMap(source=>source.enabled&&source.searchSite?
  source.lx?.sources.filter(p=>p.search).map(p=>({key:source.id+':'+p.source,source,platform:p.source}))||[]:[]))
const plugin=computed(()=>plugins.value.find(p=>p.key===state.value.provider))
const permission=computed(()=>state.value.provider==='wy'?'matchDirectory':'includeSearch')
const included=computed(()=>plugins.value.filter(p=>p.source[permission.value]))
const combinedNames=computed(()=>[...new Set(included.value.map(p=>p.source.name))].join('、'))
const warnings=ref<string[]>([])
const match=computed(()=>recordingIndex(props.local,songs.value))
const picking=ref<Listing>(),term=ref(''),onlyPlayable=ref(false)
const libraryName=computed(()=>new Map(sources.value.filter(s=>s.enabled).flatMap(s=>s.songs.map(song=>[song.key,s.name] as const))))
const available=computed(()=>[
  ...props.local.filter(r=>r.kind==='audio'),
  ...songs.value.map(onlineRow)
])
const matches=computed(()=>searchTracks(available.value,term.value).slice(0,80))
const localLimit=ref(60)
const playable=computed(()=>state.value.provider==='playable')
const direct=computed(()=>isAudioLink(state.value.word.trim()))
const libraryHits=computed(()=>playable.value&&state.value.submitted?searchTracks(available.value,state.value.submitted):[])
const playAfterPick=ref(false)
const pickDialog=ref<HTMLDialogElement>()
function chooseRecording(id:number,start=false){
  playAfterPick.value=start
  picking.value=state.value.items.find(s=>s.id===id)
  term.value=picking.value?.title||''
  void nextTick(()=>pickDialog.value?.showModal())
}
function associate(path?:string){
  if(!picking.value)return
  try{
    preferRecording(picking.value.id,path)
    pickDialog.value?.close()
    const row=path&&available.value.find(r=>r.path===path)
    if(playAfterPick.value&&row)play(row)
  }
  catch(e){error.value=String(e);pickDialog.value?.close()}
}
const rows=computed(()=>{
  const current=state.value
  if(current.provider==='wy')return current.items.map(item=>{
    const {row,song}=match.value(item)
    const playable=row||(song?onlineRow(song):undefined)
    return {key:String(item.id),title:item.title,artist:item.artist,album:item.album,id:item.id,
      duration:item.seconds?Math.floor(item.seconds/60)+':'+String(item.seconds%60).padStart(2,'0'):'',
      row:playable,song}
  })
  const hits=new Map(libraryHits.value.map(row=>[row.path,row]))
  for(const s of current.recordings){
    const song=catalog.value.get(s.key)||(s.key.startsWith('qing:public-commons:')?s:undefined)
    if(song&&!hits.has(song.key))hits.set(song.key,onlineRow(song))
  }
  const fresh=new Map(current.recordings.map(s=>[s.key,s]))
  return Array.from(hits.values(),row=>{
    const song=catalog.value.get(row.path)||fresh.get(row.path)
    return {key:row.path,title:row.title,artist:song?.artist||libraryName.value.get(row.path)||'本地音乐',
      album:song?.album||(!song?row.ext.toUpperCase():''),id:0,duration:'',row,song}
  })
})
const queue=computed(()=>Array.from(new Map(rows.value.flatMap(r=>r.row?[[r.row.path,r.row] as const]:[])).values()))
const visible=computed(()=>playable.value?rows.value.slice(0,localLimit.value):onlyPlayable.value?rows.value.filter(r=>r.row):rows.value)
const downloads=computed(()=>rows.value.flatMap(r=>r.song?.download?[r.song]:[]))
const selectedSource=computed(()=>sources.value.find(s=>'library:'+s.id===state.value.provider&&s.enabled&&!s.searchSite))
const libraries=computed(()=>sources.value.filter(s=>s.enabled&&!s.searchSite&&s.songs.length))
const idle=computed(()=>!state.value.submitted&&!busy.value&&!error.value)
const history=ref<string[]>([])
try{
  const raw=JSON.parse(localStorage.getItem('music:queries')||'[]')
  if(Array.isArray(raw))history.value=raw.filter(s=>typeof s==='string'&&s.length<=120).slice(0,10)
}catch{}
function remember(words:string[]){
  history.value=words.slice(0,10)
  try{localStorage.setItem('music:queries',JSON.stringify(history.value))}catch{}
}
let generation=0
function clear(){
  warnings.value=[]
  generation++
  error.value=''
  onlyPlayable.value=false
  localLimit.value=60
  busy.value=false
  Object.assign(state.value,{submitted:'',next:0,items:[],recordings:[]})
}
function choose(provider:string){
  if(state.value.provider===provider)return
  clear()
  state.value.provider=provider
  if(state.value.word.trim())void search()
  else input.value?.focus()
}
function use(word:string){state.value.word=word;void search()}
// Only send the original search term to sources opted into combined search.
// One query per platform, never a resolver call per catalog result.
function lookupLibraries(word:string,token:number,merge?:(items:Song[])=>void){
  return included.value.map(async p=>{
    try{
      const res=await searchRemote(p.source,p.platform,word,1)
      if(token!==generation||!res.songs.length)return
      const owner=sources.value.find(s=>s.id===p.source.id)
      if(!owner?.enabled||!owner[permission.value]||owner.lx!==p.source.lx||owner.searchSite!==p.source.searchSite)return
      rememberHits(owner,res.songs)
      merge?.(res.songs)
    }catch(e){if(token===generation)warnings.value.push(p.source.name+' · '+p.platform+'：'+String(e).replace(/^Error: /,''))}
  })
}
async function search(append=false){
  const view=state.value,word=view.word.trim()
  if(!word||busy.value)return
  if(!append)clear()
  const token=++generation,offset=append?view.next:0
  busy.value=true
  error.value=''
  try{
    if(direct.value){
      const row=onlineRow(addLink(word))
      view.word=''
      emit('play',row,[row])
      return
    }
    if(/^https?:\/\//i.test(word))throw Error('这是网页地址，请输入歌名或粘贴个人音频文件直链。')
    if(word.length>120)throw Error('搜索词请控制在 120 个字符以内')
    if(playable.value){
      view.submitted=word
      remember([word,...history.value.filter(w=>w!==word)])
      const merge=(items:Song[])=>{
        view.recordings=Array.from(new Map([...view.recordings,...items].map(s=>[s.key,s])).values())
      }
      // Keep local and successful results usable while each provider finishes.
      const jobs=append?[]:lookupLibraries(word,token,merge)
      jobs.push(findRecordings(word,offset).then(result=>{
        if(token!==generation)return
        merge(result.songs)
        view.next=result.next
      }).catch(e=>{if(token===generation)error.value=String(e).replace(/^Error: /,'')}))
      await Promise.all(jobs)
      return
    }else if(view.provider==='wy'){
      const matching=append?[]:lookupLibraries(word,token)
      const result=await findListings(word,offset)
      if(token!==generation)return
      view.items=Array.from(new Map([...view.items,...result.items].map(s=>[s.id,s])).values())
      view.next=result.next
      view.submitted=word
      await Promise.all(matching)
      if(token!==generation)return
    }else if(selectedSource.value){
      const found=searchTracks(selectedSource.value.songs,word)
      view.recordings=found.slice(0,offset+40)
      view.next=found.length>view.recordings.length?view.recordings.length:0
    }else{
      const source=plugin.value
      if(!source&&view.provider!=='commons')throw Error('曲库已停用，请重新选择搜索范围')
      const result=source?await searchRemote(source.source,source.platform,word,offset||1):await findRecordings(word,offset)
      if(token!==generation)return
      if(source&&result.songs.length)rememberHits(source.source,result.songs)
      view.recordings=Array.from(new Map([...view.recordings,...result.songs].map(s=>[s.key,s])).values())
      view.next='next' in result?result.next:result.more?(offset||1)+1:0
    }
    view.submitted=word
    remember([word,...history.value.filter(w=>w!==word)])
  }catch(e){if(token===generation)error.value=String(e).replace(/^Error: /,'')}
  finally{if(token===generation)busy.value=false}
}
function keep(items:Song[]){
  try{
    if(state.value.provider==='commons'||playable.value)keepRecordings(items.filter(s=>s.key.startsWith('qing:public-commons:')))
    return true
  }catch(e){error.value=String(e).replace(/^Error: /,'');return false}
}
function play(row:Row,all=false){
  if(playable.value&&!all&&(!row.online||catalog.value.has(row.path))){
    emit('play',row,queue.value.filter(r=>!r.online||catalog.value.has(r.path)))
    return
  }
  if(!state.value.recordings.length||keep(state.value.recordings))emit('play',row,queue.value)
  else if(!row.online||catalog.value.has(row.path))emit('play',row,queue.value.filter(r=>!r.online||catalog.value.has(r.path)))
}
async function openPage(id:number){
  try{await invoke('music_page',{id})}catch(e){error.value=String(e)}
}
function bookmark(id:number){
  const item=state.value.items.find(s=>s.id===id)
  if(item)try{toggleBookmark(item)}catch(e){error.value=String(e)}
}
onMounted(()=>{
  if(!['playable','wy','commons'].includes(state.value.provider)&&!plugin.value&&!selectedSource.value){
    clear()
    state.value.provider='playable'
  }
  if(props.query){clear();use(props.query);emit('submitted')}
  else if(!state.value.submitted)input.value?.focus()
})
onUnmounted(()=>generation++)
</script>
<template>
<div class="finder">
  <div class="console" :class="{splash:idle}">
    <div v-if="idle" class="record" aria-hidden="true"><i/><b/></div>
    <div v-if="idle" class="signal"><G name="eq"/> QING AUDIO</div>
    <h2 v-if="idle">今天想听什么？</h2>
    <form class="lookup" @submit.prevent="search()">
      <G name="search"/>
      <input ref="input" v-model="state.word" type="search" aria-label="在线搜歌" maxlength="4096" @input="clear"
        :placeholder="state.provider==='commons'?'搜索公开录音，试试 Chopin':'歌名、歌手或个人音频直链'">
      <button :disabled="busy||!state.word.trim()">{{busy?'搜索中…':direct?'播放':'搜索'}}</button>
    </form>
    <div class="pick">
      <button type="button" :aria-pressed="playable" @click="choose('playable')">可直接播放</button>
      <button type="button" :aria-pressed="state.provider==='wy'" @click="choose('wy')">网易云目录</button>
      <button type="button" :aria-pressed="state.provider==='commons'" @click="choose('commons')">公开录音</button>
      <select v-if="plugins.length||libraries.length" :value="plugin||selectedSource?state.provider:''" aria-label="选择已连接音源" @change="choose(($event.target as HTMLSelectElement).value)">
        <option value="" disabled>我的音源</option>
        <option v-for="p in plugins" :key="p.key" :value="p.key">{{p.source.name}} · {{p.platform}}</option>
        <option v-for="s in libraries" :key="s.id" :value="'library:'+s.id">{{s.name}}</option>
      </select>
    </div>
  </div>
  <div v-if="playable||state.provider==='wy'" class="hint">
    <G name="disc"/><span>{{playable?'本地音乐、已连接曲库与公开录音':'自动匹配本地和曲库音频'}}{{combinedNames?' · 联网搜索：'+combinedNames:''}} · 本地 {{local.filter(r=>r.kind==='audio').length}} 首</span>
    <button type="button" :disabled="scanning" @click="emit('folder')"><G name="folder"/>{{scanning?'扫描中…':'添加音乐文件夹'}}</button>
  </div>
  <p v-else-if="state.provider==='commons'" class="hint"><G name="disc"/>Wikimedia Commons · 公有领域与 CC0 录音，可播放和下载。</p>
  <p v-else class="hint"><G name="eq"/>{{selectedSource?'搜索曲库':'联网搜索'}} · {{selectedSource?.name||plugin?.source.name}}</p>
  <div v-if="error" role="alert">{{error}}{{playable&&queue.length?'。仍可播放本地与曲库结果。':''}} <button @click="search(!!state.next)">重试</button></div>
  <div v-if="warnings.length" role="alert">{{warnings.join('；')}} <button :disabled="busy" @click="search()">重试</button></div>
  <div v-if="idle" class="suggest">
    <section v-if="playable&&plugins.length"><div><G name="online"/>我的在线音源</div>
      <button v-for="p in plugins" :key="p.key" @click="choose(p.key)">{{p.source.name}} · {{p.platform}}</button>
    </section>
    <section v-if="history.length"><div><G name="recent"/>最近搜索 <button @click="remember([])">清空</button></div>
      <button v-for="q in history" :key="q" @click="use(q)">{{q}}</button>
    </section>
    <section v-if="selectedSource" class="artists"><div><G name="disc"/>{{selectedSource.name}} · {{selectedSource.songs.length}} 首</div>
      <div class="albums">
        <button v-for="(s,i) in selectedSource.songs.slice(0,3)" :key="s.key" :title="s.title" @click="emit('play',onlineRow(s),selectedSource.songs.map(onlineRow))">
          <span :class="'artwork art'+i" aria-hidden="true"><i/></span><strong>{{s.title}}</strong><G name="play"/>
        </button>
      </div>
    </section>
    <section v-else-if="playable&&available.length" class="artists"><div><G name="disc"/>从曲库播放</div>
      <div class="albums">
        <button v-for="(r,i) in available.slice(0,3)" :key="r.path" :title="r.title" @click="emit('play',r,available)">
          <span :class="'artwork art'+i" aria-hidden="true"><i/></span><strong>{{r.title}}</strong><G name="play"/>
        </button>
      </div>
    </section>
    <section v-else-if="!plugin&&!selectedSource" class="artists"><div><G name="disc"/>{{state.provider==='wy'?'探索音乐':'探索公开录音'}}</div>
      <div class="albums">
        <button v-for="(q,i) in state.provider==='wy'?['Beyond','周杰伦','邓紫棋']:['Chopin','Mozart','Beethoven']" :key="q" @click="use(q)">
          <span :class="'artwork art'+i" aria-hidden="true"><i/></span><strong>{{q}}</strong><G name="arrow"/>
        </button>
      </div>
    </section>
  </div>
  <div v-if="state.submitted" class="summary">
    <span>{{playable?queue.length+' 首可播放'+(busy?' · 正在查找更多录音…':''):rows.length+' 条结果 · '+queue.length+' 首可播放'}}{{state.provider==='wy'&&busy?' · 正在匹配…':''}}</span>
    <button v-if="state.provider==='wy'&&queue.length&&rows.length!==queue.length" :aria-pressed="onlyPlayable" @click="onlyPlayable=!onlyPlayable">仅可播放</button>
    <button v-if="queue.length" class="listen" @click="play(queue[0],true)"><G name="play"/>全部播放</button>
    <button v-if="downloads.length" title="下载可保存项" @click="enqueue(downloads)"><G name="download"/>下载 {{downloads.length}} 首</button>
  </div>
  <div v-if="busy&&!state.submitted" class="loading" role="status"><G name="eq"/>正在搜索「{{state.word}}」…</div>
  <div v-for="(r,i) in visible" :key="r.key" class="hit" :class="{live:r.row&&r.row.path===playing}">
    <button class="primaryHit" :title="(r.row?'播放 ':'选择录音 · ')+r.title" @click="r.row?play(r.row):chooseRecording(r.id,true)">
      <span class="index"><G v-if="r.row" :name="r.row.path===playing?'volume':'play'"/><template v-else>{{String(i+1).padStart(2,'0')}}</template></span>
      <span class="meta"><strong>{{r.title}}</strong><small>{{[r.artist,r.album].filter(Boolean).join(' · ')}}</small></span>
    </button>
    <small v-if="r.duration" class="duration">{{r.duration}}</small>
    <button v-if="r.id" class="binding" :class="{chosen:preferred[r.id]===r.row?.path&&!!r.row}" :title="r.row?'更换录音 · '+(libraryName.get(r.row.path)||'本地'):'选择录音'" @click="chooseRecording(r.id,!r.row)"><G name="link"/>{{r.row?'':'选择录音'}}</button>
    <template v-if="r.row">
      <select v-if="r.song&&r.song.variants.length>1" :value="choices[r.song.key]||0" @change="choices[r.song.key]=Number(($event.target as HTMLSelectElement).value)" aria-label="音质">
        <option v-for="(v,n) in r.song.variants" :key="n" :value="n">{{v.quality}}</option>
      </select>
      <small v-else>{{r.song?variant(r.song).quality:'本地'}}</small>
      <button class="playOne" @click="play(r.row)">播放</button>
      <button title="收藏歌曲" :aria-pressed="likes.includes(r.row.path)" @click="(!r.song||keep([r.song]))&&emit('like',r.row)"><G name="heart"/></button>
      <button v-if="r.song" title="添加到歌单" @click="keep([r.song])&&emit('add',r.song)"><G name="open"/></button>
      <button v-if="r.song?.download" title="下载歌曲" @click="enqueue([r.song])"><G name="download"/></button>
    </template>
    <template v-else>
      <button title="收藏歌曲页" :aria-pressed="bookmarks.some(b=>b.id===r.id)" @click="bookmark(r.id)"><G name="heart"/></button>
      <button class="out" title="在浏览器打开网易云歌曲页" @click="openPage(r.id)">官网<G name="external"/></button>
    </template>
  </div>
  <p v-if="state.submitted&&!rows.length&&!busy&&!error&&!warnings.length">{{state.next?'本页暂无符合条件的录音，可继续翻页。':playable?'未找到可直接播放的音频。可添加音乐文件夹，或选择其他已连接的音源。':'没有匹配的结果，换个关键词试试。'}}</p>
  <button v-if="playable&&rows.length>localLimit" class="next" @click="localLimit+=60">显示更多</button>
  <button v-else-if="state.next" class="next" :disabled="busy" @click="search(true)">{{busy?'加载中…':'加载更多'}}</button>
  <dialog ref="pickDialog" aria-label="关联录音" @close="picking=undefined" @click.self="pickDialog?.close()">
    <section v-if="picking" class="selector">
      <div><h3>{{playAfterPick?'选择录音并播放':'更换录音'}}</h3><button title="关闭" @click="pickDialog?.close()"><G name="close"/></button></div>
      <p>{{picking.title}} · {{picking.artist}}</p>
      <input v-model="term" type="search" autofocus aria-label="筛选录音" placeholder="搜索本地音乐与已连接曲库">
      <div class="options">
        <button v-for="row in matches" :key="row.path" :aria-pressed="preferred[picking.id]===row.path" @click="associate(row.path)">
          <G :name="row.online?'online':'folder'"/><span class="meta"><strong>{{row.title}}</strong>
          <small>{{libraryName.get(row.path)||'本地'}} · {{row.ext.toUpperCase()}} · {{row.online?row.tags:row.path}}</small></span>
        </button>
        <p v-if="!matches.length">没有找到这首歌的音频。可添加音乐文件夹，或清空关键词选择其他版本。</p>
      </div>
      <div><button v-if="preferred[picking.id]" @click="associate()">恢复自动匹配</button><button :disabled="scanning" @click="emit('folder')"><G name="folder"/>添加音乐文件夹</button><button @click="pickDialog?.close();emit('manage')">管理音源</button></div>
    </section>
  </dialog>
</div>
</template>
<style scoped>
.finder{padding:1px 0 18px}
.lookup,.pick,.hit,.primaryHit,.summary,.suggest section>div,.signal,.hint,.loading,.selector>div{display:flex;align-items:center;gap:9px}
.console{position:relative;isolation:isolate}
.splash{background:radial-gradient(ellipse at 66% 155%,#42b99788,transparent 56%),radial-gradient(ellipse at 14% 0%,#263e53,transparent 65%),linear-gradient(105deg,#101d2d,#102c33 65%,#226d68);border-radius:23px;overflow:hidden;color:#f6fffc;padding:24px clamp(20px,4cqw,42px) 26px;box-shadow:inset 0 0 0 1px #ffffff17,0 9px 24px #111a2912}
.signal{font-size:10px;font-weight:700;letter-spacing:2.6px;color:#91ecd6}
.splash h2{margin:9px 0 21px;font-size:clamp(23px,3.7cqw,33px);letter-spacing:.04em}
.record{position:absolute;z-index:-1;right:-3%;top:55%;transform:translateY(-50%) rotate(-22deg);width:42%;aspect-ratio:1;border-radius:50%;box-shadow:-10px 13px 28px #01081175,0 0 0 1px #76e6d256,0 0 0 16px #76e6d20e,0 0 0 17px #76e6d228,0 0 0 33px #76e6d20c,0 0 0 34px #76e6d218;background:repeating-radial-gradient(circle,#09243500 0 2px,#7daaa838 2.4px 3px),conic-gradient(#0d1723,#497477 13%,#142a39 22%,#0b1522 33%,#091922 46%,#477077 60%,#172631 71%,#0a141f 85%,#0d1723)}
.record i,.record b{position:absolute;border-radius:50%;inset:31%;background:radial-gradient(circle,#061525 0 4%,#9ceadc 4.5% 8%,#498e8855 8.5% 9%,transparent 10% 79%),linear-gradient(145deg,#c1ffee,#37b7b3);box-shadow:0 0 0 7px #06171d,0 0 0 8px #74949a66}
.record b{inset:34%;background:none;box-shadow:inset 0 0 0 1px #08252840}
.record b:before{content:'QING';position:absolute;width:100%;top:16%;text-align:center;color:#154a4a;font-size:clamp(8px,1.45cqw,15px);font-weight:800;letter-spacing:.13em}
.lookup{padding:5px 6px 5px 16px;border-radius:14px;border:1px solid var(--line);background:var(--panel);color:var(--muted)}
.splash .lookup{width:63%;min-width:min(365px,100%);background:#f9fffd;color:#365458;border:0;box-shadow:0 5px 15px #00102328}
.lookup:focus-within{border-color:var(--a);box-shadow:0 0 0 3px var(--soft)}
.splash .lookup:focus-within{box-shadow:0 0 0 3px #86f7d84d}
.finder .lookup input{flex:1;min-width:0;width:0;background:none;border:0;outline:none;font-size:15px;color:inherit}
.lookup input::placeholder{color:inherit;opacity:.72}
.finder .lookup button,.finder .summary .listen{background:#91edd6;color:#12382f;padding:10px 22px;border-radius:10px;font-weight:650}
.finder .lookup button:disabled{opacity:.78;cursor:default}
.pick,.summary{flex-wrap:wrap;margin:13px 0 7px}
.splash .pick{max-width:67%;margin:15px 0 0}
.pick button,.pick select,.suggest section>button,.next{background:var(--panel);border:1px solid var(--line);padding:7px 14px;border-radius:20px;font-size:13px}
.pick select{max-width:170px}
.pick button[aria-pressed=true],.summary button[aria-pressed=true],.selector button[aria-pressed=true]{color:var(--a);background:var(--soft)}
.splash .pick :is(button,select){color:#d0e2e8;background:#ffffff0b;border-color:#d3faff2b}
.splash .pick button[aria-pressed=true],.splash .pick :is(button,select):hover{background:#8af0d21f;color:#a5ffe7;border-color:#8af0d26b}
.splash .pick option{background:#152636;color:#f2f9ff}
.pick svg,.hint svg,.out svg{width:15px;height:15px}
p,small,.summary,.loading{color:var(--muted);font-size:13px;line-height:1.6}
.hint{margin:13px 2px 21px;font-size:12px}
.hint span{flex:1}
.hint button{color:var(--a);background:var(--soft);flex:none}
.albums strong{min-width:0;max-width:100%;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.albums button{min-width:0}
.hit .binding{white-space:nowrap}
.selector>div{flex-wrap:wrap}
.suggest section{margin:23px 0 0}
.suggest section>div:first-child{margin-bottom:12px;font-weight:650;font-size:15px}
.suggest section>div:first-child>svg{color:var(--a)}
.suggest section div button{margin-left:auto;font-size:12px;color:var(--muted)}
.suggest section>button{margin:0 8px 7px 0;max-width:100%;overflow-wrap:anywhere}
.suggest .albums{display:grid;grid-template-columns:repeat(3,minmax(0,1fr));gap:13px}
.finder .albums button{background:var(--panel);border:1px solid var(--line);border-radius:16px;margin:0;padding:12px;justify-content:start;color:inherit;font-size:15px;gap:14px}
.albums button:hover{transform:translateY(-2px);box-shadow:0 5px 15px #0001}
.albums svg{margin-left:auto;color:var(--muted);width:16px}
.artwork{display:grid;place-items:center;position:relative;border-radius:10px;overflow:hidden;width:clamp(44px,7cqw,72px);aspect-ratio:1;flex:none}
.art0{background:radial-gradient(circle at 60% 39%,#ffedc2 0 14%,transparent 15%),linear-gradient(165deg,#702855,#f78466 55%,#fec974)}
.art0 i,.art0:after{content:'';position:absolute;inset:30% 0 0;background:#64274a;clip-path:polygon(0 30%,27% 60%,40% 52%,68% 72%,100% 25%,100% 100%,0 100%)}
.art0:after{background:#2e2142;transform:scaleX(-1) translateY(17%)}
.art1{background:repeating-radial-gradient(ellipse 90% 110% at 100% 100%,#d5b9ff 0 2%,transparent 3% 11%),linear-gradient(120deg,#263777,#9171d9)}
.art2{background:linear-gradient(130deg,#113a46,#55bfb3)}
.art2 i{width:66%;aspect-ratio:1;border-radius:50%;background:conic-gradient(#c0ffee,#85ded7,#1c6674,#c0ffee);box-shadow:0 4px 8px #083e55aa}
.art2 i:after{content:'';display:block;margin:30%;width:40%;height:40%;border-radius:50%;background:#194653}
.summary span,.primaryHit,.meta{flex:1;min-width:0}
.summary span{white-space:nowrap}
.hit{gap:6px;min-height:66px;padding:5px 0;border-bottom:1px solid var(--line)}
.primaryHit{padding:4px;text-align:left;justify-content:flex-start;gap:13px}
.index{flex:none;display:grid;place-items:center;background:var(--soft);color:var(--a);width:38px;height:38px;border-radius:12px;font-size:13px}
.meta strong,.meta small{display:block;white-space:nowrap;text-overflow:ellipsis;overflow:hidden}
.meta small{margin-top:4px}
.live strong,.out,.suggest section div button{color:var(--a)}
.duration{font-variant-numeric:tabular-nums;margin:0 8px}
.hit button[aria-pressed=true]{color:#e6577c}
.hit button[aria-pressed=true] :deep(svg){fill:currentColor}
.next{margin:18px auto;display:block}
[role=alert]{background:var(--soft);border-radius:12px;padding:10px 14px;font-size:14px}
.hit:hover{background:var(--panel);border-radius:12px}
.hit .binding{color:var(--muted)}
.hit .chosen,.playOne{color:var(--a)}
.loading{justify-content:center;min-height:130px}
dialog{background:light-dark(#f9fbff,#15222e);color:inherit;border-radius:20px;border:1px solid var(--line);width:min(460px,92vw);padding:0;box-shadow:0 20px 70px #0004}
dialog::backdrop{background:#050e1b66;backdrop-filter:blur(7px)}
.selector{padding:16px 20px}
.selector>div{justify-content:space-between}
.selector input{background:var(--panel);width:100%;border:1px solid var(--line);border-radius:10px;padding:0 12px;margin:15px 0;color:inherit}
.selector .options{display:block;max-height:40vh;overflow:auto;margin-bottom:12px}
.options button{width:100%;gap:12px;text-align:left}
.selector input:focus{border-color:var(--a);box-shadow:0 0 0 3px var(--soft)}
@container(max-width:640px){.hit{gap:1px}.hit button{padding:6px}.duration,.index,.playOne,.albums svg{display:none}.meta strong{font-size:14px}.summary span{flex-basis:100%}.splash .pick{max-width:100%}.record{right:-11%;opacity:.72}.finder .albums button{flex-direction:column;gap:7px;font-size:13px}.splash{padding:18px}}
</style>
