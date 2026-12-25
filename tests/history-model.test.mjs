import test from "node:test";
import assert from "node:assert/strict";
import {boundaries,scale,summarize} from "../src/history-model.ts";

const minute=60000;
const empty={samples:0,cpu:null,ram:null,gpu:null,download:null,upload:null};
const stat=(average,peak,count,partial=false)=>({average,peak,count,partial});

test("minute, hour and day periods include the live minute without future buckets",()=>{
  const now=new Date(2026,0,1,0,0,24,50).getTime();
  for(const [period,count] of [["hour",60],["day",24],["week",7]]){
    const edges=boundaries(period,now);
    assert.equal(edges.length,count+1);
    assert.equal(edges.at(-1)-edges.at(-2),minute);
    assert.ok(edges.at(-1)>now && edges.at(-1)<=now+minute);
    assert.ok(edges.every((at,i)=>at%minute===0&&(!i||at>edges[i-1])));
  }
  assert.equal(new Date(boundaries("week",now)[0]).getDate(),26);
  const midday=new Date(2026,0,1,13,31,29).getTime();
  assert.equal(boundaries("day",midday).at(-2),new Date(2026,0,1,13).getTime());
  assert.equal(boundaries("week",midday).at(-2),new Date(2026,0,1).getTime());
});

test("calendar days follow the clock across daylight saving and repeated hours stay distinct",()=>{
  const prior=process.env.TZ;
  try {
    process.env.TZ="America/New_York";
    const spring=boundaries("week",new Date(2026,2,9,10).getTime());
    const fall=boundaries("week",new Date(2026,10,2,10).getTime());
    assert.equal(spring.at(-2)-spring.at(-3),23*60*minute);
    assert.equal(fall.at(-2)-fall.at(-3),25*60*minute);
    const repeated=boundaries("day",Date.parse("2026-11-01T01:21:00-05:00"));
    assert.equal(repeated.at(-2)-repeated.at(-3),60*minute);
    assert.equal(new Date(repeated.at(-3)).getHours(),1);
  } finally {if(prior===undefined)delete process.env.TZ;else process.env.TZ=prior;}
});

test("period average uses independent counts, keeps real zeroes, missing values and partial readings",()=>{
  const rows=[empty,{...empty,samples:3,cpu:stat(10,20,3),gpu:stat(0,0,1),download:stat(5,10,2,true)},
    {...empty,samples:1,cpu:stat(90,90,1),download:stat(20,20,1)}];
  const summary=summarize(rows);
  assert.deepEqual(summary,{samples:4,cpu:stat(30,90,4),gpu:stat(0,0,1,true),ram:null,download:stat(10,20,3,true),upload:null});
  assert.deepEqual(summarize([empty]),empty);
  assert.deepEqual(summarize([]),empty);
  assert.equal(scale("cpu",summary),100);
  assert.equal(scale("upload",summary),20);
  assert.equal(scale("ram",summary),1);
  assert.deepEqual(rows[1].cpu,stat(10,20,3));
});
