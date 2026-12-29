/**
 * @name 青影 · 个人录音搜索
 * @version 1.0
 * @description 连接个人服务器的目录索引，搜索和点播录音
 */
const {on,send,request,EVENT_NAMES}=globalThis.lx
let index
function readIndex(){
  return new Promise((resolve,reject)=>{
    request('/recordings/',{method:'GET'},(error,response,body)=>{
      if(error||response.statusCode!==200||typeof body!=='string')return reject(Error('目录不可用'))
      const entries=new Map()
      for(const match of body.matchAll(/<a\s[^<>]*?\bhref\s*=\s*["']([^"']+)["']/gi)){
        const path=match[1].replace(/^\/recordings\//,'')
        if(!/^[^/?#\\]+[.](wav|flac|mp3|m4a|ogg|opus|aac)$/i.test(path))continue
        try{
          const name=decodeURIComponent(path)
          if(/[\\/]/.test(name)||name.length>160)continue
          const parts=name.slice(0,name.lastIndexOf('.')).split(' - ')
          const artist=parts.length>1?parts.shift():''
          entries.set(name,{id:name,title:parts.join(' - '),artist,download:false})
        }catch{}
      }
      resolve([...entries.values()])
    })
  })
}
on(EVENT_NAMES.request,async({action,info})=>{
  if(action==='musicUrl')return '/recordings/'+encodeURIComponent(info.musicInfo.songId)
  if(action!=='search')throw Error('不支持该操作')
  if(!index||info.page===1)index=await readIndex()
  const words=info.keyword.toLowerCase().split(/\s+/)
  const found=index.filter(r=>words.every(w=>r.id.toLowerCase().includes(w)))
  const start=(info.page-1)*info.limit
  return {items:found.slice(start,start+info.limit),hasMore:start+info.limit<found.length}
})
send(EVENT_NAMES.inited,{sources:{local:{type:'music',actions:['search','musicUrl'],qualitys:[]}}})
