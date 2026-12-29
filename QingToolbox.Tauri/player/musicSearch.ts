
// Read ordinary directory indexes as text. Never mount server HTML or follow nested directories.
export function directoryTracks(text:string,origin:string){
  const root=new URL(origin)
  if(!root.pathname.endsWith('/'))root.pathname+='/'
  const tracks=[]
  const seen=new Set<string>()
  for(const match of text.matchAll(/<a\s[^<>]*?\bhref\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))/gi)){
    const href=(match[1]??match[2]??match[3]).replace(/&amp;/gi,'&')
    try{
      const url=new URL(href,root)
      if(url.origin!==root.origin||url.username||url.password||url.hash||url.search||!url.pathname.startsWith(root.pathname))continue
      const name=decodeURIComponent(url.pathname.slice(root.pathname.length))
      if(/[\\/]/.test(name)||!/\.(mp3|flac|wav|m4a|ogg|opus|aac)$/i.test(name)||seen.has(url.href))continue
      seen.add(url.href)
      const pieces=name.replace(/\.[^.]+$/,'').split(' - ')
      const artist=pieces.length>1?pieces.shift():''
      tracks.push({title:pieces.join(' - '),artist,url:url.href})
      if(tracks.length>5000)break
    }catch{continue}
  }
  if(!tracks.length)throw Error('目录中没有可用音频。请确认该网址直接列出音频文件，而不是登录页或网页播放器。')
  return tracks
}

function normalize(value:string){
  return value.normalize('NFKC').toLowerCase().replace(/[\s\p{P}]+/gu,'')
}
export function searchTracks<T extends {title:string,artist?:string,tags?:string,album?:string}>(items:T[],input:string){
  const terms=input.trim().split(/\s+/).map(normalize).filter(Boolean)
  if(!terms.length)return items
  const joined=terms.join('')
  const hits:{row:T,rank:number}[]=[]
  for(const row of items){
    const title=normalize(row.title)
    const artist=normalize(row.artist??row.tags??'')
    const all=title+artist+normalize(row.album||'')
    if(!terms.every(term=>all.includes(term)))continue
    const rank=title===joined?0:title.startsWith(joined)?1:title.includes(joined)?2:artist===joined?3:4
    hits.push({row,rank})
  }
  return hits.sort((a,b)=>a.rank-b.rank).map(hit=>hit.row)
}
