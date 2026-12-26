<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, ref } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import QPage from '../design-system/components/QPage.vue'
import QIcon from '../design-system/components/QIcon.vue'
import QButton from '../design-system/components/QButton.vue'
import QModal from '../design-system/components/QModal.vue'
import { useLocalization } from '../localization/localization'

interface Status {
  installed:string|null; registered:boolean; present:boolean; update:boolean; cached:boolean; busy:boolean
  release:{ version:string; size:number; sha256:string }
}
type Action = 'install'|'uninstall'|'open'|'defaults'|'check'
const { currentLocale,t }=useLocalization()
const tr=(zh:string,en:string)=>currentLocale.value.startsWith('zh')?zh:en
const app=ref<Status>(), busy=ref<Action>(), confirm=ref<'install'|'uninstall'>()
const progress=ref(0), notice=ref(''), error=ref(false)
const locked=computed(()=>Boolean(busy.value||app.value?.busy))
const size=computed(()=>((app.value?.release.size||0)/1048576).toFixed(1)+' MB')
const installLabel=computed(()=>app.value?.update?tr('更新','Update'):app.value?.cached?tr('从缓存安装','Install from cache'):tr('下载并安装','Download and install'))
const status=computed(()=>!app.value?.present?app.value?.registered?tr('安装不完整','Incomplete'):tr('未安装','Not installed'):
  app.value?.update?tr('有可用更新','Update available'):tr('已安装','Installed'))
function failure(e:unknown) {
  const messages:Record<string,string>={
    offline:tr('暂时无法访问附属应用源。已安装的应用和本地安装包仍然可用。','The app feed is unavailable. Installed apps and cached packages still work.'),
    invalid:tr('清单或安装包校验失败，已停止安装。','Invalid manifest or package. Installation stopped.'),
    running:tr('请先关闭青影，再进行更新或卸载。','Close Qing Player before updating or uninstalling.'),
    busy:tr('正在处理另一项操作。','Another task is in progress.'),
    storage:tr('无法读写安装缓存，请检查磁盘空间。','Cannot access the package cache. Check available space.'),
    changed:tr('版本已变更，请刷新后重试。','Version changed. Refresh and try again.'),
  }
  error.value=true
  notice.value=messages[String(e)]||tr('操作未完成，请检查安装状态后重试。','Operation failed. Check the installation and try again.')
}
let timer:number|undefined, off:UnlistenFn|undefined, disposed=false
async function refresh(){
  if(busy.value)return
  window.clearTimeout(timer)
  try {
    const next=await invoke<Status>('companion_status')
    if(disposed||busy.value)return
    app.value=next
    if(next.busy)timer=window.setTimeout(refresh,800)
  }catch(e){failure(e)}
}
async function act(action:Action){
  if(locked.value)return
  const state=app.value
  confirm.value=undefined
  notice.value='';error.value=false
  progress.value=0;busy.value=action
  try {
    if(action==='open'){
      if(!await invoke<boolean>('qing_player',{launch:true}))throw 'missing'
    }else{
      const expected=action==='install'?state?.release.sha256:state?.installed
      const next=await invoke<Status>('companion_action',{action,expected:expected||''})
      app.value=next
      if(action==='check')notice.value=next.update?tr('发现新版本，可随时更新。','Update available.'):tr('已检查官方源，暂无更新。','Checked the official feed. No updates available.')
      if(action==='uninstall')notice.value=tr('青影已卸载，个人设置和播放记录已保留。','Uninstalled. Settings and history were kept.')
      if(action==='install')notice.value=tr('安装完成。','Installation complete.')
    }
  }catch(e){failure(e)}
  finally{busy.value=undefined;void refresh()}
}
onMounted(()=>{
  void refresh()
  window.addEventListener('focus',refresh)
  void listen<number>('companion-progress',({payload})=>{progress.value=payload}).then(fn=>{if(disposed)fn();else off=fn}).catch(()=>{})
})
onBeforeUnmount(()=>{disposed=true;window.clearTimeout(timer);window.removeEventListener('focus',refresh);off?.()})
</script>

