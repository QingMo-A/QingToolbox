import variant from '@jitl/quickjs-singlefile-browser-release-sync'
import {newQuickJSWASMModuleFromVariant} from 'quickjs-emscripten-core'
import type {LxJob,Answer,Query} from './lx'
import type {QuickJSContext} from 'quickjs-emscripten-core'

type Transport=(query:Query)=>Promise<Answer>
// The only bridge is a bounded mailbox of serialized requests. No DOM or IPC in QuickJS.
async function evaluate(program:string,mode:'qing'|LxJob['mode'],transport?:Transport,shared?:QuickJSContext,info?:ScriptInfo){
  const vm=shared??(await newQuickJSWASMModuleFromVariant(variant)).newContext()
  try{
    vm.runtime.setMemoryLimit(16*1024*1024)
    vm.runtime.setMaxStackSize(256*1024)
    let until=performance.now()+350
    vm.runtime.setInterruptHandler(()=>performance.now()>=until)
    const result=vm.evalCode(program,'library.js',{type:'global'})
    if(result.error){
      result.error.dispose()
      throw Error(performance.now()>=until?'插件运行超时':mode==='qing'?'插件执行失败，请检查 getTracks() 和曲单格式':'LX 脚本初始化失败，可能依赖未支持的宿主 API')
    }
    try{
      if(mode!=='qing'){
        let failure='',metadataVersion=''
        function exchange(expression:string){
          const reply=vm.evalCode(expression)
          if(reply.error){
            reply.error.dispose()
            throw Error('LX 回调执行失败')
          }
          try{return vm.getString(reply.value)}finally{reply.value.dispose()}
        }
        function updateNotice(){
          if(!info)return ''
          const alert=exchange('globalThis.__updateAlert()')
          if(!alert)return ''
          const version=validVersion(alert)||metadataVersion
          return '「'+(info.name||'LX 脚本').slice(0,100)+'」'+(info.version?' '+info.version.slice(0,48):'')+' 提示更新'+(version?'至 '+version:'')
        }
        function incomplete(reason:string):never{
          if(failure)throw Error(failure)
          const notice=updateNotice()
          if(notice){
            const error=Error(notice+'，当前脚本未完成初始化。请重新导入新版 JS。')
            error.name='LxUpdateRequired'
            throw error
          }
          throw Error(reason)
        }
        for(let i=0;i<=6;i++){
        const jobs=vm.runtime.executePendingJobs(1024)
        if(jobs.error){
          jobs.error.dispose()
          throw Error('LX 脚本异步执行失败')
        }
        const state=vm.getPromiseState(result.value)
        if(state.type==='pending'){
          if(!transport)return incomplete('LX 脚本未完成，无法等待外部服务')
          const raw=exchange('globalThis.__takeQuery()')
          if(!raw)return incomplete('LX 脚本未完成，未发出有效请求')
          if(i===6||raw.length>65536)throw Error('LX 请求次数或大小超过限制')
          const {id,query}=JSON.parse(raw)
          if(!Number.isSafeInteger(id))throw Error('无效的 LX 请求')
          const start=performance.now()
          let response
          try{
            const {statusCode,contentType,text}=await transport(query)
            failure=statusCode>=400?'解析接口返回 HTTP '+statusCode:''
            if(!failure&&info?.update_url&&query.url===info.update_url){
              try{metadataVersion=validVersion(JSON.parse(text)?.version)}catch{metadataVersion=''}
            }
            response={statusCode,headers:{'content-type':contentType},text}
          }catch(e){failure=e instanceof Error?e.message:'曲库请求失败';response={error:failure}}
          until+=performance.now()-start
          exchange('globalThis.__answerQuery('+id+','+JSON.stringify(response)+');""')
          continue
        }
        if(state.type==='rejected'){
          state.error.dispose()
          throw Error('LX 脚本执行失败')
        }
        try{
          if(vm.typeof(state.value)!=='string')throw Error('LX 脚本输出异常')
          const raw=vm.getString(state.value)
          if(raw.length>(mode==='search'?524288:32768))throw Error('LX 脚本输出过大')
          const reply=JSON.parse(raw)
          if(reply.error==='network')throw Error('该脚本需要 lx.request，请授权解析站点后重新导入')
          if(reply.error==='init')return incomplete('LX 脚本未完成 inited 或未注册 request 回调')
          if(reply.error||!reply.value)throw Error(failure||'LX 脚本未返回有效结果，请检查音源、曲目和音质')
          if(info&&typeof reply.value==='object'){
            delete reply.value.qingUpdate
            const notice=updateNotice()
            if(notice)reply.value.qingUpdate=notice
          }
          return JSON.stringify(reply.value)
        }finally{if(!state.notAPromise)state.value.dispose()}
        }
        throw Error('LX 请求超出次数限制')
      }
      if(vm.typeof(result.value)!=='string')throw Error('插件必须返回曲单')
      const text=vm.getString(result.value)
      if(text.length>1048576)throw Error('插件曲单超过 1 MB')
      const rows=JSON.parse(text)
      if(!Array.isArray(rows)&&!Array.isArray(rows?.tracks))throw Error('插件必须返回歌曲列表')
      return text
    }finally{result.value.dispose()}
  }finally{if(!shared)vm.dispose()}
}

