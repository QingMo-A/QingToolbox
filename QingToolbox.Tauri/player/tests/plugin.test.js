import {generateTracks} from '../pluginRuntime'
import {parseSource,addLink,sources,isAudioLink} from '../online'
it('runs the offline plugin without host objects and confines tracks to the approved origin',async()=>{
  const text=await generateTracks("function getTracks(){return ['01','02'].map(id=>({url:id+'.wav',title:typeof fetch+' '+typeof window+' '+typeof require,download:true}))}")
  const parsed=parseSource({name:'library.json',text},'https://music.example.org/')
  expect(parsed.songs).toHaveLength(2)
  expect(parsed.songs[0]).toMatchObject({download:true,title:'undefined undefined undefined',variants:[{url:'https://music.example.org/01.wav'}]})
  const other=await generateTracks("function getTracks(){return [{url:'https://another.example.org/03.wav'}]}")
  expect(()=>parseSource({name:'tracks.json',text:other},'https://music.example.org/')).toThrow(/同站/)
})
it('interrupts runaway JS and refuses non-track results',async()=>{
  await expect(generateTracks('function getTracks(){while(true){}}')).rejects.toThrow(/超时/)
  await expect(generateTracks('function getTracks(){return 42}')).rejects.toThrow(/列表/)
})
it('deduplicates personal links and rejects unsupported protocols before saving',()=>{
  const link='https://audio.example.org/%E6%B5%8B%E8%AF%95.FLAC?edition=1'
  expect(isAudioLink(link)).toBe(true)
  expect(addLink(link)).toMatchObject({title:'测试',download:true})
  expect(addLink(link).key).toBe(sources.value[0].songs[0].key)
  expect(()=>addLink('file:///test.wav')).toThrow()
  expect(()=>addLink('https://audio.example.org/page.html')).toThrow()
  expect(sources.value[0].songs).toHaveLength(1)
})
