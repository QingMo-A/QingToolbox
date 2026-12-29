import {createApp,nextTick} from 'vue'
import OnlineMusic from '../OnlineMusic.vue'
import {discovery,findRecordings,matchMusic,preferred,preferRecording} from '../discovery'
import {saveSources,sources,section,filter,selected,prepare,tasks} from '../online'
const {invoke}=vi.hoisted(()=>({invoke:vi.fn()}))
vi.mock('@tauri-apps/api/core',()=>({invoke}))

const recording=(id,license='Public domain',url='https://upload.wikimedia.org/wikipedia/commons/1/12/Example'+id+'.oga')=>({
  pageid:id,title:'File:Example '+id+'.oga',index:id,imageinfo:[{url,mime:'application/ogg',
    extmetadata:{LicenseShortName:{value:license},Copyrighted:{value:'False'}}}]
})
const json=value=>({statusCode:200,text:JSON.stringify(value)})
const listing=(title='Sample')=>json({code:200,result:{songCount:1,songs:[{name:title,id:10,artists:[{name:'Artist'}],album:{name:'Demo'},duration:191000}]}})
let root,app,play,like
const local={title:'Sample-Artist-3456789',path:'local.wav',kind:'audio',ext:'wav'}
beforeEach(()=>{
  discovery.value={word:'',provider:'wy',items:[],recordings:[],submitted:'',next:0}
  saveSources([]);tasks.value=[];section.value='tracks';selected.value=filter.value=''
  invoke.mockReset()
  root=document.createElement('div')
  play=vi.fn();like=vi.fn()
  app=createApp(OnlineMusic,{likes:[],local:[local],onPlay:play,onLike:like})
  app.mount(root)
})
afterEach(()=>{app.unmount();saveSources([])})
const submit=selector=>root.querySelector(selector).dispatchEvent(new Event('submit',{cancelable:true}))
const button=label=>Array.from(root.querySelectorAll('button')).find(el=>el.textContent===label)
it('rejects unsupported licenses and off-host files, maps OGA, and passes the continuation offset',async()=>{
  invoke.mockResolvedValue(json({query:{pages:[recording(1),recording(1),recording(2,'CC BY'),
    recording(3,'CC0','https://wrong.example.org/a.ogg'),recording(4,'CC0')]},continue:{gsroffset:80}}))
  const result=await findRecordings('Chopin & piano',40)
  expect(result.next).toBe(80)
  expect(result.songs.map(s=>s.title)).toEqual(['Example 1','Example 4'])
  expect(result.songs[0].variants[0].ext).toBe('ogg')
  expect(invoke.mock.calls.at(-1)[1].query.url).toContain('gsroffset=40')
})
it('distinguishes a busy catalog from an empty search result',async()=>{
  invoke.mockResolvedValue(json({error:{code:'cirrussearch-too-busy-error'}}))
  discovery.value.provider='playable'
  button('搜歌').click();await nextTick()
  discovery.value.word='Chopin'
  submit('.lookup')
  await vi.waitFor(()=>expect(root.textContent).toContain('公开录音服务繁忙'))
  expect(root.textContent).not.toContain('未找到可直接播放的音频')
  expect(button('重试')).toBeTruthy()
})
it('matches the exact artist or a bound platform ID, never just a familiar title',()=>{
  const meta={title:'Sample',artist:'Artist',id:10}
  expect(matchMusic(meta,[local],[]).row).toBe(local)
  expect(matchMusic({...meta,artist:'Other'},[local],[]).row).toBeUndefined()
  const song={title:'different',artist:'other',lx:{source:'wy',id:'10'}}
  expect(matchMusic(meta,[],[song]).song).toBe(song)
  const direct={...song,lx:undefined,identity:song.lx}
  expect(matchMusic(meta,[],[direct]).song).toBe(direct)
  expect(matchMusic(meta,[],[{...direct,identity:{source:'tx',id:'10'}}]).song).toBeUndefined()
})
it('plays personal direct links without sending them to a search provider or the browser',async()=>{
  discovery.value.provider='playable'
  button('搜歌').click();await nextTick()
  discovery.value.word='https://audio.example.org/mine.wav'
  await nextTick()
  expect(root.querySelector('.lookup button').textContent).toBe('播放')
  submit('.lookup');await nextTick()
  expect(play).toHaveBeenCalledWith(expect.objectContaining({online:true,title:'mine'}),[expect.objectContaining({title:'mine'})])
  expect(invoke.mock.calls.some(c=>['music_page','lx_request'].includes(c[0]))).toBe(false)
  expect(localStorage['music:queries']||'').not.toContain('audio.example.org')
})
it('shows local matches before the network replies and keeps them playable offline',async()=>{
  let fail
  invoke.mockImplementation(()=>new Promise((_,reject)=>{fail=reject}))
  discovery.value.provider='playable'
  button('搜歌').click();await nextTick()
  discovery.value.word='Sample'
  submit('.lookup');await nextTick()
  expect(root.querySelector('.summary').textContent).toContain('1 首可播放')
  root.querySelector('.primaryHit').click()
  expect(play).toHaveBeenCalledWith(local,[local])
  fail(Error('offline'))
  await vi.waitFor(()=>expect(root.textContent).toContain('仍可播放本地'))
  root.querySelector('.primaryHit').click()
  expect(play).toHaveBeenCalledTimes(2)
  expect(invoke.mock.calls.some(c=>c[0]==='music_page')).toBe(false)
})
it('ignores stale replies; only an explicit official-site click launches the browser',async()=>{
  let release
  invoke.mockImplementation(async(name,{query})=>{
    if(name==='lx_request')return query.url.includes('first')?new Promise(done=>{release=done}):listing()
  })
  filter.value='first';await nextTick()
  expect(invoke.mock.calls.some(c=>c[0]==='lx_request')).toBe(false)
  submit('.search');await nextTick()
  const input=root.querySelector('.lookup input')
  input.value='Sample';input.dispatchEvent(new Event('input'));await nextTick()
  submit('.lookup')
  await vi.waitFor(()=>expect(root.querySelector('.hit')?.textContent).toContain('Sample'))
  release(listing('obsolete'));await nextTick()
  root.querySelector('.primaryHit').click()
  expect(play).toHaveBeenCalledWith(local,[local])
  expect(root.textContent).not.toContain('obsolete')
  invoke.mockResolvedValue(listing('Unmatched'))
  submit('.lookup')
  await vi.waitFor(()=>expect(root.querySelector('.out')).toBeTruthy())
  const dialog=root.querySelector('dialog')
  dialog.showModal=vi.fn();dialog.close=vi.fn()
  root.querySelector('.primaryHit').click();await nextTick()
  expect(dialog.showModal).toHaveBeenCalled()
  expect(dialog.textContent).toContain('选择录音并播放')
  const filterBox=dialog.querySelector('input')
  filterBox.value='';filterBox.dispatchEvent(new Event('input'));await nextTick()
  dialog.querySelector('.options button').click();await nextTick()
  expect(play).toHaveBeenCalledTimes(2)
  expect(play).toHaveBeenLastCalledWith(local,[local])
  expect(invoke.mock.calls.some(c=>c[0]==='music_page')).toBe(false)
  preferRecording(10);await nextTick()
  root.querySelector('.out').click()
  expect(invoke).toHaveBeenCalledWith('music_page',{id:10})
  root.querySelector('[title="收藏歌曲页"]').click()
  button('收藏').click()
  await nextTick()
  expect(root.textContent).toContain('Unmatched')
  expect(button('全部播放')).toBeUndefined()
  root.querySelector('[title="取消收藏歌曲页"]').click()
  await nextTick()
  expect(JSON.parse(localStorage['music:bookmarks'])).toEqual([])
  expect(invoke.mock.calls.some(c=>c[0]==='music_fetch')).toBe(false)
})
it('remembers a selected recording, resolves only enabled sources and restores auto matching',async()=>{
  const song={key:'qing:test:11',title:'Sample live',artist:'Artist',variants:[{quality:'WAV',ext:'wav',url:'https://example.org/sample.wav'}]}
  saveSources([{id:'test',name:'我的录音',enabled:true,songs:[song]}])
  invoke.mockResolvedValue(listing())
  button('搜歌').click();await nextTick()
  const dialog=root.querySelector('dialog')
  dialog.showModal=vi.fn();dialog.close=vi.fn()
  discovery.value.word='Sample'
  submit('.lookup')
  await vi.waitFor(()=>expect(root.querySelector('.binding')).toBeTruthy())
  root.querySelector('.binding').click();await nextTick()
  const option=Array.from(root.querySelectorAll('dialog .options button')).find(b=>b.textContent.includes('Sample live'))
  option.click();await nextTick()
  expect(JSON.parse(localStorage['music:preferred'])['10']).toBe(song.key)
  root.querySelector('.primaryHit').click()
  expect(play.mock.calls[0][0].path).toBe(song.key)
  saveSources([]);await nextTick()
  root.querySelector('.primaryHit').click()
  expect(play.mock.calls[1][0].path).toBe(local.path)
  preferRecording(10)
  expect(preferred.value[10]).toBeUndefined()
})
it('paginates public recordings without duplicates and supports favorites, playback queue and save',async()=>{
  invoke.mockImplementation(async(name,args)=>{
    if(name==='lx_request')return args.query.url.includes('gsroffset=40')?json({query:{pages:[recording(1),recording(2)]}}):
      json({query:{pages:[recording(1)]},continue:{gsroffset:40}})
    if(name==='music_fetch')return {path:'sample.ogg',size:100}
    if(name==='sources')return [7]
  })
  button('搜歌').click();await nextTick()
  button('公开录音').click();await nextTick()
  button('Chopin').click()
  await vi.waitFor(()=>expect(button('加载更多')).toBeTruthy())
  button('加载更多').click()
  await vi.waitFor(()=>expect(root.querySelectorAll('.hit')).toHaveLength(2))
  expect(sources.value).toHaveLength(0)
  root.querySelector('[title="收藏歌曲"]').click()
  expect(sources.value[0].songs).toHaveLength(1)
  root.querySelector('.primaryHit').click()
  const [first,items]=play.mock.calls[0]
  expect(items).toHaveLength(2)
  expect(first.path).toBe(like.mock.calls[0][0].path)
  expect((await prepare(first)).id).toBe(7)
  root.querySelector('[title="下载歌曲"]').click()
  await vi.waitFor(()=>expect(tasks.value[0]?.status).toBe('已保存'))
})
