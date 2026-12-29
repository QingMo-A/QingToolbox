import {createApp,nextTick} from 'vue'
import {createSession} from '../pluginRuntime'
import {directoryTracks,searchTracks} from '../musicSearch'
import code from '../library.search.example.js?raw'
import {saveSources,sources,section,filter,selected,prepare,catalog,bindLibrary,addSource} from '../online'
import OnlineMusic from '../OnlineMusic.vue'
const {invoke}=vi.hoisted(()=>({invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({invoke}))
const site='https://studio.example.org'
const listing='<html><a href="../">Parent</a><a href="Alice%20-%20Rain.wav">First</a><a href="/recordings/Moon.mp3">Next</a><a href="Alice%20-%20Rain.wav">dup</a><a href="https://other.example.org/song.wav">cross</a><a href="%2Funsafe.wav">bad</a><a href="cover.png">cover</a></html>'
beforeEach(()=>{
  saveSources([]);section.value='sources';filter.value=selected.value=''
  invoke.mockReset()
  vi.stubGlobal('confirm',()=>true)
})
afterEach(()=>{saveSources([]);vi.unstubAllGlobals()})
it('connects a directory without JSON, confines files, and binds a compatible resolver',async()=>{
  const url=site+'/recordings/'
  expect(directoryTracks(listing,url).map(t=>t.title)).toEqual(['Rain','Moon'])
  expect(()=>directoryTracks('<html>Sign in</html>',url)).toThrow(/目录/)
  invoke.mockResolvedValue({name:url,text:listing})
  const source=await addSource(url)
  expect(source.songs[0]).toMatchObject({title:'Rain',artist:'Alice',download:true})
  const bound=bindLibrary({...source,lx:{sources:[{source:'local',qualities:[]}]}},listing,url,'local')
  expect(bound.songs[1].lx.id).toBe('Moon')
  expect(bound.songs[1].download).toBe(false)
  expect(searchTracks([{title:'rainbow'},{title:'ＲＡＩＮ'}],'rain')[0].title).toBe('ＲＡＩＮ')
})
it('keeps script state between requests and resets the per-request budget',async()=>{
  const fixture=code.replace('let index','let index, counter=0').replace('return {items:found','return {counter:++counter,items:found')
  const session=await createSession(fixture,async()=>({statusCode:200,contentType:'text/html',text:listing}))
  try{
    for(let n=1;n<=8;n++){
      const text=await session.run({mode:'search',request:{action:'search',source:'local',info:{keyword:'rain',page:1,limit:40}}})
      expect(JSON.parse(text).counter).toBe(n)
    }
  }finally{session.dispose()}
})
it('connects, searches on submit, ignores stale results, and preserves the first playable row',async()=>{
  let sessions=0
  vi.stubGlobal('Worker',class{
    terminate(){this.vm?.dispose()}
    async postMessage({code,lx,reply,failure}){
      if(reply)return this.resolve(reply)
      if(failure)return this.reject(Error(failure))
      if(!this.vm){
        sessions++
        this.vm=await createSession(code,query=>new Promise((res,rej)=>{
          this.resolve=res;this.reject=rej;this.onmessage({data:{query}})
        }))
      }
      try{this.onmessage({data:{text:await this.vm.run(lx)}})}
      catch(e){this.onmessage({data:{error:e.message}})}
    }
  })
  let release
  let requests=0
  invoke.mockImplementation(async (name,args)=>{
    if(name==='music_source')return {name:'search.js',text:code}
    if(name==='lx_request'){
      if(args.site!==site)throw Error('公开录音离线')
      if(++requests===2)await new Promise(r=>{release=r})
      return {statusCode:200,contentType:'text/html',text:listing}
    }
    if(name==='music_fetch')return {path:'sample.wav',size:44}
    if(name==='sources')return [42]
  })
  const root=document.createElement('div')
  const onPlay=vi.fn(),onLike=vi.fn()
  const app=createApp(OnlineMusic,{likes:[],local:[],onPlay,onLike})
  app.mount(root)
  try{
    const submit=selector=>root.querySelector(selector).dispatchEvent(new Event('submit',{cancelable:true}))
    root.querySelector('.intro button').click()
    await vi.waitFor(()=>expect(root.querySelector('.configure')).toBeTruthy())
    const input=root.querySelector('.configure input')
    input.value=site;input.dispatchEvent(new Event('input'))
    const include=root.querySelector('.include-search input')
    expect(include.checked).toBe(false)
    include.checked=true;include.dispatchEvent(new Event('change'))
    submit('.configure')
    await nextTick()
    expect(section.value).toBe('discover')
    const word=value=>{
      const field=root.querySelector('.lookup input')
      field.value=value;field.dispatchEvent(new Event('input'))
    }
    word('rain');await nextTick()
    expect(requests).toBe(0)
    submit('.lookup')
    await vi.waitFor(()=>expect(root.querySelector('.primaryHit')?.textContent).toContain('Rain'))
    root.querySelector('[title="收藏歌曲"]').click()
    root.querySelector('.primaryHit').click()
    const first=onPlay.mock.calls[0][0]
    expect(first.path).toBe(onLike.mock.calls[0][0].path)
    word('moon');submit('.lookup')
    await vi.waitFor(()=>expect(release).toBeTypeOf('function'))
    word('alice');release();submit('.lookup')
    await vi.waitFor(()=>expect(requests).toBe(3))
    await vi.waitFor(()=>expect(root.querySelector('.primaryHit')?.textContent).toContain('Rain'))
    expect(catalog.value.size).toBe(1)
    expect((await prepare(first)).id).toBe(42)
    expect(invoke).toHaveBeenCalledWith('music_fetch',expect.objectContaining({url:site+'/recordings/Alice%20-%20Rain.wav'}))
    expect(sessions).toBe(2)
    expect(sources.value[0].songs[0].download).toBe(false)
    word('moon')
    root.querySelector('.pick button').click()
    await vi.waitFor(()=>expect(root.querySelector('.primaryHit')?.textContent,root.textContent.slice(0,300)).toContain('Moon'))
    expect(root.textContent).toContain('公开录音离线')
    expect(requests).toBe(4)
    expect(catalog.value.size).toBe(2)
    const extra=['Wind','Wind Two'].map(t=>'<a href="Studio%20-%20'+encodeURIComponent(t)+'.wav">clip</a>').join('')
    let queries=0
    invoke.mockImplementation(async(name,args)=>{
      if(name==='lx_request'){
        if(args.site===site){
          queries++
          return {statusCode:200,text:extra}
        }
        const songs=['Wind','Wind Two'].map((name,i)=>({name,id:i+30,artists:[{name:'Studio'}]}))
        return {statusCode:200,text:JSON.stringify({code:200,result:{songs,songCount:2}})}
      }
      if(name==='music_fetch')return {path:args.url,size:44}
      if(name==='sources')return [43]
    })
    word('wind')
    root.querySelectorAll('.pick button')[1].click()
    await vi.waitFor(()=>expect(root.querySelectorAll('.out')).toHaveLength(2))
    expect(queries).toBe(0)
    sources.value[0].matchDirectory=true
    submit('.lookup')
    await vi.waitFor(()=>expect(root.querySelectorAll('.playOne')).toHaveLength(2))
    expect(queries).toBe(1)
    root.querySelector('[title="收藏歌曲"]').click()
    root.querySelector('.primaryHit').click()
    const [chosen,queue]=onPlay.mock.calls.at(-1)
    expect(chosen.path).toBe(onLike.mock.calls.at(-1)[0].path)
    expect(queue.map(s=>s.title)).toEqual(['Wind','Wind Two'])
    for(const song of queue)await prepare(song)
    expect(invoke.mock.calls.filter(([n])=>n==='music_fetch').slice(-2).map(([,a])=>a.url))
      .toEqual([site+'/recordings/Studio%20-%20Wind.wav',site+'/recordings/Studio%20-%20Wind%20Two.wav'])
    expect(invoke.mock.calls.some(([n])=>n==='music_page')).toBe(false)
  }finally{app.unmount()}
})
