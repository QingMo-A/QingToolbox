<script setup lang="ts">
import { computed,ref,watch } from 'vue'
import { QModal,QButton } from '@qingtoolbox/module-ui'
import { defaultShortcuts } from './model'
import { actions,eventShortcut,shortcutError } from './shortcuts'
import { settings } from './bridge'
const props=defineProps<{action:string|null;assigned:Record<string,string>}>()
const emit=defineEmits<{close:[]}>()
const draft=ref(''),error=ref(''),busy=ref(false)
const title=computed(()=>`设置快捷键 · ${actions.find(a=>a.id===props.action)?.name??''}`)
watch(()=>props.action,value=>{draft.value=value?props.assigned[value]??'':'';error.value=''}, {immediate:true})
function record(e:KeyboardEvent){
  e.preventDefault();e.stopPropagation()
  if(e.key==='Escape'){emit('close');return}
  if(e.key==='Backspace'||e.key==='Delete'){draft.value='';error.value='';return}
  if(e.key==='Enter'&&!e.ctrlKey&&!e.shiftKey){void save();return}
  const key=eventShortcut(e)
  if(key){draft.value=key;error.value=shortcutError(props.action??'',key,props.assigned)}
  else if(!['Control','Shift','Alt','Meta'].includes(e.key))error.value='请选择字母、数字、功能键或 Ctrl / Shift 组合。Alt 留给屏幕取色。'
}
async function save(){
  if(!props.action)return
  error.value=shortcutError(props.action,draft.value,props.assigned);if(error.value)return
  busy.value=true
  try{await settings({shortcuts:{...props.assigned,[props.action]:draft.value}});emit('close')}
  catch(e){error.value=String(e)}finally{busy.value=false}
}
</script>
<template>
  <QModal :open="!!action" :title="title" :busy="busy" close-label="关闭快捷键设置" layer-class="shortcut-layer" @close="emit('close')">
    <label class="shortcut-record"><span>点击下方并按下新的快捷键</span><input :value="draft||'未设置 · 请按快捷键'" readonly aria-label="录入快捷键" @keydown="record"/></label>
    <p class="small muted">只在画板或工具条获得焦点时生效，输入文字时不会切换工具。<br/>Ctrl+Shift+D 全局返回、Esc 收起、Alt 取色仍保留。</p>
    <p v-if="error" class="shortcut-error" role="alert">{{error}}</p>
    <template #actions>
      <QButton :disabled="busy" @click="draft='';error=''">清除</QButton>
      <QButton :disabled="busy" @click="draft=defaultShortcuts[action??'']??'';error=''">恢复默认</QButton>
      <QButton :disabled="busy" @click="emit('close')">取消</QButton>
      <QButton variant="primary" :loading="busy" @click="save">确定</QButton>
    </template>
  </QModal>
</template>
