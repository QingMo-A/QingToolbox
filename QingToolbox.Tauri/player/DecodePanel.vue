<script setup lang="ts">
import {ref, onUnmounted, watch} from 'vue'
import {invoke} from '@tauri-apps/api/core'
import {software,setDecoder,type Row} from './player'
import G from './Glyph.vue'

const props=defineProps<{item:Row,loading:boolean,failed:boolean}>()
defineEmits<{close:[]}>()
type Info={
  container:string; video:string; audio:string; hardware:string
  width:number|null; height:number|null; fps:number|null; pixelFormat:string
  transfer:string; outputTransfer:string; sampleRate:number|null; channels:string; subtitle:string
}
const info=ref<Info>()
const unavailable=ref(false)
let serial=0
let timer:number|undefined
async function update(){
  window.clearTimeout(timer)
  const id=++serial
  if(props.failed||props.loading){info.value=undefined;return}
  try{
    const next=await invoke<Info>('decode_info')
    if(serial===id){info.value=next;unavailable.value=false}
  }catch{if(serial===id)unavailable.value=true}
  if(serial===id)timer=window.setTimeout(update,1200)
}
watch([()=>props.loading,()=>props.failed,software],update,{immediate:true})
onUnmounted(()=>{serial++;window.clearTimeout(timer)})
const codecs:Record<string,string>={h264:'H.264 / AVC',hevc:'H.265 / HEVC',vvc:'H.266 / VVC',prores:'Apple ProRes',ac3:'Dolby Digital',eac3:'Dolby Digital Plus',truehd:'Dolby TrueHD',opus:'Opus',vorbis:'Vorbis',wavpack:'WavPack'}
function label(id:string){return codecs[id]||id.toUpperCase()}
</script>

<template>
<aside class="decode" aria-label="播放信息">
  <div class="head"><h3>播放信息</h3><button title="关闭播放信息" @click="$emit('close')"><G name="close"/></button></div>
  <div class="body">
    <small>{{item.ext.toUpperCase()}}<template v-if="info?.container"> · {{info.container}}</template></small>
    <p v-if="failed">未能解码此文件</p>
    <p v-else-if="unavailable">暂时无法读取参数</p>
    <p v-else-if="!info">正在读取媒体信息…</p>
    <template v-else>
      <section v-if="item.kind==='video'&&info.video">
        <h4><G name="video"/>{{label(info.video)}}</h4>
        <dl>
          <template v-if="info.width&&info.height"><dt>分辨率</dt><dd>{{info.width}} × {{info.height}}</dd></template>
          <template v-if="info.fps"><dt>源帧率</dt><dd>{{+info.fps.toFixed(3)}} FPS</dd></template>
          <template v-if="info.hardware"><dt>实际解码</dt><dd class="accent">{{info.hardware==='no'?'软件解码':'硬解 · '+info.hardware.toUpperCase()}}</dd></template>
          <template v-if="info.pixelFormat"><dt>像素格式</dt><dd>{{info.pixelFormat}}</dd></template>
          <template v-if="info.transfer"><dt>片源曲线</dt><dd>{{info.transfer.toUpperCase()}}</dd></template>
          <template v-if="info.outputTransfer"><dt>输出曲线</dt><dd>{{info.outputTransfer.toUpperCase()}}</dd></template>
          <template v-if="info.subtitle"><dt>字幕</dt><dd>{{label(info.subtitle)}}</dd></template>
        </dl>
      </section>
      <section v-if="info.audio">
        <h4><G name="audio"/>{{label(info.audio)}}</h4>
        <dl>
          <template v-if="info.sampleRate"><dt>采样率</dt><dd>{{info.sampleRate/1000}} kHz</dd></template>
          <template v-if="info.channels"><dt>声道</dt><dd>{{({stereo:'立体声',mono:'单声道'} as Record<string,string>)[info.channels]||info.channels}}</dd></template>
        </dl>
      </section>
    </template>
    <section v-if="item.kind==='video'&&!failed">
      <h4>解码偏好</h4>
      <div class="side-picker" role="group" aria-label="解码偏好">
        <button :aria-pressed="!software" @click="setDecoder(false)">自动</button>
        <button :aria-pressed="software" @click="setDecoder(true)">软件解码</button>
      </div>
    </section>
  </div>
</aside>
</template>

<style scoped>
.decode{width:clamp(238px,24vw,310px);padding:0;border:0;border-left:1px solid var(--line);background:var(--panel);overflow:hidden;gap:0}
.head,h4{display:flex;align-items:center;gap:9px}
.head{padding:10px 12px 10px 18px;border-bottom:1px solid var(--line)}
.head h3{font-size:15px;margin-right:auto}
.head button{padding:6px}
.head svg,h4 svg{width:16px;height:16px}
.body{padding:16px 18px;overflow:auto;scrollbar-width:thin}
.body>small{overflow-wrap:anywhere}
p{margin-top:18px}
section{padding:17px 0;border-bottom:1px solid var(--line)}
section:last-child{border:0}
h4{font-size:14px;margin:0 0 13px;overflow-wrap:anywhere}
h4 svg,.accent{color:var(--a)}
dl{display:grid;grid-template-columns:auto 1fr;gap:11px;margin:0;font-size:13px}
dt{color:var(--muted)}
dd{text-align:right;margin:0;overflow-wrap:anywhere;font-variant-numeric:tabular-nums;user-select:text}
.side-picker button{flex:1;padding:8px 4px;justify-content:center;font-size:13px}
</style>
