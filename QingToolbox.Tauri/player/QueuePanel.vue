<script setup lang="ts">
import { nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { convertFileSrc } from '@tauri-apps/api/core'
import type { Row } from './player'
import G from './Glyph.vue'

const props=defineProps<{items:Row[],index:number,side:'left'|'right',paused:boolean}>()
const emit=defineEmits<{select:[item:Row],close:[]}>()
const list=ref<HTMLElement>()
const wide=window.matchMedia('(min-width: 940px) and (min-height: 590px)')
const cards=ref(wide.matches)
const visible=ref(new Set<number>())
let observer:IntersectionObserver|undefined

async function layout(){
  cards.value=wide.matches
  await nextTick()
  observer?.disconnect()
  visible.value.clear()
  const root=list.value
  if(!root)return
  if(cards.value){
    observer=new IntersectionObserver(entries=>{
      for(const entry of entries){
        const i=Number((entry.target as HTMLElement).dataset.index)
        if(entry.isIntersecting)visible.value.add(i)
        else visible.value.delete(i)
      }
    },{root,rootMargin:'240px 0px'})
    for(const node of root.children)observer.observe(node)
  }
  reveal()
}
function reveal(){
  list.value?.children[props.index]?.scrollIntoView({block:'nearest',inline:'nearest'})
}
onMounted(()=>{wide.addEventListener('change',layout);void layout()})
onUnmounted(()=>{wide.removeEventListener('change',layout);observer?.disconnect()})
watch(()=>props.items,layout,{flush:'post'})
watch(()=>props.index,reveal,{flush:'post'})
function filename(item:Row){
  if(item.online)return item.title
  return item.path.slice(item.path.lastIndexOf('\\')+1)
}
function thumbnail(item:Row){
  return item.cover?item.url:convertFileSrc('thumb-'+item.id,'qingmedia')+'?v='+item.modified
}
function fallback(e:Event,item:Row){
  const img=e.currentTarget as HTMLImageElement
  if(!img.dataset.retried&&(item.kind==='image'||item.cover)){
    img.dataset.retried='1'
    img.src=item.cover?convertFileSrc('thumb-'+item.id,'qingmedia'):item.url
  }else img.hidden=true
}
</script>

<template>
<aside class="queue" :class="{left:side==='left',cardsMode:cards}" aria-label="播放队列">
  <div class="heading"><h3>播放队列</h3><small>{{index+1}} / {{items.length}}</small>
    <button title="收起队列" aria-label="收起队列" @click="emit('close')"><G name="close"/></button>
  </div>
  <div class="tracks" ref="list">
    <button v-for="(r,i) in items" :key="r.path+'|'+i" class="track" :data-index="i"
      :aria-current="i===index?'true':undefined" :title="r.online?r.title:r.path" @click="emit('select',r)">
      <template v-if="cards">
        <G class="placeholder" :name="r.kind"/>
        <img v-if="visible.has(i)&&(!r.online||r.cover)" :key="thumbnail(r)" :src="thumbnail(r)" alt="" decoding="async" draggable="false" @error="fallback($event,r)">
        <span class="shade"></span>
      </template>
      <span class="number">
        <G v-if="index===i" :name="paused?'pause':'play'"/>
        <template v-else>{{i+1}}</template>
      </span>
      <span class="title">{{r.workshop?r.title:filename(r)}}</span>
    </button>
  </div>
</aside>
</template>

<style scoped>
.queue{width:clamp(190px,25vw,250px);padding:0;gap:0;overflow:hidden;border-right:0}
.queue.left{order:-1;border-left:0;border-right:1px solid var(--line)}
.queue.cardsMode{width:clamp(230px,23vw,336px)}
.heading{display:flex;align-items:center;padding:11px 10px 10px 16px;gap:10px;border-bottom:1px solid var(--line)}
.heading h3{margin:0;font-size:15px}
.heading button{margin-left:auto;padding:6px;display:grid}
.heading svg{width:16px;height:16px}
.tracks{overflow:auto;scrollbar-width:thin;scrollbar-color:#8e9aae55 transparent;display:flex;flex-direction:column;gap:5px;padding:10px 12px;scroll-padding:10px}
.queue .track{position:relative;display:flex;align-items:center;gap:9px;flex:none;padding:10px 8px;min-width:0;border:1px solid transparent;line-height:1.5}
.title{min-width:0;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}
.number{display:grid;place-items:center;min-width:20px;font-size:12px;font-variant-numeric:tabular-nums;opacity:.72}
.number svg{width:15px;height:15px;fill:currentColor}
.track[aria-current]{background:color-mix(in srgb,var(--tint) 16%,transparent);color:var(--a)}
.cardsMode .tracks{gap:12px}
.cardsMode .track{aspect-ratio:16/9;width:100%;isolation:isolate;align-items:flex-end;padding:12px;border:0;border-radius:12px;color:#fff;background:radial-gradient(ellipse at 32% 0%,#395b60,#1c2431 82%)}
.cardsMode .track:hover{color:white}
.track img,.shade{position:absolute;inset:0;width:100%;height:100%;object-fit:cover;z-index:-2;transition:transform .28s ease}
.track:hover img{transform:scale(1.04)}
.shade{z-index:-1;background:linear-gradient(180deg,transparent 20%,rgb(0 0 0 / .08) 40%,rgb(0 0 0 / .55) 74%,rgb(0 0 0 / .92) 100%)}
.cardsMode .title{font-weight:550;font-size:13px;text-shadow:0 1px 3px #000c}
.placeholder{position:absolute;z-index:-3;top:42%;left:50%;transform:translate(-50%,-50%);width:32px;height:32px;color:#c0eee4aa}
.cardsMode .number{font-weight:600;opacity:.95;height:20px;text-shadow:0 1px 4px black}
.cardsMode .track[aria-current]{outline:2px solid var(--a);outline-offset:2px}
.cardsMode .track[aria-current] .number{background:color-mix(in srgb,var(--tint) 60%,white);color:#091c23;border-radius:50%}
.cardsMode .track[aria-current] svg:not(.placeholder){width:12px}
.cardsMode .track:focus-visible{box-shadow:inset 0 0 0 2px white}
</style>
