<script setup lang="ts">
import { computed, nextTick, onMounted, onBeforeUnmount, ref } from 'vue'
import { Channel, invoke } from '@tauri-apps/api/core'
import QrcodeVue from 'qrcode.vue'
import QButton from '../design-system/components/QButton.vue'

const props = defineProps<{peerId:string; zh:boolean}>()
type Update = { session:string; state:string; serial?:string; qr?:string; chunk?:string }
const link = ref<Update>()
const active = computed(() => link.value?.state === 'active')
const working = ref(false)
const running = ref(false)
const shell = ref(false)
const status = ref('')
const code = ref('')
const port = ref('')
const line = ref('')
const input = ref<HTMLInputElement>()
const screen = ref<HTMLPreElement>()
const log = ref('')
const partial = ref('')
const entries = ref<[string,string,string][]>([])
let history: string[] = []
const histories: string[][] = [history, []]
function switchShell(value:boolean) {
  shell.value = value
  history = histories[Number(value)]
  index = history.length
  draft = ''
  suggest.value = false
}
let index = 0
let draft = ''
let closed = false
let stopping = false
const showPair = ref(false)
const hints:Record<string,string> = {
  confirm:'请在手机工具箱确认授权，调试期间不投屏。', connecting:'正在连接无线调试…',
  verifying:'正在核对手机身份…', pair:'仍在查找无线调试连接。已配对可直接填连接端口，无需重新扫码。',
  checking:'已发现无线调试连接，正在重试身份核对…',
  paired:'配对成功，等待无线调试连接…', retry:'请重新配对。', noPairPort:'未找到配对服务，请保持配对码弹窗打开。',
  portFailed:'连接失败，请填写无线调试首页的连接端口。'
}
function message(e:unknown) { return (e as {message?:string})?.message || String(e) }
function scroll() { void nextTick(() => { if (screen.value) screen.value.scrollTop = screen.value.scrollHeight }) }
function print(s:string) { log.value = (log.value + s.trimEnd() + '\n').slice(-196608); scroll() }
async function pair(value:string) {
  if (!link.value?.session) return
  try { await invoke('remote_pair_input',{session:link.value.session,code:value}); code.value = '' }
  catch (e) { status.value = message(e) }
}
function disconnect() { stopping = true; void pair('') }
async function connect() {
  showPair.value = false
  if (working.value) return
  stopping = false
  working.value = true
  status.value = '正在请求手机授权…'
  try {
    const progress = new Channel<Update>()
    progress.onmessage = update => {
      if (update.state === 'output') {
        if (running.value && link.value?.session === update.session) { partial.value += update.chunk || ''; scroll() }
        return
      }
      link.value = update
      if (closed || stopping) { disconnect(); return }
      status.value = hints[update.state] || ''
      if (active.value) void nextTick(() => input.value?.focus())
    }
    await invoke('start_android_remote',{peerId:props.peerId,quality:'adb-console',progress})
    status.value = '已断开'
  } catch(e) { status.value = stopping ? '已断开' : message(e) }
  finally { working.value = false; link.value = undefined; code.value = port.value = ''; switchShell(false) }
}
onMounted(async () => {
  try { entries.value = await invoke('adb_console_catalog') }
  catch(e) { print(message(e)) }
})
onBeforeUnmount(() => { closed = true; if (working.value) disconnect() })

const choices = computed(() => entries.value.filter(([cmd]) => !shell.value || cmd.startsWith('shell '))
  .map(([cmd,zh,en]) => ({cmd:shell.value ? cmd.slice(6) : 'adb ' + cmd, label:props.zh ? zh : en})))
const selected = ref(0)
const suggest = ref(false)
const matches = computed(() => {
  const value = line.value.trimStart().toLowerCase()
  const prefix = !shell.value && value && !'adb '.startsWith(value) && !value.startsWith('adb ') ? 'adb ' : ''
  return choices.value.filter(item => item.cmd.startsWith(prefix + value)).slice(0,5)
})
function complete(cmd:string) {
  line.value = cmd.split('<')[0].trimEnd() + ' '
  suggest.value = false
  input.value?.focus()
}
function keys(e:KeyboardEvent) {
  if (e.isComposing) return
  if (e.key === 'Escape' && suggest.value) { e.preventDefault(); e.stopPropagation(); suggest.value = false; return }
  if (e.key === 'Tab' && !e.shiftKey && suggest.value && matches.value.length) {
    e.preventDefault(); e.stopPropagation(); complete(matches.value[selected.value].cmd); return
  }
  if (!['ArrowUp','ArrowDown'].includes(e.key)) return
  e.preventDefault()
  const step = e.key === 'ArrowUp' ? -1 : 1
  if (suggest.value && matches.value.length) {
    selected.value = (selected.value + step + matches.value.length) % matches.value.length
  } else {
    if (index === history.length) draft = line.value
    index = Math.max(0, Math.min(history.length,index+step))
    line.value = history[index] ?? draft
  }
}
async function run() {
  const text = line.value.trim()
  if (!text || running.value) return
  suggest.value = false
  if (text === 'clear' || text === 'cls') { log.value = ''; line.value = ''; return }
  if (text === 'help') { print(choices.value.map(i=>i.cmd+'  ·  '+i.label).join('\n')); line.value=''; return }
  if (!active.value) { status.value = '请先连接无线 ADB，再按 Enter 执行。'; return }
  line.value = ''
  if (shell.value && text === 'exit') { switchShell(false); return }
  if (!shell.value && /^(adb\s+)?shell$/.test(text)) { switchShell(true); print('Shell · 每行独立执行，exit 返回 ADB'); return }
  const command = shell.value ? 'shell ' + text : text
  if (history.at(-1) !== text) history.push(text)
  if (history.length > 60) history.shift()
  index = history.length
  print((shell.value ? '$ ' : '› ') + text)
  running.value = true
  try {
    const out = await invoke<string>('adb_console_run',{session:link.value!.session,line:command})
    print(out || 'OK')
  } catch(e) { print(message(e)) }
  finally { partial.value = ''; running.value = false; void nextTick(() => input.value?.focus()) }
}
</script>

