<script setup lang="ts">
import G from './Glyph.vue'
import HomePage from './HomePage.vue'
import OnlineMusic from './OnlineMusic.vue'
import {computed} from 'vue'
import {cacheBytes,cacheTotal,cachePhase,catalog,enqueue,tasks,variant} from './online'
import QueuePanel from './QueuePanel.vue'
import LyricsPane from './LyricsPane.vue'
import DecodePanel from './DecodePanel.vue'
import PlaybackTools from './PlaybackTools.vue'
import NowPlaying from './NowPlaying.vue'
import {audio,showAudio,imageFailed} from './player'
import {tool,toggleTool,sessionId,autoSub} from './player'
import {showInfo,toggleInfo,software,setDecoder,retrySoftware} from './player'
import {usePlayer,playerClick as screenClick,lyrics,showLyrics} from './player'
import {followTheme,followFont} from './appearance'
const {queueSide,selectedFolder,folderOptions,localItems,win,page,tabs,visible,total,info,busy,query,sort,likes,history,queue,index,current,folders,roots,paused,time,duration,speed,mode,volume,zoom,rotation,offset,screen,showQueue,error,pinned,full,failed,loading,positions,tab,like,open,step,toggle,changeMode,control,seek,clock,size,back,pick,refresh,fullscreen,pin,addFolder,removeFolder,reset,close,defaults}=usePlayer()
const modes:Record<string,string>={queue:'列表循环',loop:'单曲循环',shuffle:'随机播放'}
const song=computed(()=>current.value?.online?catalog.value.get(current.value.path):undefined)
const download=computed(()=>{
  if(!song.value)return
  const url=variant(song.value).url
  return [...tasks.value].reverse().find(t=>t.variant.url===url)
})
const status=computed(()=>download.value&&!['失败','已取消'].includes(download.value.status)?download.value.status:'')
function pan(e:PointerEvent){if(e.buttons===1)offset.value=[offset.value[0]+e.movementX,offset.value[1]+e.movementY]}
function magnify(n:number){zoom.value=Math.max(.1,Math.min(12,zoom.value*n))}
</script>
<template>
<main :class="{viewing:current}">
<header>
  <button v-if="current" :title="page==='home'?'返回主页':'返回媒体库'" @click="back"><G name="back"/></button>
  <div v-else class="brand"><img src="./icons/qing-player.svg" width="32" height="32" alt="" draggable="false">青影 <small>Qing Player</small></div>
  <div data-tauri-drag-region class="drag" @dblclick="win.toggleMaximize()">{{current?.title}}</div>
  <NowPlaying v-if="audio" :title="audio.title" :playing="!paused&&!loading" @click="showAudio"/>
  <button v-if="current" title="收藏" :class="{liked:likes.includes(current.path)}" @click="like(current)"><G name="heart"/></button>
  <button v-if="song?.download" :disabled="!!status" :title="download?.error||download?.path||'下载当前歌曲'" @click="enqueue([song])"><G name="download"/>{{status||'下载'}}</button>
  <button v-if="current&&current.kind!=='image'" title="播放信息 · I" :aria-pressed="showInfo" :class="{on:showInfo}" @click="toggleInfo"><G name="info"/></button>
  <button v-if="current&&current.kind!=='image'" title="播放调节" :class="{on:tool}" @click="tool?toggleTool():toggleTool(current.kind==='video'?'picture':'audio')"><G name="settings"/></button>
  <button v-if="current" title="播放队列" :class="{on:showQueue}" @click="toggleTool();showInfo=false;showQueue=!showQueue"><G name="queue"/></button>
  <button title="始终置顶" :class="{on:pinned}" @click="pin"><G name="pin"/></button>
  <button title="最小化" @click="win.minimize()"><G name="mini"/></button>
  <button title="最大化或还原" @click="full?fullscreen():win.toggleMaximize()"><G name="max"/></button>
  <button class="exit" :title="audio&&!paused?'转到后台播放 · Ctrl+Q 彻底退出':'关闭'" @click="close"><G name="close"/></button>
