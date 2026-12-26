<script setup lang="ts">
import { computed } from 'vue'
import { colors,customColors as initialColors } from './model'
const props=withDefaults(defineProps<{color:string;customColors?:string[]}>(),{customColors:()=>[...initialColors]})
const emit=defineEmits<{change:[color:string];customChange:[colors:string[]]}>()
const rgb=computed(()=>[1,3,5].map(i=>parseInt(props.color.slice(i,i+2),16)))
const alreadySaved=computed(()=>props.customColors.some(c=>c.toLowerCase()===props.color.toLowerCase()))
function channel(index:number,event:Event){
  const v=Number((event.target as HTMLInputElement).value);if(!Number.isFinite(v))return
  const n=[...rgb.value];n[index]=Math.max(0,Math.min(255,Math.round(v)))
  emit('change','#'+n.map(v=>v.toString(16).padStart(2,'0')).join(''))
}
function add(){if(!alreadySaved.value&&props.customColors.length<32)emit('customChange',[...props.customColors,props.color.toLowerCase()])}
function remove(index:number){emit('customChange',props.customColors.filter((_,i)=>i!==index))}
</script>
<template>
  <div class="palette">
    <div class="swatches"><button v-for="c in colors" :key="c" :title="c" :aria-label="`选择颜色 ${c}`" :aria-pressed="color.toLowerCase()===c" :class="{chosen:color.toLowerCase()===c}" :style="{'--swatch':c}" @click="emit('change',c)"/></div>
    <label class="color-picker" title="调色盘"><input type="color" :value="color" aria-label="调色盘" @input="emit('change',($event.target as HTMLInputElement).value)"/><span>调色盘</span></label>
    <div class="rgb"><label v-for="(v,i) in rgb" :key="i">{{['R','G','B'][i]}}<input type="number" min="0" max="255" :value="v" :aria-label="['R','G','B'][i]" @change="channel(i,$event)"/></label></div>
    <div class="custom-palette-row">
      <span title="右键点击颜色，或聚焦后按 Delete 移除">自定义颜色</span>
      <div class="swatches custom-swatches"><button v-for="(c,i) in customColors" :key="c" :title="`${c} · 右键移除`" :aria-label="`自定义颜色 ${c}`" :aria-pressed="color.toLowerCase()===c" :class="{chosen:color.toLowerCase()===c}" :style="{'--swatch':c}" @click="emit('change',c)" @contextmenu.prevent="remove(i)" @keydown.delete.prevent="remove(i)"/></div>
      <button class="add-color" :disabled="alreadySaved||customColors.length>=32" :title="alreadySaved?'当前颜色已保存':customColors.length>=32?'最多保存 32 个颜色':'保存当前颜色'" aria-label="添加当前颜色到自定义颜色" @click="add">＋</button>
    </div>
  </div>
</template>
