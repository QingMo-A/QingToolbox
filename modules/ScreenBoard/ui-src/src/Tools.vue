<script setup lang="ts">
import { ref,onMounted,onBeforeUnmount,computed } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen,type UnlistenFn } from '@tauri-apps/api/event'
import { QButton,applyAppearance } from '@qingtoolbox/module-ui'
import Palette from './Palette.vue'
import ShortcutDialog from './ShortcutDialog.vue'
import { control,getState,settings,type State } from './bridge'
import { defaults,tools,clone,type Settings,type Tool } from './model'
import { resolveShortcut,isTyping } from './shortcuts'
const state=ref<State>(),s=ref(clone(defaults)),error=ref(''),editing=ref<string|null>(null)
let unlisten:UnlistenFn|undefined
const clickTimers=new Map<string,number>()
const extras=computed(()=>s.value.tool==='graph'?'graph':s.value.tool==='text'?'text':s.value.tool==='bucket'?'bucket':'help')
function key(e:KeyboardEvent){
  if(editing.value||e.repeat||isTyping(e.target))return
  if(e.key==='Escape'){e.preventDefault();void act('hide');return}
  const action=resolveShortcut(s.value,e)
  if(action){e.preventDefault();if(tools.some(t=>t.id===action))void choose(action as Tool);else void act(action)}
}
async function patch(p:Partial<Settings>){
  Object.assign(s.value,p)
  try{state.value=await settings(p);error.value=''}catch(e){error.value=String(e)}
}
async function choose(tool:Tool){await patch({tool});if(state.value?.passthrough)await control('pass')}
async function act(v:string){try{await control(v)}catch(e){error.value=String(e)}}
function clickAction(action:string,e:MouseEvent){
  // Wait out the double-click gesture before a destructive single-click action.
  if(e.detail>1)return
  clearTimeout(clickTimers.get(action));clickTimers.set(action,window.setTimeout(()=>{clickTimers.delete(action);void act(action)},(state.value?.doubleClickMs??500)+30))
}
async function configure(action:string){
  clickTimers.forEach(clearTimeout);clickTimers.clear()
  try{await control('panelOpen');editing.value=action}catch(e){error.value=String(e)}
}
function close(){editing.value=null;void act('panelClose')}
function hint(id:string,name:string){return `${name}${s.value.shortcuts[id]?' · '+s.value.shortcuts[id]:''} · 双击设置快捷键`}
onMounted(async()=>{
  try{
    state.value=await getState();s.value=clone(state.value.settings);applyAppearance(s.value)
    unlisten=await listen<State>('board-state',e=>{
      state.value=e.payload;s.value=clone(e.payload.settings);applyAppearance(s.value)
      if(!e.payload.visible&&editing.value)close()
    })
    await invoke('board_ready');window.addEventListener('keydown',key)
  }catch(e){error.value=String(e)}
})
onBeforeUnmount(()=>{unlisten?.();clickTimers.forEach(clearTimeout);clickTimers.clear();window.removeEventListener('keydown',key)})
</script>
<template>
  <div class="floating-tools" :class="{'is-configuring':editing}">
    <header>
      <button class="drag-grip" title="拖动工具条" aria-label="拖动工具条" @pointerdown="act('drag')">⠿</button>
      <strong>屏幕画板</strong><span class="mode-badge" :class="{pass:state?.passthrough}">{{state?.passthrough?'鼠标穿透':'正在绘画'}}</span>
      <span class="toolbar-spacer"/><span class="shortcut-label">双击工具改快捷键 · Ctrl+Shift+D 切换穿透</span>
      <QButton :title="hint('pass','切换绘画与操作桌面')" @click="clickAction('pass',$event)" @dblclick.prevent="configure('pass')">{{state?.passthrough?'返回画板':'操作桌面'}}</QButton>
      <button class="plain-close" :title="hint('hide','收起画板')" aria-label="收起画板" @click="clickAction('hide',$event)" @dblclick.prevent="configure('hide')">×</button>
    </header>
    <div class="tool-row">
      <button v-for="tool in tools" :key="tool.id" class="tool" :class="{active:s.tool===tool.id}" :title="hint(tool.id,tool.name)" :aria-label="tool.name" :aria-pressed="s.tool===tool.id" @click="choose(tool.id)" @dblclick.prevent="configure(tool.id)"><b>{{tool.glyph}}</b><span>{{tool.name}}<small>{{s.shortcuts[tool.id]||'—'}}</small></span></button>
      <span class="divider"/>
      <button v-for="(name,id) in {undo:'撤销',redo:'重做',clear:'清空'}" :key="id" class="tool" :title="hint(id,name)" :aria-label="name" @click="clickAction(id,$event)" @dblclick.prevent="configure(id)"><b>{{id==='undo'?'↶':id==='redo'?'↷':'⌧'}}</b><span>{{name}}</span></button>
      <label class="width-control">线宽<input type="range" min="1" max="40" :value="s.width" @input="s.width=Number(($event.target as HTMLInputElement).value)" @change="patch({width:s.width})"/><span>{{s.width}}</span></label>
    </div>
    <div class="color-row"><Palette :color="s.color" :custom-colors="s.customColors" @change="patch({color:$event})" @custom-change="patch({customColors:$event})"/><button class="apply-style" title="对选中对象应用当前颜色、线宽与字号" @click="act('applyStyle')">应用到选中项</button></div>
    <div class="tool-details">
      <template v-if="extras==='graph'"><label>y = <input v-model="s.expression" aria-label="函数表达式" placeholder="sin(x)" maxlength="256" @change="patch({expression:s.expression})"/></label><span>点击放置 · 范围在模块设置中调整 · 选择后滚轮缩放</span></template>
      <template v-else-if="extras==='text'"><label>字号<input v-model.number="s.fontSize" aria-label="文字字号" type="number" min="10" max="160" @change="patch({fontSize:s.fontSize})"/></label><span>点击输入 · 选择工具双击文字编辑</span></template>
      <span v-else-if="extras==='bucket'">点击填充画板笔迹围成的区域（不识别下面的软件画面）· Ctrl+Z 撤销</span>
      <span v-else>Alt+点击取色 · Ctrl 规整/约束 · 按住画线经过工具条不会中断</span>
      <span v-if="error||state?.error" class="inline-error">{{error||state?.error}}</span>
    </div>
  </div>
  <ShortcutDialog :action="editing" :assigned="s.shortcuts" @close="close"/>
</template>