</header>
<div v-if="!current" class="shell">
<nav aria-label="青影导航">
  <template v-for="(label,key) in tabs" :key="key">
    <button v-if="key==='workshop'&&page!=='home'" class="primary" title="Ctrl + O" @click="pick"><G name="open"/>打开文件</button>
    <small v-if="key==='workshop'">媒体库</small><hr v-if="key==='heart'"/>
    <button :class="{active:page===key,bottom:key==='settings'}" :title="label" :aria-label="label" :aria-current="page===key?'page':undefined" @click="tab(String(key))"><G :name="String(key)"/><span>{{label}}</span>
    <b v-if="key==='workshop'&&page!=='home'&&info">{{info.items.length}}</b></button>
  </template>
</nav>
<HomePage v-if="page==='home'" @pick="pick" @tab="tab"/>
<OnlineMusic v-else-if="page==='online'" :likes="likes" :local="localItems" :playing="audio?.path" :scanning="busy" @folder="addFolder(false,true)" @play="open" @like="like"/>
<section v-else-if="page==='settings'" class="scroll settings">
<h1>偏好设置</h1>
<article class="queue-setting">
  <div><h3>播放队列位置</h3><p>窗口空间充足时显示缩略图，小窗口自动使用紧凑列表。</p></div>
  <div class="side-picker" role="group" aria-label="播放队列位置">
    <button v-for="side in (['left','right'] as const)" :key="side" :aria-pressed="queueSide===side" @click="queueSide=side">
      <svg width="21" height="16" viewBox="0 0 21 16" fill="none" stroke="currentColor"><rect x="1" y="1" width="19" height="14" rx="3"/><rect :x="side==='left'?3:13" y="3" width="5" height="10" rx="1" fill="currentColor" stroke="none"/></svg>
      {{side==='left'?'左侧':'右侧'}}
    </button>
  </div>
</article>
<article class="queue-setting">
  <div><h3>视频解码</h3><p>自动模式优先使用显卡。画面异常时可切换为软件解码。播放时按 I 查看实际解码方式。</p></div>
  <div class="side-picker" role="group" aria-label="视频解码">
    <button :aria-pressed="!software" @click="setDecoder(false)">自动</button>
    <button :aria-pressed="software" @click="setDecoder(true)">软件解码</button>
  </div>
</article>
<article class="companion"><h3>外挂字幕</h3>
  <p>自动匹配视频同目录下的同名字幕和带语言标记的字幕，如 片名.zh-Hans.srt。也可以在播放时手动添加。</p>
  <label><input type="checkbox" v-model="autoSub"> 打开视频时自动加载字幕</label>
</article>
<article class="companion"><h3>工具箱联动</h3>
  <p>关闭跟随后，青影使用自己的深色玻璃外观。切回播放器时同步最新设置。</p>
  <label><input type="checkbox" v-model="followTheme"> 跟随工具箱明暗模式和主题色</label>
  <label><input type="checkbox" v-model="followFont"> 跟随工具箱字体</label>
