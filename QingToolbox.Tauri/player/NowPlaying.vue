<script setup lang="ts">
import {ref,watch} from 'vue'
const props=defineProps<{title:string,playing:boolean}>()
const notes=ref<{id:number,symbol:string,x:string,tilt:string}[]>([])
let sequence=0
watch(()=>props.playing,(playing,_,cleanup)=>{
  if(!playing||window.matchMedia?.('(prefers-reduced-motion: reduce)').matches)return
  let timer:number
  function float(){
    const n={id:sequence++,symbol:Math.random()<.67?'♪':'♫',
      x:Math.round(Math.random()*22-11)+'px',tilt:Math.round(Math.random()*48-24)+'deg'}
    notes.value=[...notes.value.slice(-2),n]
    timer=window.setTimeout(float,680+Math.random()*1250)
  }
  float()
  cleanup(()=>{window.clearTimeout(timer);notes.value=[]})
},{immediate:true})
</script>
<template>
  <button class="now-playing" :class="{spinning:playing}" :title="title" :aria-label="'返回音频 · '+title">
    <span class="disc" aria-hidden="true"></span>
    <i v-for="n in notes" :key="n.id" aria-hidden="true"
      :style="{'--x':n.x,'--tilt':n.tilt}">{{n.symbol}}</i>
  </button>
</template>
<style scoped>
.now-playing{position:relative;flex:none;padding:0;margin:0 4px;isolation:isolate}
.disc{width:23px;height:23px;border-radius:50%;background:
  radial-gradient(circle,#12212b 1px,#8ce6ce 1.5px 4.5px,transparent 5px),
  conic-gradient(from 30deg,transparent,#cde7ff59 14%,transparent 25% 50%,#cde7ff63 64%,transparent 77%),
  repeating-radial-gradient(circle,#141c26 0 1px,#28303a 1px 2px);
  box-shadow:0 0 0 1px #b5f7ef40,0 2px 5px #0003;animation:turn 4s linear infinite paused}
.spinning .disc{animation-play-state:running}
.now-playing i{position:absolute;pointer-events:none;left:22px;bottom:14px;color:var(--tint);
  font:700 13px/1 "Segoe UI Symbol",sans-serif;animation:drift 1.45s ease-out both;
  text-shadow:0 1px 2px #0003}
@keyframes turn{to{transform:rotate(360deg)}}
@keyframes drift{
  from{opacity:0;transform:translate(-3px,2px) scale(.55)}
  22%,55%{opacity:1}
  to{opacity:0;transform:translate(var(--x),-16px) rotate(var(--tilt)) scale(1.1)}
}
@media(prefers-reduced-motion:reduce){.disc,.now-playing i{animation:none}.now-playing i{display:none}}
</style>
