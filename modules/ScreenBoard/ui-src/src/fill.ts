export interface FillRegion { x:number; y:number; width:number; height:number; runs:Uint32Array }

// Scanline flood fill of the annotation raster only. No desktop screenshot is
// read: other applications are never edited or used as hidden fill boundaries.
export function floodFill(data:Uint8ClampedArray,width:number,height:number,x:number,y:number,color:string):FillRegion|null {
  if(!Number.isInteger(width)||!Number.isInteger(height)||width<1||height<1||width*height>4_000_000||data.length!==width*height*4)throw Error('填充画面超出处理范围。')
  x=Math.floor(x);y=Math.floor(y)
  if(x<0||y<0||x>=width||y>=height)return null
  const start=(y*width+x)*4,target=Array.from(data.subarray(start,start+4)),rgb=[1,3,5].map(i=>parseInt(color.slice(i,i+2),16))
  if(target[3]===255&&rgb.every((v,i)=>v===target[i]))return null
  const visited=new Uint8Array(width*height),stack=[y*width+x],runs:number[][]=[]
  let minX=width,minY=height,maxX=0,maxY=0
  function match(index:number){
    if(visited[index])return false
    const offset=index*4
    if(target[3]<=20)return data[offset+3]<=20
    return Math.abs(data[offset+3]-target[3])<=20&&Math.abs(data[offset]-target[0])<=24&&Math.abs(data[offset+1]-target[1])<=24&&Math.abs(data[offset+2]-target[2])<=24
  }
  while(stack.length){
    const seed=stack.pop()!;if(!match(seed))continue
    const row=Math.floor(seed/width),column=seed%width
    let left=column,right=column
    while(left>0&&match(row*width+left-1))left--
    while(right+1<width&&match(row*width+right+1))right++
    visited.fill(1,row*width+left,row*width+right+1)
    runs.push([row,left,right+1]);if(runs.length>100_000)throw Error('区域过于复杂，请缩小填充区域。')
    minX=Math.min(minX,left);maxX=Math.max(maxX,right+1);minY=Math.min(minY,row);maxY=Math.max(maxY,row+1)
    for(const adjacent of [row-1,row+1]){
      if(adjacent<0||adjacent>=height)continue
      let inSpan=false
      for(let column=left;column<=right;column++){
        const index=adjacent*width+column,available=match(index)
        if(available&&!inSpan)stack.push(index)
        inSpan=available
      }
    }
  }
  if(!runs.length)return null
  runs.sort((a,b)=>a[0]-b[0]||a[1]-b[1])
  const packed=new Uint32Array(runs.length*3)
  runs.forEach((r,i)=>{packed[i*3]=r[0]-minY;packed[i*3+1]=r[1]-minX;packed[i*3+2]=r[2]-minX})
  return{x:minX,y:minY,width:maxX-minX,height:maxY-minY,runs:packed}
}
