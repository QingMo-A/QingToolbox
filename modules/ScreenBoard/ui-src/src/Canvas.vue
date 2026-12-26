<script setup lang="ts">
import { ref,onMounted,onBeforeUnmount,nextTick,computed } from 'vue'
import { listen,type UnlistenFn } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { applyAppearance,QButton } from '@qingtoolbox/module-ui'
import { control,getState,gesture,settings,type State } from './bridge'
import { defaults,tools,History,regularize,shapeEnd,snap,hit,bounds,clone,type Item,type Point,type Tool } from './model'
import { resolveShortcut,isTyping } from './shortcuts'
import { compile } from './math'
import { render } from './render'
import type { FillRegion } from './fill'

const canvas=ref<HTMLCanvasElement>(),state=ref<State>(),history=new History(),selected=ref<number|null>(null),note=ref(''),alt=ref(false),filling=ref(false)
const editor=ref<{x:number;y:number;text:string;id:number|null}|null>(null),textarea=ref<HTMLTextAreaElement>()
const s=computed(()=>state.value?.settings??defaults),viewport=ref({w:innerWidth,h:innerHeight})
let draft:Item|null=null,samples:Point[]=[],start:Point|null=null,original:Item|null=null,dragId:number|null=null,constrained=false,id=1,raf=0,noteTimer=0,transaction=false
let unlisten:UnlistenFn[]=[],fillWorker:Worker|null=null,fillTicket=0,fillTimer=0,rejectFill:((error:Error)=>void)|null=null
function message(v:string){note.value=v;clearTimeout(noteTimer);noteTimer=window.setTimeout(()=>note.value='',4500)}
function paint(){
  cancelAnimationFrame(raf)
  raf=requestAnimationFrame(()=>{
    const c=canvas.value,ctx=c?.getContext('2d');if(!c||!ctx)return
    const ratio=Math.min(devicePixelRatio,2,Math.sqrt(16_000_000/(innerWidth*innerHeight))),w=Math.round(innerWidth*ratio),h=Math.round(innerHeight*ratio)
    if(c.width!==w||c.height!==h){c.width=w;c.height=h}
    ctx.setTransform(ratio,0,0,ratio,0,0);ctx.clearRect(0,0,innerWidth,innerHeight)
    render(ctx,draft?[...history.items,draft]:history.items,selected.value,s.value.theme==='dark'||s.value.theme==='system'&&matchMedia('(prefers-color-scheme:dark)').matches)
  })
}
function checkpoint(){history.checkpoint();transaction=true}
function point(e:PointerEvent):Point{return{x:e.clientX,y:e.clientY}}
function itemAt(p:Point){return [...history.items].reverse().find(i=>hit(i,p))}
function newItem(kind:Item['kind'],p:Point):Item{return{id:id++,kind,points:[p],color:s.value.color,width:s.value.width}}
function erase(p:Point){const item=itemAt(p);if(item){history.items=history.items.filter(i=>i.id!==item.id);paint()}}
function finishDraft(){
  if(draft){history.items.push(draft);selected.value=draft.id;draft=null}
  samples=[];start=null;original=null;transaction=false;paint()
}
async function edit(p:Point,existing?:Item){editor.value={...p,text:existing?.text??s.value.text,id:existing?.id??null};await nextTick();textarea.value?.focus()}
function commitText(){
  const ed=editor.value;if(!ed)return
  if(ed.text.trim()){
    checkpoint()
    if(ed.id!==null){const old=history.items.find(i=>i.id===ed.id);if(old)old.text=ed.text}
    else history.items.push({...newItem('text',ed),fontSize:s.value.fontSize,text:ed.text})
  }
  editor.value=null;paint();canvas.value?.focus()
}
function stopFill(){
  fillTicket++;fillWorker?.terminate();fillWorker=null;clearTimeout(fillTimer)
  rejectFill?.(Error('填充已取消。'));rejectFill=null;filling.value=false
}
async function bucket(p:Point){
  const ticket=++fillTicket,color=s.value.color
  filling.value=true
  try{
    const scale=Math.min(1,Math.sqrt(4_000_000/(innerWidth*innerHeight)),4096/Math.max(innerWidth,innerHeight))
    const raster=document.createElement('canvas');raster.width=Math.max(1,Math.floor(innerWidth*scale));raster.height=Math.max(1,Math.floor(innerHeight*scale))
    const ctx=raster.getContext('2d',{willReadFrequently:true});if(!ctx)throw Error('无法准备填充画面。')
    const sx=raster.width/innerWidth,sy=raster.height/innerHeight
    ctx.scale(sx,sy);render(ctx,history.items,null,s.value.theme==='dark'||s.value.theme==='system'&&matchMedia('(prefers-color-scheme:dark)').matches)
    const data=ctx.getImageData(0,0,raster.width,raster.height).data
    const worker=new Worker(new URL('./fill.worker.ts',import.meta.url),{type:'module'});fillWorker=worker
    const region=await new Promise<FillRegion|null>((resolve,reject)=>{
      rejectFill=reject;fillTimer=window.setTimeout(()=>reject(Error('填充超时，请缩小区域后重试。')),5000)
      worker.onerror=()=>reject(Error('填充处理器未能运行。'))
      worker.onmessage=(e:MessageEvent<{result?:FillRegion|null;error?:string}>)=>e.data.error?reject(Error(e.data.error)):resolve(e.data.result??null)
      worker.postMessage({data,width:raster.width,height:raster.height,x:Math.floor(p.x*sx),y:Math.floor(p.y*sy),color},[data.buffer])
    })
    if(ticket!==fillTicket)return
    if(region){
      checkpoint()
      history.items.push({...newItem('fill',{x:region.x/sx,y:region.y/sy}),color,w:region.width/sx,h:region.height/sy,maskWidth:region.width,maskHeight:region.height,runs:Array.from(region.runs)})
      selected.value=null;paint()
    }
  }catch(e){if(ticket===fillTicket)message(String(e))}
  finally{if(ticket===fillTicket){clearTimeout(fillTimer);fillWorker?.terminate();fillWorker=null;rejectFill=null;filling.value=false}}
}
async function down(e:PointerEvent){
  if(e.button!==0||state.value?.passthrough||editor.value||filling.value||dragId!==null)return
  e.preventDefault();const p=point(e)
  if(e.altKey){
    try{const b=state.value!.bounds;await invoke('board_sample',{x:Math.round(b.x+p.x/innerWidth*b.width),y:Math.round(b.y+p.y/innerHeight*b.height)})}catch(err){message(String(err))}
    return
  }
  if(history.items.length>=500&&!['eraser','select'].includes(s.value.tool)){message('已达到 500 个对象；请清理部分画面。');return}
  if(s.value.tool==='text'){void edit(p);return}
  if(s.value.tool==='bucket'){void bucket(p);return}
  if(s.value.tool==='graph'){
    try{compile(s.value.expression)}catch(err){message(String(err));return}
    checkpoint();const w=Math.min(480,innerWidth-32),h=Math.min(300,innerHeight-32)
    history.items.push({...newItem('graph',{x:Math.max(0,Math.min(p.x,innerWidth-w)),y:Math.max(0,Math.min(p.y,innerHeight-h))}),expression:s.value.expression,w,h,range:[s.value.xMin,s.value.xMax,s.value.yMin,s.value.yMax],grid:s.value.grid})
    selected.value=id-1;paint();return
  }
  transaction=false;dragId=e.pointerId;canvas.value?.setPointerCapture(e.pointerId);start=p;constrained=e.ctrlKey;samples=[p]
  void gesture(true).catch(error=>{cancel();message(String(error))})
  if(s.value.tool==='select'){
    const found=itemAt(p);selected.value=found?.id??null;original=found?clone(found):null;if(found)checkpoint();paint();return
  }
  checkpoint();selected.value=null
  if(s.value.tool==='eraser'){erase(p);return}
  draft=newItem(['rect','ellipse'].includes(s.value.tool)?s.value.tool as 'rect'|'ellipse':'stroke',p);draft.points.push(p);paint()
}
function move(e:PointerEvent){
  alt.value=e.altKey;if(dragId!==e.pointerId||!start)return
  const p=point(e);constrained=e.ctrlKey
  if(s.value.tool==='eraser'){erase(p);return}
  if(original){const item=history.items.find(i=>i.id===original!.id);if(item)item.points=original.points.map(q=>({x:q.x+p.x-start!.x,y:q.y+p.y-start!.y}));paint();return}
  if(!draft)return
  if(s.value.tool==='line')draft.points=[start,e.ctrlKey?snap(start,p):p]
  else if(['rect','ellipse'].includes(s.value.tool))draft.points=[start,shapeEnd(start,p,e.ctrlKey)]
  else{
    const last=samples[samples.length-1];if(Math.hypot(last.x-p.x,last.y-p.y)>=1.2&&samples.length<4096)samples.push(p)
    draft.points=s.value.tool==='curve'||e.ctrlKey?regularize(samples):clone(samples)
  }
  paint()
}
function up(e:PointerEvent){
  if(dragId!==e.pointerId)return
  try{
    move(e);if(draft?.kind==='stroke'&&(s.value.tool==='curve'||constrained))draft.points=regularize(samples.length>1?samples:draft.points)
    finishDraft()
  }finally{
    dragId=null;if(canvas.value?.hasPointerCapture(e.pointerId))canvas.value.releasePointerCapture(e.pointerId)
    void gesture(false).catch(()=>{})
  }
}
function cancel(){
  if(dragId!==null){
    const pointer=dragId;draft=null;start=null;dragId=null;original=null
    if(transaction)history.undo();transaction=false
    if(canvas.value?.hasPointerCapture(pointer))canvas.value.releasePointerCapture(pointer)
    void gesture(false).catch(()=>{});paint()
  }
}
function action(action:string){
  if(editor.value||filling.value||dragId!==null)return
  if(action==='undo')history.undo();if(action==='redo')history.redo()
  if(action==='clear'&&history.items.length){checkpoint();history.items=[]}
  if(action==='delete'&&selected.value!==null){checkpoint();history.items=history.items.filter(i=>i.id!==selected.value)}
  if(action==='applyStyle'){
    const item=history.items.find(i=>i.id===selected.value)
    if(item){checkpoint();item.color=s.value.color;item.width=s.value.width;if(item.kind==='text')item.fontSize=s.value.fontSize}
  }
  selected.value=null;paint()
}
function key(e:KeyboardEvent){
  alt.value=e.altKey
  if(editor.value){if(e.key==='Escape'){editor.value=null;e.preventDefault()}return}
  if(e.key==='Escape'){e.preventDefault();cancel();stopFill();void control('hide');return}
  if(isTyping(e.target)||e.repeat||filling.value||dragId!==null)return
  if(e.key==='Delete'){e.preventDefault();action('delete');return}
  const command=resolveShortcut(s.value,e)
  if(command){
    e.preventDefault()
    if(tools.some(t=>t.id===command))void settings({tool:command as Tool}).catch(error=>message(String(error)))
    else if(['pass','hide'].includes(command))void control(command)
    else action(command)
  }
  if(e.altKey)e.preventDefault()
}
function keyUp(e:KeyboardEvent){alt.value=e.altKey}
function blur(){alt.value=false;cancel()}
function resize(){viewport.value={w:innerWidth,h:innerHeight};paint()}
function wheel(e:WheelEvent){
  const item=history.items.find(i=>i.id===selected.value);if(!item||s.value.tool!=='select')return
  e.preventDefault();const r=bounds(item),factor=e.deltaY<0?1.08:1/1.08
  if(r.w*factor>2000||r.h*factor>1600||Math.max(r.w,r.h)*factor<12)return
  checkpoint();item.points=item.points.map(p=>({x:r.x+(p.x-r.x)*factor,y:r.y+(p.y-r.y)*factor}))
  if(item.kind==='graph'||item.kind==='fill'){item.w=(item.w??480)*factor;item.h=(item.h??300)*factor}
  if(item.kind==='text')item.fontSize=Math.max(10,Math.min(160,(item.fontSize??30)*factor));paint()
}
function double(e:MouseEvent){if(s.value.tool!=='select')return;const found=itemAt({x:e.clientX,y:e.clientY});if(found?.kind==='text')void edit(found.points[0],found)}
onMounted(async()=>{
  try{
    state.value=await getState();applyAppearance(state.value.settings)
    unlisten.push(await listen<State>('board-state',e=>{
      state.value=e.payload;applyAppearance(e.payload.settings)
      if(e.payload.passthrough||!e.payload.visible){cancel();stopFill();editor.value=null}
      paint()
    }),await listen<string>('board-action',e=>action(e.payload)))
    await invoke('board_ready');paint()
  }catch(e){message(String(e))}
  window.addEventListener('resize',resize);window.addEventListener('keydown',key);window.addEventListener('keyup',keyUp);window.addEventListener('blur',blur)
})
onBeforeUnmount(()=>{
  cancel();stopFill();unlisten.forEach(f=>f());cancelAnimationFrame(raf);clearTimeout(noteTimer)
  window.removeEventListener('resize',resize);window.removeEventListener('keydown',key);window.removeEventListener('keyup',keyUp);window.removeEventListener('blur',blur)
})
</script>
<template>
  <div class="drawing-surface" :class="{'is-pass':state?.passthrough,'is-eyedropper':alt,'is-filling':filling}" @contextmenu.prevent>
    <canvas ref="canvas" tabindex="0" aria-label="屏幕画板绘画区域" @pointerdown="down" @pointermove="move" @pointerup="up" @pointercancel="cancel" @lostpointercapture="cancel" @dblclick="double" @wheel="wheel"/>
    <div v-if="editor" class="text-editor" :style="{left:Math.min(editor.x,Math.max(0,viewport.w-360))+'px',top:Math.min(editor.y,Math.max(0,viewport.h-200))+'px'}" @pointerdown.stop>
      <textarea ref="textarea" v-model="editor.text" maxlength="2000" placeholder="输入文字，支持中文和多行" :style="{color:s.color,fontSize:s.fontSize+'px'}" @keydown.ctrl.enter.prevent="commitText"/>
      <div><span>Ctrl+Enter 完成 · Esc 取消</span><QButton @click="editor=null">取消</QButton><QButton variant="primary" @click="commitText">完成</QButton></div>
    </div>
    <div v-if="note||filling" class="board-toast" role="status">{{filling?'正在填充…':note}}</div>
    <div v-if="alt&&!state?.passthrough" class="eyedropper-hint">Alt + 点击：取下方屏幕颜色</div>
  </div>
</template>
