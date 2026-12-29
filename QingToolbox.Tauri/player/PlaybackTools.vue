<script setup lang="ts">
import {computed, onUnmounted, ref, watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {neutral, picture, tool, toggleTool, trackVersion, type Tool} from './player'
import G from './Glyph.vue'

const props=defineProps<{session:number;video:boolean;ready:boolean}>()
type Track={kind:'audio'|'sub';id:number;title:string;lang:string;codec:string;external:boolean;channels:string;selected:boolean}
type Details={tracks:Track[];audioDelay:number;subDelay:number;source:string;target:string}
const sections:Record<Tool,string>={sub:'字幕',audio:'音轨',picture:'画面'}
const fields:Record<keyof typeof neutral,string>={brightness:'亮度',contrast:'对比度',saturation:'饱和度',gamma:'伽马',hue:'色相'}
const modes={auto:'自动',sdr:'转 SDR',hdr:'HDR10'}
const languages:Record<string,string>={zho:'中文',chi:'中文',zh:'中文',eng:'英语',en:'英语',jpn:'日语',ja:'日语',kor:'韩语',ko:'韩语',fra:'法语',deu:'德语',und:''}
const state=ref<Details>()
const error=ref('')
const busy=ref(false)
const tracks=computed(()=>state.value?.tracks.filter(t=>t.kind===tool.value)||[])
const delay=computed(()=>Number((tool.value==='audio'?state.value?.audioDelay:state.value?.subDelay)||0))
function signed(n:number){return (n>0?'+':'')+n}
function curve(s:string){return s==='pq'?'HDR · PQ':s==='hlg'?'HDR · HLG':s?.toUpperCase()||'—'}
function description(t:Track){
  return [t.external?'外挂':(languages[t.lang]??t.lang),t.codec?.toUpperCase(),t.channels].filter(Boolean).join(' · ')
}

let seq=0, disposed=false
let refreshTimer:number|undefined
async function refresh(){
  window.clearTimeout(refreshTimer)
  const id=++seq
  if(!props.ready||disposed)return
  try{
    const next=await invoke<Details>('playback_tracks',{sessionId:props.session})
    if(id===seq)state.value=next
  }catch(e){if(id===seq)error.value=String(e)}
  if(id===seq&&tool.value==='picture'&&!disposed)refreshTimer=window.setTimeout(refresh,1500)
}
watch([()=>props.ready,tool,trackVersion],refresh,{immediate:true})
async function change(kind:string,value:number){
  if(busy.value)return
  busy.value=true;error.value=''
  try{
    await invoke('set_track',{sessionId:props.session,kind,value})
    await refresh()
  }catch(e){error.value=String(e)}
  finally{busy.value=false}
}
async function add(){
  busy.value=true;error.value=''
  try{
    if(await invoke('subtitle_files',{sessionId:props.session,automatic:false}))await refresh()
  }catch(e){error.value=String(e)}
  finally{busy.value=false}
}
function sync(value:number){
  void change(tool.value==='audio'?'audio-delay':'sub-delay',Number(value.toFixed(1)))
}

// Send only the newest slider position while the previous frame is being applied.
let running=false,dirty=false
let applied={...picture.value}
async function adjust(changes:Partial<typeof picture.value>){
  Object.assign(picture.value,changes)
  dirty=true
  if(running)return
  running=true
  error.value=''
  try{
    while(dirty){
      dirty=false
      const next={...picture.value}
      try{
        await invoke('set_picture',{sessionId:props.session,picture:next})
        applied=next
      }catch(e){
        if(!dirty&&!disposed){picture.value=applied;error.value=String(e)}
      }
    }
    if(!disposed)void refresh()
  }finally{running=false}
}
onUnmounted(()=>{disposed=true;seq++;window.clearTimeout(refreshTimer)})
</script>

<template>
<aside class="playback-tools" aria-label="播放调节">
  <div class="heading"><h3>播放调节</h3><button title="关闭播放调节" @click="toggleTool()"><G name="close"/></button></div>
  <div v-if="video" class="tabs" role="group" aria-label="调节类别">
    <button v-for="(label,key) in sections" :key="key" :aria-pressed="tool===key" @click="tool=key">{{label}}</button>
  </div>
  <div class="body">
    <p v-if="error" role="alert">{{error}}</p>
    <p v-if="!ready">等待媒体加载</p>
    <template v-else-if="tool==='picture'">
      <h4>HDR 输出</h4>
      <div class="tabs">
        <button v-for="(label,key) in modes" :key="key" :aria-pressed="picture.output===key" @click="adjust({output:key})">{{label}}</button>
      </div>
      <div class="signal" v-if="state">{{curve(state.source)}} <span>→</span> {{curve(state.target)}}</div>
      <p>{{picture.output==='hdr'?'请求 PQ / BT.2020 输出。请先在 Windows 开启 HDR；若颜色异常，请切回自动。':picture.output==='sdr'?'将高动态范围画面映射到 SDR，适合普通显示器。':'根据当前显示环境选择输出，不改变系统设置。'}}</p>
      <div class="row section"><h4>画面调色</h4><button class="link" @click="adjust(neutral)">恢复原色</button></div>
      <label v-for="(label,key) in fields" :key="key">
        <span class="row">{{label}}<output>{{signed(picture[key])}}</output></span>
        <input type="range" :aria-label="label" min="-100" max="100" :value="picture[key]" :style="{'--pct':(picture[key]+100)/2+'%'}" @input="adjust({[key]:Number(($event.target as HTMLInputElement).value)})" @dblclick="adjust({[key]:0})">
      </label>
    </template>
    <template v-else-if="state&&tool">
      <div class="row"><h4>{{sections[tool]}} · {{tracks.length}}</h4>
        <button v-if="tool==='sub'" class="link" :disabled="busy" @click="add">＋ 添加字幕</button>
      </div>
      <button v-if="tool==='sub'" class="track" :disabled="busy" :aria-pressed="!tracks.some(t=>t.selected)" @click="change('sub',0)">关闭字幕</button>
      <button v-for="t in tracks" :key="t.kind+t.id" class="track" :aria-pressed="t.selected" :disabled="busy" @click="change(t.kind,t.id)">
        <span>{{t.title||((languages[t.lang]??t.lang)||sections[t.kind])+' · '+t.id}}<small>{{description(t)}}</small></span>
      </button>
      <p v-if="tool==='sub'">可添加本地 SRT、ASS、SSA、VTT 和 SUP 文件。</p>
      <p v-else-if="!tracks.length">当前文件没有音轨。</p>
      <template v-if="tracks.length">
        <div class="row section"><h4>{{tool==='sub'?'字幕':'声音'}}同步</h4><button class="link" :disabled="busy" @click="sync(0)">归零</button></div>
        <div class="timing"><button :disabled="busy||delay<=-30" @click="sync(delay-.1)">提前</button>
          <output>{{signed(delay)}} 秒</output><button :disabled="busy||delay>=30" @click="sync(delay+.1)">延后</button>
        </div>
        <p>每次调整 0.1 秒，仅对当前文件生效。</p>
      </template>
    </template>
  </div>
</aside>
</template>
<style scoped>
.playback-tools{width:clamp(255px,26vw,330px);padding:0;gap:0;border:0;border-left:1px solid var(--line);background:var(--panel);overflow:hidden;font-size:13px}
.heading,.row,.timing,.tabs,.signal{display:flex;align-items:center;justify-content:space-between}
.heading{padding:12px 15px 10px 18px}
h3,h4{margin:0;font-size:15px}
h4{font-size:13px}
.heading svg{width:16px;height:16px}
.heading button{padding:6px}
.tabs{padding:4px;background:#7289a418;border-radius:12px;gap:4px;margin:0 15px}
.tabs button,.timing button{justify-content:center;flex:1;padding:8px 0;border-radius:9px}
button[aria-pressed=true]{background:color-mix(in srgb,var(--tint) 15%,transparent);color:var(--a);box-shadow:inset 0 0 0 1px color-mix(in srgb,var(--tint) 22%,transparent)}
.body{padding:16px 18px;overflow:auto;scrollbar-width:thin}
.body .tabs{margin:10px 0}
p{font-size:12px;margin-top:10px}
[role=alert]{color:#ef8a84;margin:0 0 10px}
.signal{justify-content:center;gap:12px;font-size:12px;font-weight:600}
.signal span,output,.link{color:var(--a)}
.section{border-top:1px solid var(--line);margin-top:17px;padding-top:12px}
.link{padding:6px;font-size:12px}
.track{width:100%;margin:5px 0 0;padding:11px 12px;text-align:left;line-height:1.5;overflow-wrap:anywhere;background:var(--panel)}
.track[aria-pressed=true]:after{content:'✓';margin-left:auto}
.track small{display:block;font-size:11px}
.timing{margin-top:10px;gap:10px}
.timing button{background:var(--panel);border:1px solid var(--line)}
output{font-variant-numeric:tabular-nums}
label{display:block;margin-top:13px}
label input[type=range]{width:100%;margin:4px 0 0}
</style>
