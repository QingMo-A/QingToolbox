import { floodFill } from './fill'
self.onmessage=(event:MessageEvent<{data:Uint8ClampedArray;width:number;height:number;x:number;y:number;color:string}>)=>{
  try{
    const {data,width,height,x,y,color}=event.data,result=floodFill(data,width,height,x,y,color)
    self.postMessage({result},{transfer:result?[result.runs.buffer]:[]})
  }catch(error){self.postMessage({error:String(error)})}
}
