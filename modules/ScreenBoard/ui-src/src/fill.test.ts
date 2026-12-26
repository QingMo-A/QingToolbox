import { describe,it,expect } from 'vitest'
import { floodFill } from './fill'
import { hit, type Item } from './model'
describe('annotation-only bucket fill',()=>{
  function raster(width=9,height=9){return new Uint8ClampedArray(width*height*4)}
  function ink(data:Uint8ClampedArray,x:number,y:number,w=9){data.set([0,0,0,255],(y*w+x)*4)}
  it('fills inside a closed boundary and does not leak to the outside',()=>{
    const data=raster();for(let i=1;i<8;i++){ink(data,1,i);ink(data,7,i);ink(data,i,1);ink(data,i,7)}
    const fill=floodFill(data,9,9,4,4,'#ff0000')!;expect([fill.x,fill.y,fill.width,fill.height]).toEqual([2,2,5,5]);expect(fill.runs.length).toBe(15)
    expect(Array.from(fill.runs).filter((_,i)=>i%3===2)).toEqual([5,5,5,5,5])
  })
  it('fills disconnected regions independently and allows background fills',()=>{
    const data=raster();for(let y=0;y<9;y++)ink(data,4,y)
    const left=floodFill(data,9,9,0,0,'#ff0000')!;expect(left.width).toBe(4);expect(left.height).toBe(9)
    expect(floodFill(raster(),9,9,8,8,'#123456')?.width).toBe(9)
  })
  it('does nothing outside the raster or when already the same opaque color',()=>{
    const data=raster();ink(data,3,3);expect(floodFill(data,9,9,3,3,'#000000')).toBeNull();expect(floodFill(data,9,9,-1,3,'#ff0000')).toBeNull()
  })
  it('rejects oversized allocations',()=>{expect(()=>floodFill(new Uint8ClampedArray(4),5000,5000,0,0,'#ff0000')).toThrow()})
  it('hit-tests only filled runs after moving and scaling',()=>{
    const fill:Item={id:1,kind:'fill',color:'#ff0000',width:1,points:[{x:10,y:20}],w:40,h:40,maskWidth:2,maskHeight:2,runs:[0,0,1,1,1,2]}
    expect(hit(fill,{x:15,y:25})).toBe(true);expect(hit(fill,{x:45,y:25})).toBe(false);expect(hit(fill,{x:45,y:55})).toBe(true)
  })
})
