import {createApp,nextTick} from 'vue'
const {invoke,events}=vi.hoisted(()=>({invoke:vi.fn(),events:{}}))
vi.mock('@tauri-apps/api/core',()=>({invoke,convertFileSrc:String}))
vi.mock('@tauri-apps/api/window',()=>({getCurrentWindow:()=>({
  listen:async(name,fn)=>{events[name]=fn;return ()=>delete events[name]},
  setTitle:vi.fn(),setTheme:async()=>{}
})}))
import {parseSource} from '../online'
const doc=(text,name='list.json')=>({text,name})
it('only reads script declarations, rejects unsafe or unsupported media',()=>{
  const source=parseSource(doc('/**\n * @name demo\n * @version 2\n */\nglobalThis.__executed=true','a.js'))
  expect(source).toMatchObject({name:'demo',version:'2',script:true,enabled:false,songs:[]})
  expect(globalThis.__executed).toBeUndefined()
  expect(parseSource(doc('/**\n * @qing-library [{"url":"https://example.org/s.wav"}]\n * @name test\n */','ok.js')).songs.length).toBe(1)
  expect(()=>parseSource(doc('#EXTM3U\n#EXT-X-TARGETDURATION:2\npart.ts'))).toThrow(/HLS/)
  expect(()=>parseSource(doc('file:///etc/1.mp3'))).toThrow()
  expect(()=>parseSource(doc('https://elsewhere.example.org/xx.wav'),'https://music.example.org/library.json')).toThrow()
  const tracks=parseSource(doc('#EXTM3U\n#EXTINF:1,one - Test\ns.wav\ns.wav'),'https://music.example.org/list.m3u')
  expect(tracks.songs.length).toBe(1)
  expect(tracks.songs[0]).toMatchObject({title:'Test',artist:'one',download:false,variants:[{url:'https://music.example.org/s.wav',ext:'wav',quality:'WAV'}]})
})
it('integrates personal library tracks, favorites, downloads and the real player queue',async()=>{
  vi.stubGlobal('ResizeObserver',class{observe(){} unobserve(){} disconnect(){}})
  const entry={path:'D:\\Samples\\Sample.wav',size:16044,kind:'audio',title:'Sample',ext:'wav'}
  const folder='D:\\My Music'
  const local={path:folder+'\\Local.flac',size:128,kind:'audio',title:'Local',ext:'flac'}
  invoke.mockImplementation(async(name,p)=>{
    if(name==='resolve')return []
    if(name==='pick'&&p.directory)return [folder]
    if(name==='library')return {items:p.roots?.includes(folder)?[local]:[],roots:[]}
    if(name==='music_folder')return 'D:\\Samples'
    if(name==='music_source')return doc(JSON.stringify({name:'Test',tracks:[
      {title:'Sample',artist:'Tester',variants:[{url:'https://example.org/1.mp3'},{url:'https://example.org/1.wav'}],download:true},
      {title:'Other',url:'https://example.org/2.wav'}
    ]}))
    if(name==='music_fetch')return p.progressive&&p.url.endsWith('/2.wav')?{stream:p.job,size:400000}:entry
    if(name==='sources')return [73]
    if(name==='status')return {loaded:true,time:0,duration:1}
  })
  const {default:Player}=await import('../Player.vue')
  const root=document.createElement('div')
  document.body.append(root)
  const app=createApp(Player)
  app.mount(root)
  const flush=async()=>{await new Promise(r=>setTimeout(r,10));await nextTick()}
  const click=async s=>{root.querySelector(s).click();await flush()}
  await flush()
  await click('nav [title="在线音乐"]')
  expect(root.querySelector('.lookup')).toBeTruthy()
  expect(root.querySelector('.pick [aria-pressed=true]').textContent).toBe('可直接播放')
  await click('.finder .hint button')
  expect(root.querySelector('.finder .hint').textContent).toContain('本地 1 首')
  await click('.finder .albums button')
  expect(root.querySelector('.audio h2').textContent).toBe('Local')
  expect(invoke).toHaveBeenCalledWith('control',expect.objectContaining({action:'open',id:73,displayName:null}))
  expect(invoke.mock.calls.some(c=>c[0]==='music_page')).toBe(false)
  await click('[title="返回媒体库"]')
  await click('.switch button:first-child')
  await click('.intro button')
  expect(root.querySelectorAll('.song')).toHaveLength(2)
  expect(root.querySelectorAll('.song')[1].querySelector('[title="曲库未授权下载"]').disabled).toBe(true)
  const input=root.querySelector('.cloud input[type=search]')
  input.value='Tester';input.dispatchEvent(new Event('input'));await flush()
  expect(root.querySelectorAll('.song')).toHaveLength(1)
  const quality=root.querySelector('.song select')
  quality.value='1';quality.dispatchEvent(new Event('change'));await flush()
  await click('[title="收藏歌曲"]')
  expect(JSON.parse(localStorage.favorites)[0]).toMatch(/^qing:/)
  await click('[title="添加到歌单"]')
  const name=root.querySelector('.dialog input')
  name.value='Travel';name.dispatchEvent(new Event('input'));await flush()
  root.querySelector('.dialog form').dispatchEvent(new Event('submit',{cancelable:true}));await flush()
  expect(JSON.parse(localStorage['music:lists'])[0].keys).toEqual(JSON.parse(localStorage.favorites))
  await click('[title="下载歌曲"]')
  expect(root.textContent).toContain('已保存')
  expect(JSON.parse(localStorage.folders)).toContain('D:\\Samples')
  expect(invoke).toHaveBeenCalledWith('music_fetch',expect.objectContaining({save:'Tester - Sample',ext:'wav'}))
  await click('.switch button:first-child')
  await click('.song .track')
  expect(root.querySelector('.audio h2').textContent).toBe('Sample')
  expect(invoke).toHaveBeenCalledWith('control',expect.objectContaining({action:'open',id:73,displayName:'Sample'}))
  events['media-command']({payload:{action:'next'}});await flush()
  expect(root.querySelector('.audio h2').textContent).toBe('Other')
  const stream=invoke.mock.calls.find(c=>c[0]==='music_fetch'&&c[1].url.endsWith('/2.wav'))[1]
  expect(invoke).toHaveBeenCalledWith('control',expect.objectContaining({action:'stream',id:stream.job,displayName:'Other'}))
  events['media-command']({payload:{action:'previous'}});await flush()
  expect(invoke).toHaveBeenCalledWith('music_cancel',{job:stream.job})
  app.unmount();root.remove()
})
it('searches real local rows and offers playback or download immediately for a personal URL',async()=>{
  const {section,filter,selected}=await import('../online')
  section.value='tracks';filter.value='';selected.value=''
  const {default:OnlineMusic}=await import('../OnlineMusic.vue')
  const root=document.createElement('div')
  const onPlay=vi.fn()
  const local=[{title:'My Recording',path:'D:\\audio\\test.wav',kind:'audio',id:4,ext:'wav'}]
  const app=createApp(OnlineMusic,{likes:[],local,onPlay})
  app.mount(root)
  const fill=async(type,text)=>{
    const el=root.querySelector('input[type='+type+']')
    el.value=text;el.dispatchEvent(new Event('input'));await nextTick()
  }
  await fill('search','recording my')
  root.querySelector('.song .track').click()
  expect(onPlay).toHaveBeenCalledWith(local[0],local)
  await fill('search','')
  await fill('url','https://audio.example.org/demo.mp3')
  expect(root.querySelector('.links').textContent).toContain('下载')
  root.querySelector('.links').dispatchEvent(new Event('submit',{cancelable:true}))
  await nextTick()
  expect(onPlay).toHaveBeenLastCalledWith(expect.objectContaining({online:true,title:'demo'}),[expect.objectContaining({title:'demo'})])
  await fill('url','https://audio.example.org/demo.mp3')
  root.querySelector('.links button[type=button]').click()
  await nextTick()
  expect(invoke).toHaveBeenCalledWith('music_fetch',expect.objectContaining({url:'https://audio.example.org/demo.mp3',ext:'mp3',save:'demo'}))
  app.unmount()
})