</article>
<article><h3>默认打开方式</h3><p>将青影设为视频、音频或图片的默认应用。具体格式由你在 Windows 设置中确认。</p><button @click="defaults">打开 Windows 默认应用 ↗</button></article>
<article v-for="work in [true,false]" :key="String(work)">
<h3>{{work?'创意工坊目录':'本地媒体目录'}}</h3>
<p>{{work?'自动发现 Steam 库中的 431960。其他库可以手动添加该目录。':'按住 Ctrl 或 Shift 可多选目录。只读取当前层的媒体文件，移除目录不会删除文件。'}}</p>
<div class="path" v-for="p in work?[...new Set([...(info?.roots||[]),...roots])]:folders" :key="p">
<span>{{p}}</span><button v-if="(work?roots:folders).includes(p)" :disabled="busy" @click="removeFolder(p,work)">移除</button><small v-else>自动发现</small></div>
<button @click="addFolder(work)" :disabled="busy"><G name="open"/>添加目录</button></article>
<article><h3>本机记录</h3><p>收藏、目录和播放位置仅保存在这台电脑上。</p><button @click="history=[];positions={};refresh()">清除最近打开和播放进度</button></article>
<p>Qing Player 0.2.11 · libmpv 0.41.0</p>
</section>
<section v-else class="library">
<div class="toolbar"><div><h1>{{tabs[page]}}</h1><small>{{busy?'正在扫描…':visible.length+' 项  ·  '+total}}</small></div>
<label><G name="search"/><input type="search" v-model="query" placeholder="搜索标题、标签或格式"></label>
<select v-if="!['heart','recent'].includes(page)" v-model="sort"><option value="new">最近更新</option><option value="name">名称排序</option><option value="size">文件大小</option></select>
<button title="刷新列表" :disabled="busy" @click="refresh"><G name="refresh"/></button>
</div>
<div class="subbar">
<span v-if="page==='workshop'">Wallpaper Engine<span v-if="info"> · 已略过 {{info.scenes}} 个场景、{{info.other}} 个其他项目{{info.failed?'、'+info.failed+' 个不可用项目':''}}</span></span>
<template v-else>
  <select v-if="page==='folder'" class="folder-picker" v-model="selectedFolder" aria-label="筛选本地目录" :title="selectedFolder||'全部目录'">
    <option value="">全部目录 · {{localItems.length}}</option>
    <option v-for="folder in folderOptions" :key="folder.path" :value="folder.path">{{folder.path}} · {{folder.count}}</option>
  </select>
  <button @click="addFolder(false)" :disabled="busy" title="按住 Ctrl 或 Shift 可多选目录"><G name="folder"/>添加目录</button>
</template>
<button v-if="visible.length" @click="mode='shuffle';open(visible[Math.floor(Math.random()*visible.length)],visible)"><G name="shuffle"/>随机播放</button>
</div>
<div class="scroll" :key="page">
<div class="cards" v-if="visible.length">
<div v-for="r in visible" :key="r.path" class="card">
<button class="entry" @click="open(r,visible)" :title="r.title+' · '+(r.online?r.tags:r.path)">
<div class="art"><G :name="r.kind"/>
<img v-if="r.url" :src="r.url" alt="" loading="lazy" decoding="async" @error="($event.target as HTMLImageElement).hidden=true">
<i><G :name="r.kind==='image'?'full':'play'"/></i><small>{{r.ext.toUpperCase()}}</small></div>
<strong>{{r.title}}</strong><small>{{r.online?'在线 · '+r.tags:size(r.size)}} {{positions[r.path]?' · 看到 '+clock(positions[r.path]):''}}</small>
</button>
<button class="fav" title="收藏或取消收藏" :class="{liked:likes.includes(r.path)}" @click="like(r)"><G name="heart"/></button>
</div>
</div>
<div v-else class="empty"><G :name="page"/><h3>{{busy?'读取媒体中…':query?'没有匹配的媒体':'这里还没有内容'}}</h3>
<p v-if="!busy">{{page==='folder'?'按住 Ctrl 或 Shift 可一次选择多个目录，只读取目录内的媒体文件。':page==='workshop'?'选择创意工坊的 431960 目录。':'拖入文件，或从磁盘选择媒体文件。'}}</p>
<button v-if="!busy" @click="page==='workshop'?addFolder(true):page==='folder'?addFolder(false):pick()">{{page==='workshop'?'选择创意工坊目录':page==='folder'?'添加目录':'打开文件'}}</button></div>
</div>
</section>
</div>
<template v-else>
<div class="stage">
<section ref="screen" class="screen">
<div class="empty" v-if="current.kind==='image'?imageFailed:failed"><h3>无法打开 {{current.ext.toUpperCase()}} 文件</h3><p>请检查文件是否已移动、损坏或格式不受支持。</p><button v-if="current.kind==='video'&&!software" @click="retrySoftware">用软件解码重试</button><button v-if="queue.length>1" @click="step(1)">下一项</button></div>
<div v-else-if="current.kind==='image'" class="photo" @wheel.prevent="magnify($event.deltaY>0?.88:1.14)" @pointermove="pan" @dblclick="reset">
<img :key="current.path" :src="current.url" draggable="false" :style="{transform:'translate('+offset[0]+'px,'+offset[1]+'px) scale('+zoom+') rotate('+rotation+'deg)'}" @error="imageFailed=true"></div>
<div v-else-if="current.kind==='audio'" class="audio" :class="{synced:lyrics.length&&showLyrics}" @click="screenClick" title="单击播放或暂停 · 双击切换全屏">
<div class="album">
<div class="vinyl" :class="{paused:paused||loading}" aria-hidden="true">
  <div class="pressing"><div class="label"><template v-if="current.online&&current.url"><img :src="current.url" class="sleeve" alt=""><i></i></template><template v-else><b>QING</b><i></i><span>STEREO</span></template></div></div>
  <div class="tonearm"><i></i></div>
