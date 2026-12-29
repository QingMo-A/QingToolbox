// Run from player: ../../QingToolbox.WebUI/node_modules/.bin/vitest run --environment jsdom --globals
import { createApp, nextTick } from 'vue'

const invoke = vi.hoisted(()=>vi.fn())
vi.mock('@tauri-apps/api/core',()=>({invoke,convertFileSrc:id=>'http://qingmedia.localhost/'+id}))
vi.mock('@tauri-apps/api/window',()=>({getCurrentWindow:()=>({listen:vi.fn(()=>()=>{}),setTitle:vi.fn(),setTheme:async()=>{}})}))

it('keeps directories distinct and changes queue layout without changing selection',async()=>{
  const media = Object.assign(new EventTarget(),{matches:true})
  vi.stubGlobal('matchMedia',()=>media)
  vi.stubGlobal('ResizeObserver',class {observe(){} unobserve(){} disconnect(){}})
  vi.stubGlobal('IntersectionObserver',class {
    constructor(cb){this.cb=cb}
    observe(target){this.cb([{target,isIntersecting:true}])}
    disconnect(){}
  })
  HTMLElement.prototype.scrollTo=vi.fn()
  HTMLElement.prototype.scrollIntoView=vi.fn()
  const dirs=['D:\\Movies','E:\\Movies']
  invoke.mockImplementation(async(name,p)=>{
    if(name==='pick')return [...dirs,dirs[0].toLowerCase()]
    if(name==='library')return {roots:p.roots||[],items:p.workshop?[]:p.roots.map(dir=>({
      title:'Test',path:dir+'\\Test.mp4',kind:'video',ext:'mp4',modified:1,size:1024
    }))}
    if(name==='resolve')return []
    if(name==='sources')return p.paths.map((_,i)=>i)
    if(name==='status')return {loaded:false}
  })
  const {default:Player}=await import('../Player.vue')
  const root=document.createElement('div')
  document.body.append(root)
  const app=createApp(Player)
  app.mount(root)
  const wait=async()=>{await new Promise(resolve=>setTimeout(resolve,10));await nextTick()}
  await wait()
  const click=async(selector)=>{root.querySelector(selector).click();await wait()}
  await click('nav [title="本地媒体"]')
  await click('.folder-picker+button')
  const picker=root.querySelector('.folder-picker')
  expect(picker.options.length).toBe(3)
  expect(root.querySelectorAll('.card')).toHaveLength(2)
  picker.value=dirs[1]
  picker.dispatchEvent(new Event('change'))
  await wait()
  expect(root.querySelectorAll('.card')).toHaveLength(1)
  expect(root.querySelector('.entry').title).toContain(dirs[1])
  await click('nav [title="偏好设置"]')
  await click('.side-picker button:first-child')
  expect(localStorage.getItem('queueSide')).toBe('"left"')
  await click('nav [title="本地媒体"]')
  await click('.entry')
  await click('button[title="播放队列"]')
  expect(root.querySelector('.queue.left.cardsMode .track[aria-current=true] img').src).toContain('thumb-2')
  expect(root.querySelector('.track .title').textContent).toBe('Test.mp4')
  expect(root.querySelectorAll('.track')).toHaveLength(1)
  media.matches=false
  media.dispatchEvent(new Event('change'))
  await wait()
  expect(root.querySelector('.track img')).toBeNull()
  expect(root.querySelector('.queue.left .track[aria-current=true]')).not.toBeNull()
  await click('button[title="返回媒体库"]')
  await click('nav [title="偏好设置"]')
  await click('.side-picker button:last-child')
  await click('nav [title="本地媒体"]')
  await click('.entry')
  await click('button[title="播放队列"]')
  expect(root.querySelector('.queue.left')).toBeNull()
  expect(localStorage.getItem('queueSide')).toBe('"right"')
  await click('button[title="返回媒体库"]')
  app.unmount()
  root.remove()
})
