<script setup lang="ts">
import { computed, ref } from 'vue'
import { describe, option, pieces } from '../layout'
import { widgets } from '../widgets'

const props = defineProps<{ source: string; expanded: boolean; labels: Record<string,string>; busy: boolean }>()
const emit = defineEmits<{ change: [value: string] }>()
const parts = computed(() => pieces(props.source))
const index = ref(0)
const drag = ref(-1)
const error = ref('')
const current = computed(() => parts.value[index.value] ?? '')
const metric = computed(() => {
  const body = current.value.slice(1,-1)
  if (!current.value.startsWith('{') || !current.value.endsWith('}') || !widgets(body, {})) return
  return widgets(body + '|hideEmpty=false', {})?.[0]
})
const choices = computed(() => [
  ['时间','{time}'], ['日期','{date}'], ['Codex','{'+(props.expanded?'card':'ring')+'.codex.remaining}'],
  ['手机电量','{'+(props.expanded?'card':'ring')+'.devices.battery}'], ['倒计时','{countdown}'],
  ['文字','文字'], ['间距',' '], ['左右分隔','{space}'], ...(props.expanded ? [['换行','\n']] : []),
])
function update(next: string[], position: number) {
  const value = next.join('')
  if (Array.from(value).length > 1024) { error.value = '内容已超过 1024 字，请先精简。'; return }
  error.value = ''
  index.value = Math.max(0, Math.min(position, pieces(value).length - 1))
  emit('change', value)
}
function replace(value: string) {
  const next = [...parts.value]
  next[index.value] = value
  update(next,index.value)
}
function move(from: number, to: number) {
  if (from < 0 || from >= parts.value.length || to < 0 || to >= parts.value.length || props.busy) return
  const next = [...parts.value]
  next.splice(to,0,...next.splice(from,1))
  update(next,to)
}
function set(key: string, value: string) { replace(option(current.value,key,value)) }
function field(e: Event) { return (e.target as HTMLInputElement).value }
function mode(value: string) { replace(current.value.replace(/^\{(ring|card)\./, '{'+value+'.')) }
</script>

<template>
  <fieldset :disabled="busy" class="builder">
    <div class="row"><strong>添加组件</strong>
      <button v-for="[name, raw] in choices" :key="name" type="button" @click="update([...parts,raw],parts.length)">＋ {{ name }}</button>
    </div>
    <div class="track row">
      <span v-if="!parts.length">选择上方组件开始布局</span>
      <button v-for="(part, i) in parts" :key="i" type="button" draggable="true" :title="describe(part, labels)"
        :aria-pressed="index === i" @click="index = i" @dragstart="drag = i" @dragend="drag = -1"
        @dragover.prevent @drop.prevent="move(drag,i); drag = -1">{{ describe(part, labels) }}</button>
    </div>
    <div v-if="current" class="row">
      <span class="name">{{ describe(current, labels) }}</span>
      <button type="button" :disabled="!index" @click="move(index,index-1)">← 左移</button>
      <button type="button" :disabled="index >= parts.length-1" @click="move(index,index+1)">右移 →</button>
      <button type="button" @click="replace('')">移除</button>
    </div>
    <div v-if="metric" class="row">
      <template v-if="metric.mode !== 'icon'">
        <label v-if="expanded">样式
          <select :value="metric.mode" @change="mode(field($event))"><option value="ring">圆环</option><option value="card">卡片</option></select>
        </label>
        <label>中心<select :value="metric.center" @change="set('center',field($event))"><option value="auto">自动</option><option value="icon">图标</option><option value="percent">百分比</option></select></label>
        <label>颜色<input type="color" :value="'#'+metric.color.toString(16).padStart(6,'0')" @input="set('color',field($event))" /></label>
        <label>环宽<input type="range" min="1" max="6" :value="metric.thickness || (metric.mode==='card' && expanded ? 3 : 2)" @input="set('thickness',field($event))" /></label>
        <label><input type="checkbox" :checked="/\|hideEmpty(?:=true)?[|}]/.test(current)" @change="set('hideEmpty', ($event.target as HTMLInputElement).checked ? 'true' : '')" />无数据隐藏</label>
      </template>
      <label>大小<input type="range" min="12" :max="expanded?80:22" :value="metric.size || (metric.mode==='icon'?16:metric.mode==='card' && expanded?54:22)" @input="set('size',field($event))" /></label>
      <button type="button" @click="replace(current.split('|')[0].replace(/}$/, '') + '}')">恢复默认</button>
    </div>
    <input v-else-if="current && current !== '\n' && !current.startsWith('{')" class="text-input" :value="current" aria-label="编辑文字" @input="field($event) && replace(field($event))" @change="!field($event) && replace('')" />
    <small>{{ error || '拖动组件可调整顺序。更多数据与格式可在高级编辑中选择。' }}</small>
  </fieldset>
</template>

<style scoped>
.builder { display:grid; gap:12px; padding:0; border:0; margin:0; min-width:0; font-size:12px; color:var(--q-text-2); }
.row, label { display:flex; align-items:center; flex-wrap:wrap; gap:7px; min-width:0; }
.track { padding:12px; min-height:54px; border:1px dashed var(--q-border); background:var(--q-surface-soft); border-radius:12px; }
button,select { color:inherit; background:var(--q-surface); font:inherit; border:1px solid var(--q-border); padding:6px 10px; border-radius:8px; cursor:pointer; transition:background .15s,border-color .15s; }
button,.name { max-width:min(210px,100%); overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
button[draggable] { cursor:grab; }
button:disabled { opacity:.5; cursor:default; }
button:hover:not(:disabled),button[aria-pressed=true] { background:var(--q-brand-soft); border-color:var(--q-brand); color:var(--q-brand); }
input[type=range] { width:86px; }
input[type=color] { width:32px; height:26px; padding:0; border:none; }
input { accent-color:var(--q-brand); }
.name { font-weight:600; margin-right:auto; }
small { color:var(--q-text-3); font-size:11px; }
</style>
