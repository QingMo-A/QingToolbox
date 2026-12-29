import {createApp,nextTick} from 'vue'
const {invoke,win,events}=vi.hoisted(()=>{
  const events={}
  return {invoke:vi.fn(),events,win:{
    listen:async(name,fn)=>{events[name]=fn;return ()=>delete events[name]},
    setTitle:vi.fn(),setTheme:async()=>{},setFullscreen:vi.fn()
  }}
})
vi.mock('@tauri-apps/api/core',()=>({invoke,convertFileSrc:String}))
vi.mock('@tauri-apps/api/window',()=>({getCurrentWindow:()=>win}))
const rows=['a.WAV','b.flac','c.mp4','d.mkv','e.jpg','f.webp'].map((title,i)=>({
  title,path:'D:\\Media\\'+title,ext:title.split('.')[1],kind:['audio','video','image'][Math.floor(i/2)],size:300
}))
it('groups external single opens by media family, keeping selection, gestures and explicit lists',async()=>{
  vi.stubGlobal('matchMedia',()=>Object.assign(new EventTarget(),{matches:false}))
  vi.stubGlobal('ResizeObserver',class{observe(){} unobserve(){} disconnect(){}})
  let selected=[rows[1]]
  invoke.mockImplementation(async (name,p)=>{
    if(name==='library')return {roots:p.roots||[],items:p.roots?.[0]==='D:\\Media\\'?rows:[]}
    if(name==='resolve')return p.paths===null?selected:[]
    if(name==='sources')return p.paths.map((_,i)=>i)
    if(name==='status')return {loaded:true,time:0,duration:20,paused:false}
    if(name==='playback_tracks')return {tracks:[
      {kind:'audio',id:1,lang:'eng',codec:'aac',selected:true},
      {kind:'audio',id:2,lang:'zho',codec:'flac',selected:false},
      {kind:'sub',id:1,external:true,title:'Film.zh.srt',selected:true}
    ],source:'pq',target:'srgb',subDelay:0,audioDelay:0}
    if(name==='decode_info')return {container:'mov,mp4',video:'hevc',audio:'eac3',hardware:'d3d11va',width:3840,height:2160,fps:23.976,sampleRate:48000}
    if(name==='lyrics')return [{at:0,text:'Line A'},{at:1500,text:'Line B'}]
  })
  const {default:Player}=await import('../Player.vue')
  const app=createApp(Player)
  const root=document.createElement('div')
  app.mount(root)
  const flush=async()=>{await new Promise(r=>setTimeout(r,10));await nextTick()}
  await flush()
  const count=()=>root.querySelector('.controls small').textContent
  expect(count()).toBe('2 / 2')
  expect(root.querySelector('.lyrics [aria-current=true]').textContent).toBe('Line A')
  await new Promise(r=>setTimeout(r,180))
  root.querySelectorAll('.lyrics button')[1].click()
  await nextTick()
  expect(root.querySelector('.lyrics [aria-current=true]').textContent).toBe('Line B')
  expect(invoke.mock.calls.some(([n,p])=>n==='control'&&p.action==='seek')).toBe(true)
  root.querySelector('[title="显示或隐藏同步歌词"]').click()
  await nextTick()
  expect(root.querySelector('.lyrics')).toBeNull()
  root.querySelector('[title="显示或隐藏同步歌词"]').click()
  await nextTick()
  const pauses=()=>invoke.mock.calls.filter(([name,p])=>name==='control'&&p.action==='pause').length
  const waitClick=()=>new Promise(r=>setTimeout(r,290))
  root.querySelector('.audio').click()
  await waitClick()
  expect(pauses()).toBe(1)
  root.querySelector('.audio').click()
  root.querySelector('.audio').click()
  await waitClick()
  expect(win.setFullscreen).toHaveBeenLastCalledWith(true)
  expect(pauses()).toBe(1)
  selected=[rows[2]]
  events['open-files']()
  await flush()
  expect(count()).toBe('1 / 2')
  expect(root.querySelector('.lyrics')).toBeNull()
  events['video-click']()
  events['video-click']()
  await waitClick()
  expect(win.setFullscreen).toHaveBeenLastCalledWith(false)
  expect(pauses()).toBe(1)
  expect(invoke).toHaveBeenCalledWith('subtitle_files',expect.objectContaining({automatic:true}))
  root.querySelector('[title="字幕与同步"]').click()
  await flush()
  expect(root.querySelector('.playback-tools').textContent).toContain('Film.zh.srt')
  root.querySelector('.playback-tools .track').click()
  await flush()
  expect(invoke).toHaveBeenCalledWith('set_track',expect.objectContaining({kind:'sub',value:0}))
  root.querySelector('.playback-tools .link').click()
  await flush()
  expect(invoke).toHaveBeenCalledWith('subtitle_files',expect.objectContaining({automatic:false}))
  root.querySelector('[title="音轨与同步"]').click()
  await flush()
  const second=root.querySelectorAll('.playback-tools .track')[1]
  expect(second.textContent).toContain('中文')
  second.click()
  await flush()
  expect(invoke).toHaveBeenCalledWith('set_track',expect.objectContaining({kind:'audio',value:2}))
  root.querySelector('[title="HDR 与调色"]').click()
  await flush()
  const slider=root.querySelector('input[aria-label="亮度"]')
  slider.value='27'
  slider.dispatchEvent(new Event('input'))
  await flush()
  expect(invoke).toHaveBeenCalledWith('set_picture',expect.objectContaining({picture:expect.objectContaining({brightness:27})}))
  expect(JSON.parse(localStorage.getItem('pictureV1')).brightness).toBe(27)
  root.querySelector('.playback-tools .link').click()
  await flush()
  expect(JSON.parse(localStorage.getItem('pictureV1')).brightness).toBe(0)
  window.dispatchEvent(new KeyboardEvent('keydown',{key:'i'}))
  await flush()
  const panel=root.querySelector('.decode')
  expect(panel.textContent).toContain('H.265 / HEVC')
  expect(panel.textContent).toContain('D3D11VA')
  expect(panel.textContent).toContain('Dolby Digital Plus')
  expect(panel.textContent).toContain('3840 × 2160')
  panel.querySelector('.side-picker button:last-child').click()
  await flush()
  expect(invoke).toHaveBeenCalledWith('control',{action:'decoder',software:true})
  expect(localStorage.getItem('softwareDecode')).toBe('true')
  events['media-command']({payload:{action:'next'}})
  await flush()
  expect(root.querySelector('.decode')).not.toBe(panel)
  expect(invoke).toHaveBeenCalledWith('control',expect.objectContaining({action:'open',software:true}))
  expect(win.setTitle).toHaveBeenLastCalledWith('d.mkv · Qing Player')
  events['video-click']()
  selected=[rows[4]]
  events['open-files']()
  await flush()
  expect(root.querySelector('.decode')).toBeNull()
  expect(count()).toBe('1 / 2')
  await waitClick()
  expect(pauses()).toBe(1)
  selected=[rows[0],rows[2],rows[4]]
  events['open-files']()
  await flush()
  expect(count()).toBe('1 / 3')
  const loads=()=>invoke.mock.calls.filter(([cmd,p])=>cmd==='control'&&['open','stop'].includes(p.action)).length
  const before=loads()
  root.querySelector('[title="返回主页"]').click()
  await flush()
  expect(root.querySelector('.home')).toBeTruthy()
  expect(root.querySelector('.now-playing').title).toBe('a.WAV')
  selected=[rows[4]]
  events['open-files']()
  await flush()
  root.querySelector('[title="下一项"]').click()
  await flush()
  expect(root.querySelector('.drag').textContent).toBe('f.webp')
  expect(loads()).toBe(before)
  events['media-command']({payload:{action:'next'}})
  await flush()
  expect(loads()).toBe(before) // the remaining items in the mixed list aren't audio
  selected=[rows[0]]
  events['open-files']()
  await flush()
  selected=[rows[4]]
  events['open-files']()
  await flush()
  events['media-command']({payload:{action:'next'}})
  await flush()
  expect(root.querySelector('.drag').textContent).toBe('e.jpg')
  expect(root.querySelector('.now-playing').title).toBe('b.flac')
  expect(loads()).toBe(before+2)
  events['go-home']()
  await flush()
  expect(root.querySelector('.home')).toBeTruthy()
  root.querySelector('.now-playing').click()
  await flush()
  expect(root.querySelector('.audio h2').textContent).toBe('b.flac')
  expect(count()).toBe('2 / 2')
  expect(loads()).toBe(before+2)
  selected=[rows[3]]
  events['open-files']()
  await flush()
  expect(root.querySelector('.now-playing')).toBeNull()
  expect(loads()).toBe(before+3)
  app.unmount()
})