export function generateTracks(code:string){
  return evaluate('"use strict";\n'+code+'\n;JSON.stringify(getTracks())','qing')
}

export async function createSession(code:string,transport?:Transport){
  const vm=(await newQuickJSWASMModuleFromVariant(variant)).newContext()
  let initialized=false
  return {
    dispose(){vm.dispose()},
    async run(job:LxJob){
      if(!initialized){
        const meta=scriptInfo(code)
        const info=await evaluate(bootstrap(code,!!transport,meta),'init',transport,vm,meta)
        initialized=true
        if(job.mode==='init')return info
      }
      return evaluate('globalThis.__dispatch('+JSON.stringify(job.mode==='init'?null:job.request)+')',job.mode,transport,vm)
    }
  }
}
export async function runLx(code:string,job:LxJob,transport?:Transport){
  const session=await createSession(code,transport)
  try{return await session.run(job)}finally{session.dispose()}
}
function validVersion(value:unknown){
  return typeof value==='string'&&/^v?\d{1,6}(?:\.\d{1,6}){0,3}(?:[-+][\w.-]{1,24})?$/.test(value)?value:''
}
type ScriptInfo=ReturnType<typeof scriptInfo>
function scriptInfo(code:string){
  const header=code.trim().match(/^\/\*\*([\s\S]*?)\*\//)?.[1]||''
  return Object.fromEntries(['name','version','description','author','homepage','update_url'].map(key=>
    [key,header.match(new RegExp('^\\s*\\*?\\s*@'+key+'[ \\t]+([^\\r\\n]+)','m'))?.[1]?.trim()||'']))
}
function bootstrap(code:string,connected:boolean,info:ScriptInfo){
  // Everything below runs inside QuickJS. No script-controlled URLs are fetched here.
  const prelude='(async function(){\n'+
    'const currentScriptInfo='+JSON.stringify({...info,rawScript:code})+';\n'
  const bridge=[
    'let initialized,handler,blocked=false,seq=0,ready,update="";',
    'globalThis.__updateAlert=()=>update;',
    'const started=new Promise(done=>{ready=done}), queue=[], callbacks=new Map();',
    'globalThis.__takeQuery=()=>{while(queue.length){const q=queue.shift();if(callbacks.has(q.id))return JSON.stringify(q)}return ""};',
    'globalThis.__answerQuery=(id,response)=>{',
    '  const cb=callbacks.get(id);callbacks.delete(id);if(!cb)return;',
    '  if(response.error){cb(Error(response.error),null,null);return}',
    '  let body=response.text;try{body=JSON.parse(body)}catch{}',
    '  cb(null,{statusCode:response.statusCode,headers:response.headers,body},body);',
    '};',
    'globalThis.lx={env:"desktop",version:"2.0.0",currentScriptInfo,',
    '  EVENT_NAMES:{request:"request",inited:"inited",updateAlert:"updateAlert"},',
    '  on(event,fn){if(event==="request") handler=fn},',
    '  send(event,data){',
    '    if(event==="updateAlert")update=typeof data?.version==="string"&&data.version&&data.version.length<=64?data.version:"?";',
    '    if(event==="inited"){initialized=data;ready()}',
    '    return Promise.resolve()',
    '  },',
    '  request(url,options,callback){',
    connected?'':'    blocked=true;throw Error("network");',
    '    if(typeof options==="function"){callback=options;options={}}',
    '    if(typeof callback!=="function"||++seq>6)throw Error("request");',
    '    const id=seq;callbacks.set(id,callback);queue.push({id,query:{url,options:options||{}}});',
    '    return ()=>callbacks.delete(id);',
    '  }',
    '};',
    'globalThis.console={log(){},warn(){},info(){},error(){},debug(){}};',
    'try {',
    '(function(){',code,'}).call(globalThis);',
    'await Promise.resolve();',
    'if(!initialized&&!blocked&&callbacks.size)await started;',
    'if(blocked)return JSON.stringify({error:"network"});',
    'if(!initialized||typeof handler!=="function")return JSON.stringify({error:"init"});',
    'globalThis.__dispatch=async payload=>{',
    '  queue.length=0;callbacks.clear();seq=0;blocked=false;',
    '  try {const value=payload?await handler(payload):initialized;',
    '    return JSON.stringify(blocked?{error:"network"}:{value});',
    '  } catch {return JSON.stringify({error:blocked?"network":"script"})}',
    '};',
    'return globalThis.__dispatch(null);',
    '} catch { return JSON.stringify({error:blocked?"network":"script"}) }',
    '})()',
  ].join('\n')
  return prelude+bridge
}