</div>
<h2 :title="current.title">{{current.title}}</h2>
<small v-if="current.online&&cachePhase==='resolve'">正在获取播放地址…</small>
<small v-else-if="current.online&&cachePhase">{{loading?'正在缓冲':'后台缓存'}} · {{size(cacheBytes)}} {{cacheTotal?' / '+size(cacheTotal):''}}</small>
<small v-else>{{current.online?current.tags+' · ':''}}{{current.ext.toUpperCase()}} · {{size(current.size)}}</small></div>
<LyricsPane v-if="lyrics.length&&showLyrics" :key="current.path" :lines="lyrics" :time="time" @seek="seek"/>
</div>
</section>
<PlaybackTools v-if="tool" :key="sessionId" :session="sessionId" :video="current.kind==='video'" :ready="!loading&&!failed"/>
<DecodePanel v-else-if="showInfo" :key="current.path" :item="current" :loading="loading" :failed="failed" @close="showInfo=false"/>
<QueuePanel v-else-if="showQueue" :items="queue" :index="index" :side="queueSide" :paused="current.kind!=='image'&&paused" @select="open" @close="showQueue=false"/>
</div>
<footer>
<div v-if="current.kind!=='image'" class="seek"><small>{{clock(time)}}</small><input type="range" min="0" :max="duration" step=".1" :value="time" :style="{'--pct':(duration?time/duration*100:0)+'%'}" @input="seek(Number(($event.target as HTMLInputElement).value))"><small>{{clock(duration)}}</small></div>
<div class="controls">
<button :title="modes[mode]" @click="changeMode"><G :name="mode==='loop'?'loop':mode"/><span>{{modes[mode]}}</span></button>
<small>{{index+1}} / {{queue.length}}</small>
<div class="transport">
<button title="上一项" @click="step(-1)"><G name="prev"/></button>
<button v-if="current.kind!=='image'" class="toggle" title="播放 / 暂停 · 空格" @click="toggle"><G :name="paused||failed?'play':'pause'"/></button>
<button title="下一项" @click="step(1)"><G name="next"/></button>
</div>
<template v-if="current.kind==='image'">
<button @click="magnify(.8)">−</button><button @click="reset">{{Math.round(zoom*100)}}%</button><button @click="magnify(1.25)">＋</button><button title="顺时针旋转" @click="rotation+=90"><G name="refresh"/></button>
</template>
<template v-else>
<button v-if="current.kind==='video'" class="optional" title="字幕与同步" :class="{on:tool==='sub'}" @click="toggleTool('sub')">字幕</button>
<button v-if="current.kind==='audio'&&lyrics.length" :class="{on:showLyrics}" :aria-pressed="showLyrics" title="显示或隐藏同步歌词" @click="showLyrics=!showLyrics">歌词</button>
<button class="optional" title="音轨与同步" :class="{on:tool==='audio'}" @click="toggleTool('audio')">音轨</button>
<button v-if="current.kind==='video'" class="optional" title="HDR 与调色" :class="{on:tool==='picture'}" @click="toggleTool('picture')">画面</button>
<select v-model.number="speed" title="播放速度"><option v-for="v in [.5,.75,1,1.25,1.5,2,3]" :key="v" :value="v">{{v}}×</option></select>
<G name="volume"/><input type="range" v-model.number="volume" min="0" max="100" :style="{'--pct':volume+'%'}" title="音量">
</template>
<button title="全屏 · F" @click="fullscreen"><G name="full"/></button>
</div>
</footer>
</template>
<div v-if="error" class="toast" role="alert">{{error}}</div>
</main>
</template>
<style src="./style.css"></style>
