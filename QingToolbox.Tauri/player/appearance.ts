import { ref, watch } from 'vue'
import { invoke, convertFileSrc } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'

type Style = {themeMode:string,appearancePresetId:string,fontSource:string,fontFamilyName:string|null,fontId:string}
export const followTheme = ref(localStorage.getItem('followTheme')==='true')
export const followFont = ref(localStorage.getItem('followFont')==='true')
const accent:Record<string,string> = {'neon-circuit':'#e3c16f',greenline:'#1d5b73','aurora-flow':'#00f0ff','qing-nova':'#111111'}
const root=document.documentElement
let generation=0,loadedFont='',theme=''
async function sync(){
  const current=++generation
  const style=followTheme.value||followFont.value ? await invoke<Style|null>('toolbox_style').catch(()=>null) : null
  if(current!==generation)return
  const linked=style&&followTheme.value
  const light=linked&&style.themeMode==='light'
  const mode=light?'light':'dark'
  if(theme!==mode){
    theme=mode
    root.dataset.mode=mode
    void getCurrentWindow().setTheme(mode).catch(()=>{})
  }
  const color=linked?accent[style.appearancePresetId]||(light?'#2563eb':'#79a8ff'):'#8bedd3'
  root.style.setProperty('--tint',color)
  root.style.setProperty('--a','color-mix(in srgb,var(--tint),'+(light?'black 23%':'white 38%')+')')
  if(!linked)root.style.removeProperty('--a')
  if(!style||!followFont.value){
    root.style.removeProperty('font-family')
  }else if(style.fontSource==='imported'&&/^imported:[a-f0-9]{64}$/.test(style.fontId)){
    const id=style.fontId.slice(9)
    if(loadedFont!==id){
      try{
        const face=await new FontFace('Qing-'+id,'url("'+convertFileSrc(id,'qingfont')+'")').load()
        if(current!==generation)return
        document.fonts.add(face)
        loadedFont=id
      }catch{if(current===generation)root.style.removeProperty('font-family');return}
    }
    root.style.fontFamily='Qing-'+id+', "Microsoft YaHei UI",sans-serif'
  }else if(style.fontSource==='system'&&style.fontFamilyName){
    root.style.fontFamily=JSON.stringify(style.fontFamilyName)+',sans-serif'
  }else root.style.removeProperty('font-family')
}
watch([followTheme,followFont],()=>{
  localStorage.setItem('followTheme',String(followTheme.value))
  localStorage.setItem('followFont',String(followFont.value))
  void sync()
})
window.addEventListener('focus',sync)
void sync()
