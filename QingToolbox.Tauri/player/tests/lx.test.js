import {createApp,nextTick} from 'vue'
import code from '../library.lx.example.js?raw'
import data from '../library.lx.example.json'
import {runLx} from '../pluginRuntime'
import {capabilities,requestLibrary} from '../lx'
import network from '../library.network.example.js?raw'
import {addSource,saveSources,sources,prepare,onlineRow,choices,enqueue,tasks,lxCatalog,resolveAudio,section,cancelCache} from '../online'
import OnlineMusic from '../OnlineMusic.vue'
import {compatibleLibrary,parseSource} from '../online'
import {matchMusic} from '../discovery'

const {invoke}=vi.hoisted(()=>({invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({invoke}))

const multi=code.replaceAll("'local'","'wy'").replace('local:', 'wy:').replace('qualitys: []',"qualitys: ['128k','flac','bad']")
  .replace("'.wav'","(info.type==='flac'?'.flac':'.mp3')")
beforeEach(()=>{
  saveSources([])
  tasks.value=[]
  invoke.mockReset()
  vi.stubGlobal('confirm',()=>true)
  vi.stubGlobal('Worker',class {
    terminate(){}
    async postMessage({code,lx,connected,reply,failure}){
      if(reply)return this.resolve(reply)
      if(failure)return this.reject(Error(failure))
      const transport=query=>new Promise((resolve,reject)=>{
        this.resolve=resolve;this.reject=reject;this.onmessage({data:{query}})
      })
      try{this.onmessage({data:{text:await runLx(code,lx,connected?transport:undefined)}})}
      catch(e){this.onmessage({data:{error:e.message,updateRequired:e.name==='LxUpdateRequired'}})}
    }
  })
})
afterEach(()=>vi.unstubAllGlobals())
it('distinguishes an update-only script from a working plugin with an upgrade notice',async()=>{
  const alert='lx.send(lx.EVENT_NAMES.updateAlert,{version:"2.0",url:"https://example.org/no-auto-load.js"})'
  await expect(runLx(alert,{mode:'init'})).rejects.toMatchObject({name:'LxUpdateRequired',message:expect.stringContaining('更新至 2.0')})
  const js=code.replace('send(EVENT_NAMES.inited,',alert+'; lx.request("/init",()=>send(EVENT_NAMES.inited,')+')'
  const request=vi.fn(async()=>({statusCode:200,text:'{}'}))
  const result=await runLx(js,{mode:'init'},request)
  expect(capabilities(result)).toHaveLength(1)
  expect(JSON.parse(result).qingUpdate).toContain('更新至 2.0')
  expect(request).toHaveBeenCalledTimes(1)
  expect(request.mock.calls[0][0].url).toBe('/init')
})
it('keeps the network error when an initialization request fails without inited',async()=>{
  const js='lx.request("/init",()=>{})'
  await expect(runLx(js,{mode:'init'},async()=>{throw Error('网络超时')})).rejects.toThrow('网络超时')
  await expect(runLx(js,{mode:'init'},async()=>({statusCode:503,text:''}))).rejects.toThrow('HTTP 503')
})
it('shows a local re-import action for asynchronous update alerts without overwriting the library',async()=>{
  const js='/**\n * @name 测试\n * @version 1.0\n * @update_url https://library.example.org/version.json\n */\n'+
    'lx.request("https://library.example.org/version.json",()=>lx.send("updateAlert",{log:"notice"}))'
  const files=[{name:'library.js',text:js},{name:'new.js',text:code}]
  invoke.mockImplementation(async name=>{
    if(name==='music_source')return files.shift()
    if(name==='lx_request')return {statusCode:200,text:'{"version":"1.2.3","updateUrl":"https://example.org/new.js"}'}
  })
  const root=document.createElement('div')
  section.value='sources'
  const app=createApp(OnlineMusic,{likes:[],local:[]})
  app.mount(root)
  try{
    invoke.mockClear()
    root.querySelector('.intro button').click()
    await vi.waitFor(()=>expect(root.textContent).toContain('「测试」 1.0 提示更新至 1.2.3'))
    expect(sources.value).toHaveLength(0)
    expect(invoke.mock.calls.map(c=>c[0])).toEqual(['music_source','lx_request'])
    Array.from(root.querySelectorAll('button')).find(b=>b.textContent==='选择新版 JS').click()
    await vi.waitFor(()=>expect(root.textContent).toContain('已识别 1 个音源'))
    expect(root.textContent).not.toContain('选择新版 JS')
    expect(sources.value).toHaveLength(1)
  }finally{app.unmount()}
})
it('never treats the metadata endpoint as the music resolver and keeps approval scoped to the version URL',async()=>{
  const check='https://updates.example.org/version.json'
  const js=code.replace('/**','/**\n * @update_url '+check).replace('send(EVENT_NAMES.inited,',
    'lx.request("'+check+'",()=>send(EVENT_NAMES.inited,')+')'
  invoke.mockImplementation(async name=>name==='music_source'?{name:'test.js',text:js}:{statusCode:200,text:'{}'})
  const src=await addSource('',undefined,'https://library.example.org')
  expect(src.lx.api).toBe('https://library.example.org')
  expect(src.lx.updateUrl).toBe(check)
  const bound=lxCatalog(src,JSON.stringify(data))
  saveSources([bound])
  await resolveAudio(bound.songs[0],bound.songs[0].variants[0])
  const checks=invoke.mock.calls.filter(c=>c[0]==='lx_request')
  expect(checks).toHaveLength(2)
  for(const [,req] of checks){
    expect(req.site).toBe('https://updates.example.org')
    expect(req.query.url).toBe(check)
  }
})
it('passes network resolver output to the playback cache and re-resolves for saving',async()=>{
  const api='https://library.example.org'
  invoke.mockImplementation(async(name,args)=>{
    if(name==='music_source')return {name:'online.js',text:network}
    if(name==='lx_request'){
      expect(args.site).toBe(api)
      expect(args.query.url).toBe(api+'/recordings/01.json')
      return {statusCode:200,contentType:'application/json',text:JSON.stringify({url:data.origin+'/take.wav'})}
    }
    if(name==='music_fetch')return {path:'recording.wav',size:44}
    if(name==='sources')return [18]
  })
  const source=await addSource('')
  const bound=lxCatalog(source,JSON.stringify({...data,api}))
  saveSources([bound])
  expect((await prepare(onlineRow(bound.songs[0]))).id).toBe(18)
  enqueue(bound.songs)
  await vi.waitFor(()=>expect(tasks.value[0]?.status).toBe('已保存'))
  expect(invoke.mock.calls.filter(c=>c[0]==='lx_request')).toHaveLength(2)
  expect(invoke.mock.calls.filter(c=>c[0]==='music_fetch').map(c=>c[1].url)).toEqual(Array(2).fill(data.origin+'/take.wav'))
})
it('supports async initialization and form POST, rejects other origins and unapproved use',async()=>{
  const site='https://library.example.org'
  const js=network.replace('send(EVENT_NAMES.inited,',"request('/catalog',{method:'POST',form:{set:'test 1'}},(err,res,body)=>{if(body.ok)send(EVENT_NAMES.inited,")+'})'
  invoke.mockResolvedValue({statusCode:200,contentType:'application/json',text:'{"ok":true}'})
  expect(capabilities(await runLx(js,{mode:'init'},q=>requestLibrary(site,q)))).toHaveLength(1)
  expect(invoke).toHaveBeenCalledWith('lx_request',{site,query:expect.objectContaining({method:'POST',url:site+'/catalog',body:'set=test+1'})})
  await expect(requestLibrary(site,{url:'//different.example.org/test'})).rejects.toThrow(/站点/)
  await expect(runLx(js,{mode:'init'})).rejects.toThrow(/授权/)
  expect(invoke).toHaveBeenCalledTimes(1)
})
it('asks about an initialization origin before any network traffic and remembers only after approval',async()=>{
  const code=network.replace('send(EVENT_NAMES.inited,',"request('https://library.example.org/init',{},(err,res,body)=>{if(body.ok)send(EVENT_NAMES.inited,")+'})'
  invoke.mockImplementation(async name=>name==='music_source'?{name:'init.js',text:code}:{statusCode:200,text:'{"ok":true}'})
  vi.stubGlobal('confirm',vi.fn().mockReturnValueOnce(true).mockReturnValueOnce(false))
  await expect(addSource('')).rejects.toThrow(/取消联网/)
  expect(invoke.mock.calls.map(c=>c[0])).toEqual(['music_source'])
  expect(sources.value).toHaveLength(0)
  vi.stubGlobal('confirm',()=>true)
  expect((await addSource('')).lx.api).toBe('https://library.example.org')
  expect(invoke.mock.calls.at(-1)[0]).toBe('lx_request')
})
it('imports a real offline LX plugin, binds only on successful preview, plays and downloads by permission',async()=>{
  const files=[{name:'example.js',text:code},{name:'library.json',text:JSON.stringify(data)}]
  invoke.mockImplementation(async name=>{
    if(name==='music_source')return files.shift()
    if(name==='music_fetch')return {path:'test.wav',size:100}
    if(name==='sources')return [27]
  })
  const root=document.createElement('div')
  const onPlay=vi.fn()
  section.value='sources'
  const app=createApp(OnlineMusic,{likes:[],local:[],onPlay})
  app.mount(root)
  root.querySelector('.intro button').click()
  await vi.waitFor(()=>expect(root.textContent).toContain('脚本本身不含歌曲'))
  Array.from(root.querySelectorAll('button')).find(b=>b.textContent==='导入曲目清单').click()
  await vi.waitFor(()=>expect(root.querySelectorAll('.song')).toHaveLength(2))
  expect(invoke.mock.calls.some(c=>c[0]==='music_fetch')).toBe(false)
  root.querySelector('.song .track').click()
  expect((await prepare(onPlay.mock.calls[0][0])).id).toBe(27)
  expect(invoke).toHaveBeenCalledWith('music_fetch',expect.objectContaining({url:data.origin+'/01.wav',save:null}))
  enqueue(sources.value[0].songs)
  await vi.waitFor(()=>expect(tasks.value[0]?.status).toBe('已保存'))
  expect(tasks.value).toHaveLength(1)
  expect(invoke).toHaveBeenCalledWith('music_fetch',expect.objectContaining({url:data.origin+'/01.wav',save:'我 - 我的录音'}))
  await nextTick()
  app.unmount()
})
it('imports a bundled recording index and resolves the next recording without another file',async()=>{
  const text=code.replace(' * @version',' * @qing-catalog '+JSON.stringify(data)+'\n * @version')
  invoke.mockImplementation(async name=>name==='music_source'?{name:'studio.js',text}:undefined)
  const src=await addSource('')
  expect(src.songs).toHaveLength(2)
  expect(src.enabled).toBe(true)
  expect(invoke.mock.calls.map(c=>c[0])).toEqual(['music_source'])
  const second=src.songs[1]
  expect((await resolveAudio(second,second.variants[0])).url).toBe(data.origin+'/02.wav')
  expect(second.download).toBe(false)
})
it('suggests an existing approved library on import and plays without a second file picker',async()=>{
  const original=parseSource({name:'studio.json',text:JSON.stringify([{id:'21',title:'Rain',artist:'Studio',source:'wy',url:data.origin+'/21.flac'}])})
  saveSources([original])
  invoke.mockImplementation(async name=>name==='music_source'?{name:'studio.js',text:multi}:undefined)
  const root=document.createElement('div'),onPlay=vi.fn()
  section.value='sources'
  const app=createApp(OnlineMusic,{likes:[],local:[],onPlay})
  app.mount(root)
  try{
    root.querySelector('.intro button').click()
    await vi.waitFor(()=>expect(root.textContent).toContain('使用此曲库'))
    expect(root.querySelector('.configure button').disabled).toBe(false)
    root.querySelector('.configure').dispatchEvent(new Event('submit',{cancelable:true}))
    await vi.waitFor(()=>expect(root.querySelector('.lookup'),root.textContent.slice(0,230)).toBeTruthy())
    const input=root.querySelector('.lookup input')
    input.value='Rain';input.dispatchEvent(new Event('input'))
    root.querySelector('.lookup').dispatchEvent(new Event('submit',{cancelable:true}))
    await vi.waitFor(()=>expect(root.querySelector('.primaryHit')).toBeTruthy())
    root.querySelector('.primaryHit').click()
    expect(onPlay.mock.calls[0][0].path).toBe(sources.value[1].songs[0].key)
    expect(invoke.mock.calls.filter(c=>c[0]==='music_source')).toHaveLength(1)
    expect(root.querySelector('[title="下载歌曲"]')).toBeFalsy()
  }finally{app.unmount()}
})
it('binds a compatible catalog to a resolver and plays the matched ID without expanding permissions',async()=>{
  invoke.mockResolvedValueOnce({name:'demo.js',text:multi})
  const src=await addSource('')
  const original=parseSource({name:'studio.json',text:JSON.stringify([{id:'11',title:'Demo',artist:'Studio',source:'wy',url:data.origin+'/11.flac'}])})
  const bound=lxCatalog(src,JSON.stringify(compatibleLibrary(src,original)))
  saveSources([bound])
  const {song}=matchMusic({id:11,title:'Demo',artist:'Studio'},[],bound.songs)
  expect(song.variants.map(v=>v.quality)).toEqual(['flac'])
  expect(song.download).toBe(false)
  expect((await resolveAudio(song,song.variants[0])).url).toBe(data.origin+'/11.flac')
  original.songs[0].identity.source='tx'
  expect(compatibleLibrary(src,original)).toBeUndefined()
})
it('honors quality selection, cancels before transfer and blocks cross-site results',async()=>{
  invoke.mockResolvedValueOnce({name:'demo.js',text:multi})
  const src=await addSource('')
  const bound=lxCatalog(src,JSON.stringify({...data,source:'wy'}))
  saveSources([bound])
  const song=bound.songs[0]
  expect(song.variants.map(v=>v.quality)).toEqual(['128k','flac'])
  choices.value[song.key]=1
  expect((await resolveAudio(song,song.variants[1])).url).toBe(data.origin+'/01.flac')
  const p=prepare(onlineRow(song))
  cancelCache()
  await expect(p).rejects.toThrow(/取消/)
  expect(invoke.mock.calls.some(c=>c[0]==='music_fetch')).toBe(false)
  bound.lx.code=multi.replace("return '/'","return 'https://other.example.org/'")
  await expect(resolveAudio(song,song.variants[1])).rejects.toThrow(/同站/)
})
it('explains missing callbacks, disallows network and refuses empty capabilities',async()=>{
  await expect(runLx('lx.request("https://example.org")',{mode:'init'})).rejects.toThrow(/lx.request/)
  await expect(runLx('void 0',{mode:'init'})).rejects.toThrow(/inited/)
  expect(()=>capabilities('{"sources":{}}')).toThrow(/musicUrl/)
  await expect(runLx(code.replace("return '/'","return new Promise(()=>{}); '/'"),{mode:'resolve',request:{source:'local',action:'musicUrl'}})).rejects.toThrow(/未完成/)
})
