import {createSession,generateTracks} from './pluginRuntime'
import type {Answer,Query} from './lx'
let deliver:((value:Answer)=>void)|undefined,fail:((e:Error)=>void)|undefined
function queryHost(query:Query){
  return new Promise<Answer>((resolve,reject)=>{
    deliver=resolve
    fail=reject
    self.postMessage({query})
  })
}
let session:Awaited<ReturnType<typeof createSession>>|undefined
self.onmessage=async({data})=>{
  if(data.reply||data.failure){
    if(data.reply)deliver?.(data.reply)
    else fail?.(Error(data.failure))
    deliver=fail=undefined
    return
  }
  try{
    if(!data.lx)return self.postMessage({text:await generateTracks(data.code)})
    session??=await createSession(data.code,data.connected?queryHost:undefined)
    self.postMessage({text:await session.run(data.lx)})
  }
  catch(e){self.postMessage({error:e instanceof Error?e.message:'无法生成曲单',updateRequired:e instanceof Error&&e.name==='LxUpdateRequired'})}
}
