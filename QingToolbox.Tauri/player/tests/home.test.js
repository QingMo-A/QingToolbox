import {createApp,nextTick} from 'vue'
const {invoke,events,win}=vi.hoisted(()=>{
  const events={}
  return {invoke:vi.fn(),events,win:{
    listen:async(name,fn)=>{events[name]=fn;return ()=>delete events[name]},
    setTitle:vi.fn(),setTheme:async()=>{}
  }}
})
vi.mock('@tauri-apps/api/core',()=>({invoke,convertFileSrc:id=>'http://qingmedia.localhost/'+id}))
vi.mock('@tauri-apps/api/window',()=>({getCurrentWindow:()=>win}))

it('keeps personal thumbnails, names and library reads off the landing page',async()=>{
  vi.stubGlobal('ResizeObserver',class{observe(){} unobserve(){} disconnect(){}})
  const item={path:'D:\\Personal\\Private.jpg',title:'Private',ext:'jpg',kind:'image',size:100}
  for(const key of ['recent','favorites'])localStorage.setItem(key,JSON.stringify([item.path]))
  localStorage.setItem('folders',JSON.stringify(['D:\\Personal']))
  const root=document.createElement('div')
  document.body.append(root)
  let picked=false
  const safe=()=>{
    expect(root.querySelector('.home')).not.toBeNull()
    expect(root.innerHTML).not.toMatch(/Private|Personal|qingmedia|thumb-/)
    expect(root.querySelector('nav b')).toBeNull()
  }
  invoke.mockImplementation(async(name,p)=>{
    if(name==='resolve')return p.paths===null?[]:[item]
    if(name==='pick'){picked=true;return [item.path]}
    if(name==='library')return {roots:p.roots||[],items:[item]}
    if(name==='sources')return [0,0]
    if(name==='reveal_home')safe()
  })
  const {default:Player}=await import('../Player.vue')
  const app=createApp(Player)
  app.mount(root)
  const flush=async()=>{await new Promise(r=>setTimeout(r,10));await nextTick()}
  await flush()
  window.dispatchEvent(new Event('focus'))
  safe()
  expect(invoke.mock.calls.filter(([cmd])=>['library','sources'].includes(cmd))).toHaveLength(0)
  expect(invoke.mock.calls.filter(([cmd])=>cmd==='resolve')).toEqual([['resolve',{paths:null}]])
  root.querySelector('.home .launch').click()
  await flush()
  expect(picked).toBe(true)
  expect(root.querySelector('.photo img')).not.toBeNull()
  window.dispatchEvent(new KeyboardEvent('keydown',{key:'Home',ctrlKey:true}))
  await flush()
  safe()
  expect(win.setTitle).toHaveBeenLastCalledWith('青影 · Qing Player')
  root.querySelectorAll('.shelf button')[1].click()
  await flush()
  expect(root.querySelector('.entry').title).toContain('Private')
  await events['go-home']()
  await flush()
  expect(invoke).toHaveBeenCalledWith('reveal_home')
  safe()
  expect(JSON.parse(localStorage.getItem('recent'))).toContain(item.path)
  expect(JSON.parse(localStorage.getItem('favorites'))).toContain(item.path)
  app.unmount()
  root.remove()
})
