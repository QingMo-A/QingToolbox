/**
 * @name 青影 · 在线录音库
 * @version 1.0
 * @description 使用个人媒体服务器返回的播放地址
 */
const {on,send,request,EVENT_NAMES}=globalThis.lx
on(EVENT_NAMES.request,({info})=>new Promise((resolve,reject)=>{
  request('/recordings/'+encodeURIComponent(info.musicInfo.songId)+'.json',{method:'GET'},(err,response,body)=>{
    if(err||response.statusCode!==200||!body?.url)reject(err||Error('No recording'))
    else resolve(body.url)
  })
}))
send(EVENT_NAMES.inited,{sources:{local:{type:'music',actions:['musicUrl'],qualitys:[]}}})
