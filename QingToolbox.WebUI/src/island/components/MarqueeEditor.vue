<script setup lang="ts">
import type { Marquee } from '../types'
const props = defineProps<{ value: Marquee; busy: boolean }>()
const emit = defineEmits<{ preview: [value: Marquee]; save: [value: Marquee] }>()
const palettes = [
  { name: '彩虹', colors: [0x4285ff,0x734cff,0xd657ff,0xff418e,0xff7045,0xffcc57,0x42edac,0x29dfff] },
  { name: '极光', colors: [0x398aff,0x34edd3,0x93ffab,0x26d6ff] },
  { name: '暮霞', colors: [0xffac62,0xff5981,0xb45eff,0xff749d] },
  { name: '冰川', colors: [0x386aff,0x72cbff,0xb7faff,0x7f90ff] },
  { name: '琥珀', colors: [0xff772b,0xffca69,0xffedbc,0xffa041] },
]
const fields = [
  { key:'thickness', label:'粗细', min:40, max:180, step:5, unit:'%' },
  { key:'brightness', label:'亮度', min:10, max:100, step:5, unit:'%' },
  { key:'inset', label:'向内偏移', min:0, max:5, step:1, unit:' px' },
] as const
const hex = (n:number) => '#' + n.toString(16).padStart(6,'0')
const active = (colors:number[]) => props.value.colors.join() === colors.join()
const strip = (colors:number[]) => colors.length === 1 ? hex(colors[0]) : 'linear-gradient(100deg,'+colors.map(hex).join(',')+')'
function customize(custom:number[], save=true) {
  const next = {...props.value, custom, colors:custom}
  if (save) emit('save', next)
  else emit('preview', next)
}
function edit(index:number,event:Event,save:boolean) {
  const colors=props.value.custom.slice()
  colors[index]=parseInt((event.target as HTMLInputElement).value.slice(1),16)
  customize(colors,save)
}
</script>
<template>
  <div class="marquee-editor">
    <div class="choices">
      <button v-for="p in [...palettes,{name:'自定义', colors:value.custom}]" :key="p.name" type="button"
        :disabled="busy" :aria-pressed="active(p.colors)" @click="emit('save',{...value,colors:p.colors})">
        <i :style="{background:strip(p.colors)}" />{{ p.name }}
      </button>
    </div>
    <div v-if="active(value.custom)" class="stops">
      <input v-for="(color,index) in value.custom" :key="index" type="color" :value="hex(color)" :aria-label="'光带颜色 '+(index+1)"
        :disabled="busy" @input="edit(index,$event,false)" @change="edit(index,$event,true)" />
      <button type="button" :disabled="busy || value.custom.length===1" aria-label="移除最后一种颜色" @click="customize(value.custom.slice(0,-1))">−</button>
      <button type="button" :disabled="busy || value.custom.length>=8" aria-label="添加颜色" @click="customize([...value.custom,palettes[0].colors[value.custom.length]])">＋</button>
    </div>
    <label v-for="f in fields" :key="f.key">
      {{ f.label }}
      <input type="range" :min="f.min" :max="f.max" :step="f.step" :value="value[f.key]" :disabled="busy"
        @input="emit('preview',{...value,[f.key]:($event.target as HTMLInputElement).valueAsNumber})"
        @change="emit('save',{...value,[f.key]:($event.target as HTMLInputElement).valueAsNumber})" />
      <output>{{ value[f.key] }}{{ f.unit }}</output>
    </label>
    <button class="reset" type="button" :disabled="busy" @click="emit('save',{...value,colors:palettes[0].colors,thickness:100,brightness:100,inset:0})">恢复默认光效</button>
  </div>
</template>
<style scoped>
.marquee-editor{display:grid;gap:12px;padding:14px;background:var(--q-surface-soft);border:1px solid var(--q-border);border-radius:14px;font-size:12px}
.choices{display:grid;grid-template-columns:repeat(auto-fit,minmax(68px,1fr));gap:6px}
button{font:inherit;color:var(--q-text-2);border:1px solid transparent;border-radius:9px;padding:7px;background:transparent;cursor:pointer;transition:background .16s,border-color .16s}
button:disabled{opacity:.45;cursor:default}button:not(:disabled):hover{background:var(--q-brand-soft)}
button[aria-pressed=true]{background:var(--q-surface);border-color:var(--q-brand);color:var(--q-brand)}
i{display:block;height:7px;border-radius:8px;margin:0 0 6px}
.stops{display:flex;align-items:center;gap:6px;flex-wrap:wrap}
.stops input,.stops button{width:30px;height:30px;padding:2px;border:1px solid var(--q-border);border-radius:9px;background:var(--q-surface);cursor:pointer}
.stops input::-webkit-color-swatch-wrapper{padding:1px}.stops input::-webkit-color-swatch{border:0;border-radius:6px}
label{display:grid;grid-template-columns:62px minmax(0,1fr) 52px;gap:8px;align-items:center}input[type=range]{width:100%;accent-color:var(--q-brand)}
output{text-align:right;font-variant-numeric:tabular-nums;color:var(--q-text-2)}.reset{justify-self:end;color:var(--q-brand);padding:3px 6px}
</style>