<template>
  <div class="adb">
    <div class="toolbar">
      <strong :class="{live:active}">{{ active ? link?.serial : working ? '无线 ADB · 连接中' : '无线 ADB · 未连接' }}</strong>
      <QButton v-if="working" size="small" @click="disconnect">{{ active ? '断开' : '取消连接' }}</QButton>
      <QButton v-else size="small" variant="primary" @click="connect">{{ zh ? '连接此设备' : 'Connect' }}</QButton>
    </div>
    <div v-if="!active" role="status">{{ status || '请开启手机无线调试和工具箱局域网指令。仅连接当前手机，不启动投屏。' }}</div>
    <div v-if="link?.qr" class="pair">
      <QButton v-if="!showPair" @click="showPair = true">首次配对或重新配对</QButton>
      <QrcodeVue v-else :value="link.qr" :size="128" :margin="3" render-as="svg" />
      <div>
        <form v-if="showPair" @submit.prevent="pair(code)"><input v-model="code" type="password" maxlength="6" placeholder="六位配对码" autocomplete="off" /><QButton type="submit" :disabled="!/^\d{6}$/.test(code)">配对</QButton></form>
        <form @submit.prevent="pair('connect:'+port)"><input v-model="port" maxlength="5" placeholder="连接端口" /><QButton type="submit" :disabled="!/^\d{4,5}$/.test(port)">直连</QButton></form>
      </div>
    </div>
    <div v-else class="terminal">
      <pre ref="screen" tabindex="0">{{ log || '输入 help 查看示例，或直接输入 ADB 命令。\n设备由工具箱指定，无需填写 -s。' }}{{ partial }}</pre>
      <div v-if="suggest && matches.length" class="choices">
        <button v-for="(item,i) in matches" :key="item.cmd" type="button" :class="{current:i===selected}" @mousedown.prevent @click="complete(item.cmd)"><code>{{ item.cmd }}</code><span>{{ item.label }}</span></button>
      </div>
      <form @submit.prevent="run">
        <b>{{ shell ? '$' : '›' }}</b>
        <input ref="input" v-model="line" :placeholder="shell ? 'getprop ro.product.model' : 'adb shell …'" maxlength="8192" spellcheck="false" autocomplete="off" :readonly="running" aria-label="ADB 命令" @input="suggest=!!line;selected=0" @keydown="keys" />
        <button v-if="running" type="button" @click="disconnect">停止并断开</button>
        <button v-else type="submit" :disabled="!line.trim()">执行 ↵</button>
      </form>
    </div>
    <small>Tab 补全　↑ ↓ 候选 / 历史　Esc 收起提示　clear 清屏 · 关闭窗口结束调试</small>
  </div>
</template>

<style scoped>
.adb{display:grid;gap:12px;min-width:0;font-size:13px;color:var(--q-text-2)}
.toolbar,.pair,form,.choices button{display:flex;align-items:center;gap:10px}
.toolbar,.choices button{justify-content:space-between}
.live{color:var(--q-success)}
.pair form{margin:8px 0}.pair input{padding:8px;border:1px solid var(--q-border);border-radius:8px;width:130px}
.terminal{background:#101929;color:#e0eafb;border-radius:14px;overflow:hidden;min-width:0}
pre,code,.terminal input{font:13px/1.65 Consolas,monospace}
pre{white-space:pre-wrap;overflow-wrap:anywhere;overflow:auto;margin:0;padding:16px;height:clamp(112px,24vh,242px);user-select:text}
.terminal form{padding:10px 14px;border-top:1px solid #ffffff20}
.terminal input{min-width:0;flex:1;color:inherit;background:transparent;border:none;outline:none}
.terminal b{color:#76e2cb;font-size:22px}
.terminal button{border:0;background:#243855;color:inherit;cursor:pointer;border-radius:7px;padding:6px 10px}
.terminal button:disabled{opacity:.5}.choices{padding:6px;background:#17253b}
.choices button{width:100%;background:transparent;text-align:left;padding:4px 10px}
.choices button.current,.choices button:hover{background:#2a4269}
.choices span{font-size:12px;color:#acc8eb}
</style>