<template>
<QPage>
  <div class="apps">
    <header>
      <div><h1>{{t('navigation.apps')}}</h1><p>{{tr('按需安装，独立运行。退出工具箱后仍可使用。','Install only what you need. Apps run even when the toolbox is closed.')}}</p></div>
      <QButton :disabled="locked" :loading="busy==='check'" @click="act('check')"><QIcon name="refresh" :size="16"/>{{tr('检查更新','Check for updates')}}</QButton>
    </header>
    <article v-if="app">
      <div class="intro">
        <svg class="mark" viewBox="0 0 64 64" aria-hidden="true">
          <defs><linearGradient id="jade" x2=".85" y2="1"><stop stop-color="#294655"/><stop offset="1" stop-color="#0a141e"/></linearGradient></defs>
          <rect width="64" height="64" rx="17" fill="url(#jade)"/>
          <circle cx="32" cy="32" r="20" stroke="#8defda" stroke-width="3" fill="none"/>
          <path fill="#a4f6de" d="M26 22Q26 20 28 21L44 31Q46 32 44 33L28 43Q26 44 26 42Z"/>
        </svg>
        <div class="name"><h2>{{tr('青影','Qing Player')}} <small v-if="currentLocale.startsWith('zh')">Qing Player</small></h2>
          <p>{{tr('播放视频和音乐、浏览图片，也能直接查看 Wallpaper Engine 订阅的视频。','Play video and audio, view photos and browse subscribed Wallpaper Engine videos.')}}</p>
        </div>
        <span class="state" :class="{ready:app.present&&!app.update}">{{status}}</span>
      </div>
      <div class="facts">
        <div><small>{{tr('本机版本','Installed')}}</small><b>{{app.installed?'v'+app.installed:'—'}}</b></div>
        <div><small>{{tr('可用版本','Available')}}</small><b>v{{app.release.version}}</b></div>
        <div><small>{{tr('安装包','Installer')}}</small><b>{{size}}{{app.cached?tr(' · 已缓存',' · Cached'):''}}</b></div>
      </div>
      <footer>
        <QButton v-if="app.present" variant="primary" :disabled="locked" @click="act('open')"><QIcon name="running" :size="15"/>{{tr('打开','Open')}}</QButton>
        <QButton v-if="!app.present||app.update" :variant="app.present?'secondary':'primary'" :disabled="locked" @click="confirm='install'"><QIcon name="download" :size="16"/>{{installLabel}}</QButton>
        <QButton v-if="app.registered&&app.present" :disabled="locked" @click="act('defaults')">{{tr('设置默认打开方式','Default apps')}} ↗</QButton>
        <QButton v-if="app.registered" class="remove" variant="ghost" :disabled="locked" @click="confirm='uninstall'">{{tr('卸载','Uninstall')}}</QButton>
      </footer>
      <div v-if="busy==='install'" class="progress" role="status">
        {{progress===101?tr('正在安装…','Installing…'):tr('正在准备安装包','Preparing installer')+' · '+progress+'%'}}
        <progress max="100" :value="progress"></progress>
      </div>
      <p v-else-if="app.busy||busy==='uninstall'">{{tr('正在处理，请稍候…','Working…')}}</p>
    </article>
    <p role="status" v-if="notice" :class="{error}">{{notice}}</p>
    <p class="tip" v-if="app?.present">{{tr('在青影的「偏好设置 → 工具箱联动」中，可以选择跟随工具箱的主题色和字体。','In Qing Player preferences, choose whether to follow toolbox colors and fonts.')}}</p>
  </div>
  <QModal :open="!!confirm" :title="confirm==='uninstall'?tr('卸载青影？','Uninstall Qing Player?'):installLabel+' Qing Player'" @close="confirm=undefined">
    <p v-if="confirm==='uninstall'">{{tr('将移除播放器和打开方式注册，保留收藏、播放记录及偏好设置。不会删除媒体文件或创意工坊订阅。','Remove the player and its file associations. Favorites, history, preferences, files and subscriptions are kept.')}}</p>
    <p v-else>Qing Player v{{app?.release.version}} · {{size}}<br>{{tr('校验通过后为当前用户安装，不会更改默认打开方式。','The verified package installs for this user without changing defaults.')}}</p>
    <template #actions>
      <QButton @click="confirm=undefined">{{tr('取消','Cancel')}}</QButton>
      <QButton :variant="confirm==='uninstall'?'danger':'primary'" @click="confirm&&act(confirm)">{{confirm==='uninstall'?tr('确认卸载','Uninstall'):installLabel}}</QButton>
    </template>
  </QModal>
</QPage>
</template>
<style scoped>
.apps{width:min(100%,1050px);margin:0 auto;color:var(--q-text)}
header,.intro,footer,.facts,h2{display:flex;align-items:center;gap:14px}
header{justify-content:space-between;margin-bottom:24px;flex-wrap:wrap}
h1,h2,p{margin:0}
h1{font-size:26px}
h2{font-size:20px;gap:10px}
p,small{font-size:13px;line-height:1.7;color:var(--q-text-2);font-weight:450}
p{margin-top:6px}
article{padding:26px;border:1px solid var(--q-border);background:var(--q-surface);border-radius:var(--q-radius-lg)}
.mark{width:60px;flex:none;filter:drop-shadow(0 5px 7px #08333a20)}
.name{flex:1}
.state{padding:5px 11px;border-radius:30px;background:var(--q-brand-soft);color:var(--q-brand);font-size:12px;font-weight:600}
.ready{color:var(--q-success);background:color-mix(in srgb,currentColor 10%,transparent)}
.facts{margin:24px 0;padding:16px 6px;border-radius:var(--q-radius);background:var(--q-surface-soft);gap:0}
.facts div{flex:1;display:grid;padding:0 20px;gap:4px}
.facts div+div{border-left:1px solid var(--q-border)}
.facts b{font-size:14px;font-variant-numeric:tabular-nums}
footer{flex-wrap:wrap;gap:10px}
.remove{margin-left:auto;color:var(--q-danger)}
.tip,.progress,[role=status]{margin-top:16px}
.error{color:var(--q-warning)}
progress{display:block;width:100%;accent-color:var(--q-brand);margin-top:8px}
@media(max-width:740px){article{padding:16px}.facts div{padding:0 10px}.intro{align-items:flex-start;flex-wrap:wrap}.mark{width:46px}h2{flex-wrap:wrap}}
</style>
