import { describe, it, expect, vi, afterEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import { createPinia } from 'pinia'
import AppsPage from './AppsPage.vue'

const invoke = vi.hoisted(()=>vi.fn())
vi.mock('@tauri-apps/api/core',()=>({invoke}))
vi.mock('@tauri-apps/api/event',()=>({listen:async()=>()=>{}}))
const release={version:'0.1.1',size:42000000,sha256:'abc'}
const installed={installed:'0.1.1',registered:true,present:true,update:false,cached:true,busy:false,release}
const missing={...installed,installed:null,registered:false,present:false}
let dispose:()=>void
async function page(status:typeof installed|typeof missing){
  invoke.mockResolvedValue(status)
  const w=mount(AppsPage,{global:{plugins:[createPinia()],stubs:{teleport:true}}})
  dispose=()=>w.unmount()
  await flushPromises()
  return w
}
afterEach(()=>{dispose();invoke.mockReset()})
describe('companion applications',()=>{
  it('uses an explicit confirmation and pins the selected installer',async()=>{
    const w=await page(missing)
    expect(w.text()).toContain('Install from cache')
    expect(invoke).toHaveBeenCalledTimes(1)
    await w.get('article footer button').trigger('click')
    expect(invoke).toHaveBeenCalledTimes(1)
    invoke.mockResolvedValue(installed)
    await w.get('[role=dialog] .is-primary').trigger('click')
    await flushPromises()
    expect(invoke).toHaveBeenCalledWith('companion_action',{action:'install',expected:release.sha256})
    expect(w.text()).toContain('Open')
  })
  it('keeps local launch usable when the remote feed is down',async()=>{
    const w=await page(installed)
    invoke.mockRejectedValueOnce('offline')
    await w.get('header button').trigger('click')
    await flushPromises()
    expect(w.text()).toContain('unavailable')
    await w.get('article .is-primary').trigger('click')
    expect(invoke).toHaveBeenCalledWith('qing_player',{launch:true})
  })
  it('offers updates without removing the open button, and allows cancelling removal',async()=>{
    const w=await page({...installed,installed:'0.1.0',update:true})
    expect(w.text()).toContain('Update available')
    expect(w.text()).toContain('Open')
    await w.get('.remove').trigger('click')
    expect(w.get('[role=dialog]').text()).toContain('history')
    await w.get('[role=dialog] .q-modal-actions button').trigger('click')
    expect(invoke).toHaveBeenCalledTimes(1)
  })
})
