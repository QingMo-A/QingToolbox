<script setup lang="ts">
import {computed} from 'vue'
const props=defineProps<{lines:{at:number,text:string}[],time:number}>()
defineEmits<{seek:[seconds:number]}>()
const active=computed(()=>{
  let lo=0,hi=props.lines.length
  while(lo<hi){
    const mid=(lo+hi)>>>1
    if(props.lines[mid].at<=props.time*1000)lo=mid+1
    else hi=mid
  }
  return lo-1
})
const visible=computed(()=>{
  const center=Math.max(0,active.value)
  const start=Math.max(0,center-4)
  return props.lines.slice(start,center+5).map((line,i)=>({...line,delta:start+i-center}))
})
</script>
<template>
  <section class="lyrics" aria-label="同步歌词">
    <button v-for="line in visible" :key="line.at" :style="{'--row':line.delta,'--distance':Math.abs(line.delta)}"
      :aria-current="active>=0&&line.delta===0" :disabled="!line.text"
      :title="line.text ? '点击跳转 · '+line.text : ''" @click.stop="$emit('seek',line.at/1000)"><span>{{line.text||'· · ·'}}</span></button>
  </section>
</template>
<style scoped>
.lyrics{position:relative;height:90%;width:52%;overflow:hidden;--line-height:clamp(52px,10cqh,88px);mask-image:linear-gradient(transparent,#000 24% 76%,transparent)}
.lyrics button{position:absolute;top:50%;left:0;width:100%;height:var(--line-height);padding:0 6%;background:none;color:white;opacity:calc(.73 - var(--distance)*.13);transform:translateY(calc((var(--row) - .5)*100%));line-height:1.35;font-size:clamp(15px,min(2.35cqw,3.35cqh),25px);font-weight:500;transition:transform .46s cubic-bezier(.2,.8,.22,1),opacity .3s,color .3s}
.lyrics span{display:-webkit-box;-webkit-line-clamp:2;-webkit-box-orient:vertical;overflow:hidden;white-space:pre-line;overflow-wrap:anywhere;text-align:center;transition:transform .4s ease}
.lyrics button[aria-current=true]{opacity:1;color:#bcffeb;font-weight:700;text-shadow:0 1px 18px #76f2de55}
.lyrics button[aria-current=true] span{transform:scale(1.095)}
.lyrics button:enabled:hover{opacity:1;background:#ffffff0c}
@container (max-width:650px){.lyrics{width:100%;height:100%;min-height:0}}
@media(prefers-reduced-motion:reduce){.lyrics button,.lyrics span{transition:none}}
</style>
