import {invoke} from '@tauri-apps/api/core'
// A plugin has no direct access to the network, session cookies or Tauri.
export type LxSource={source:string,qualities:string[],search?:boolean}
export type LxPlugin={code:string,sources:LxSource[],api?:string,updateNotice?:string,updateUrl?:string}
export class LxUpdateRequired extends Error {}
export type LxTrack={source:string,id:string,site:string}
export type LxRequest={source:string,action:'musicUrl',info:{type:string|null,musicInfo:{
  name:string,singer:string,albumName:string,songmid:string,songId:string,id:string,source:string
}}}
export const supportedQualities=['128k','320k','flac','flac24bit']
export function capabilities(text:string):LxSource[]{
  const data=JSON.parse(text)
  const result:LxSource[]=[]
  for(const source of ['local','kw','kg','tx','wy','mg']){
    const entry=data?.sources?.[source]
    if(!entry||entry.type!=='music'||!Array.isArray(entry.actions)||!entry.actions.includes('musicUrl'))continue
    const qualities=source==='local'?[]:supportedQualities.filter(q=>Array.isArray(entry.qualitys)&&entry.qualitys.includes(q))
    if(source==='local'||qualities.length)result.push({source,qualities,...(entry.actions.includes('search')?{search:true}:{})})
  }
  if(!result.length)throw Error('脚本没有声明可用的 musicUrl 音源和音质')
  return result
}
export type LxJob={mode:'init'}|{mode:'resolve',request:LxRequest}|{mode:'search',request:{source:string,action:'search',info:{keyword:string,page:number,limit:number}}}
export type Query={url:string,options?:{method?:string,body?:unknown,form?:Record<string,string>,headers?:Record<string,string>,timeout?:number,formData?:unknown}}
export type Answer={statusCode:number,contentType:string,text:string}
export async function requestLibrary(site:string,{url,options={}}:Query){
  const dest=new URL(url,site+'/')
  if(dest.origin!==site||dest.username||dest.password||dest.hash||dest.href.length>4096)throw Error('lx.request 只能连接已授权的解析站点')
  const method=String(options.method||'GET').toUpperCase()
  if(!['GET','POST'].includes(method)||options.formData)throw Error('解析仅支持 GET、POST 和普通表单')
  const headers=Object.entries(options.headers||{})
  const type=headers.find(([name])=>name.toLowerCase()==='content-type')?.[1]
  const content=options.form?'application/x-www-form-urlencoded':String(type||'application/json').split(';')[0].trim().toLowerCase()
  const body=options.form?new URLSearchParams(options.form).toString():typeof options.body==='string'?options.body:JSON.stringify(options.body)
  if((method==='GET'&&body!==undefined)||(body?.length||0)>32768)throw Error('解析请求正文不符合要求')
  const timeout=Math.trunc(Math.max(250,Math.min(10000,Number(options.timeout)||8000)))
  return invoke<Answer>('lx_request',{site,query:{url:dest.href,method,content,body,timeout}})
}
type Session={code:string,site?:string,updateUrl?:string,worker?:Worker,tail:Promise<void>,idle?:ReturnType<typeof setTimeout>,abort?:()=>void}
const sessions=new Map<string,Session>()
export function closeSession(id:string){
  const s=sessions.get(id)
  if(!s)return
  sessions.delete(id)
  clearTimeout(s.idle)
  s.abort?.()
  s.worker?.terminate()
}
export async function callPlugin(id:string,plugin:LxPlugin,lx:LxJob){
  let s=sessions.get(id)
  if(s&&(s.code!==plugin.code||s.site!==plugin.api||s.updateUrl!==plugin.updateUrl)){closeSession(id);s=undefined}
  if(!s){
    s={code:plugin.code,site:plugin.api,updateUrl:plugin.updateUrl,tail:Promise.resolve()}
    sessions.set(id,s)
  }
  const current=s
  clearTimeout(current.idle)
  const task=current.tail.then(()=>{
    if(sessions.get(id)!==current)throw Error('音源已更改')
    return pluginWorker(current.code,lx,current.site,undefined,current)
  })
  const tail=task.then(()=>{},()=>{})
  current.tail=tail
  try{return await task}finally{
    if(sessions.get(id)===current&&current.tail===tail)current.idle=setTimeout(()=>closeSession(id),180000)
  }
}
export function pluginWorker(code:string,lx?:LxJob,site?:string,authorize?:(origin:string,updateUrl?:string)=>boolean,session?:Session):Promise<string>{
  if(code.length>262144)throw Error('插件超过 256 Ki 字符限制')
  const header=code.trim().match(/^\/\*\*([\s\S]*?)\*\//)?.[1]
  const declared=header?.match(/^\s*\*?\s*@update_url[ \t]+(\S+)/m)?.[1]
  let approvedUpdate=session?.updateUrl
  return new Promise((resolve,reject)=>{
    const worker=session?.worker??new Worker(new URL('./plugin.worker.ts',import.meta.url),{type:'module'})
    if(session){
      session.worker=worker
      session.abort=()=>finish('音源已停用或更改')
    }
    let done=false,requests=0
    let timer=setTimeout(()=>finish('插件运行超时'),site||authorize?20000:4500)
    function finish(error?:string,text?:string,updateRequired=false){
      if(done)return
      done=true
      clearTimeout(timer)
      if(session)session.abort=undefined
      if(!session||error||!text){
        worker.terminate()
        if(session)session.worker=undefined
      }
      if(error||!text)reject(updateRequired?new LxUpdateRequired(error):Error(error||'插件未返回结果'))
      else resolve(text)
    }
    worker.onerror=()=>finish('无法启动曲单插件，请重新导入')
    worker.onmessage=async({data})=>{
      if(!data.query)return finish(data.error,data.text,data.updateRequired)
      if(!lx||++requests>6)return finish('LX 请求未授权或超出次数限制')
      // Version checks grant only a GET to this exact URL, never a resolver origin.
      const check=!!declared&&data.query.url===declared&&String(data.query.options?.method||'GET').toUpperCase()==='GET'
      let target=site
      if(check||(!site&&authorize)){
        let proposed:URL
        try{proposed=new URL(data.query.url)}
        catch{return finish('脚本使用相对地址，请先填写 LX 解析站点再导入')}
        if(proposed.protocol!=='https:'||proposed.username||proposed.password)return finish('请使用 HTTPS 解析站点')
        if(!check||(approvedUpdate!==declared&&(authorize||site!==proposed.origin))){
          if(!authorize)return finish('未授权脚本版本检查，请重新导入脚本')
          clearTimeout(timer)
          if(!authorize(proposed.origin,check?declared:undefined))return finish('已取消联网，未访问该站点')
          timer=setTimeout(()=>finish('插件运行超时'),20000)
        }
        if(check)approvedUpdate=declared
        else site=proposed.origin
        target=proposed.origin
      }
      if(!target)return finish('未授权 LX 解析站点')
      try{
        const reply=await requestLibrary(target,data.query)
        if(!done)worker.postMessage({reply})
      }catch(e){
        if(!done)worker.postMessage({failure:String(e).replace(/^Error: /,'')})
      }
    }
    worker.postMessage({code,lx,connected:!!site||!!authorize||!!approvedUpdate})
  })
}
