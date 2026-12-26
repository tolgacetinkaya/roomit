import assert from "node:assert/strict";
import test from "node:test";
import {scanReadout} from "../src/scan-readout.ts";

const report={scope:"ai",aiToolId:"codex",root:"Codex data locations",totalSizeComplete:true,status:"completed",
  stats:{filesScanned:12,totalLogicalBytes:"100"},roots:[{status:"completed",path:"/demo/.codex",logicalBytes:"100",sizeComplete:true}]};
const groups={ai:[{title:"Codex",logicalBytes:"100",sizeComplete:true,items:[]}]};
test("one detected model tool separates unclassified files from grouped small categories",()=>{
  const data={complete:true,categories:{models:{bytes:"60"},other:{bytes:"20"},cache:{bytes:"11"},settings:{bytes:"4"},logs:{bytes:"5"}}};
  const result=scanReadout({...report,aiToolId:null,breakdown:{lmstudio:data}},
    {ai:[{...groups.ai[0],title:"LM Studio"}]},"lmstudio");
  assert.deepEqual(result.rows.map(r=>[r.label,r.bytes]),[["Models",60n],["Unclassified",20n],["Cache",11n],["Remaining types",9n]]);
  assert.equal(result.total,100n);
});
test("a partial model scan never implies complete category coverage",()=>{
  const data={complete:false,categories:{models:{bytes:"100"}}};
  const result=scanReadout({...report,aiToolId:"ollama",totalSizeComplete:false,breakdown:{ollama:data}},groups);
  assert.equal(result.complete,false);
  assert.deepEqual(result.rows,[{label:"Models",bytes:100n,complete:false}]);
});
test("one app explains its total with disjoint file types",()=>{
  const data={complete:true,categories:{chats:{bytes:"70"},logs:{bytes:"30"}}};
  const result=scanReadout({...report,breakdown:{codex:data}},groups);
  assert.equal(result.total,100n);
  assert.deepEqual(result.rows.map(r=>[r.label,r.bytes]),[["Chats",70n],["Logs",30n]]);
});
test("incomplete classification falls back to measured folders and preserves partial status",()=>{
  const result=scanReadout({...report,status:"cancelled",breakdown:{codex:{complete:false,categories:{logs:{bytes:"17"}}}}},groups);
  assert.equal(result.complete,false);
  assert.deepEqual(result.rows.map(r=>r.label),[".codex"]);
});
test("an entirely unclassified scan keeps its more useful folder breakdown",()=>{
  const data={complete:true,categories:{other:{bytes:"100"}}};
  const result=scanReadout({...report,breakdown:{codex:data}},groups);
  assert.deepEqual(result.rows.map(r=>r.label),[".codex"]);
});
test("reports distinguish an excluded location from an empty measured folder",()=>{
  const empty={...report,stats:{filesScanned:0,totalLogicalBytes:"0"}};
  for(const [status,missing] of [["excluded",true],["failed",true],["completed",false]]){
    assert.equal(Boolean(scanReadout({...empty,roots:[{...report.roots[0],status,logicalBytes:"0"}]}, {ai:[]}).missing),missing);
  }
});
test("multi-tool summary retains exact totals when grouping small tools",()=>{
  const ai=["15","12","10","7","3"].map((bytes,i)=>({title:"Tool "+i,logicalBytes:bytes,sizeComplete:true}));
  const result=scanReadout({...report,aiToolId:null},{ai});
  assert.equal(result.total,47n);assert.equal(result.rows.at(-1).bytes,10n);assert.equal(result.toolCount,5);
  assert.equal(result.largestTool.title,"Tool 0");
});

test("folder scope keeps parent directories out of the summary",()=>{
  const result=scanReadout({...report,scope:"recursive",aiToolId:null,root:"C:/Users/private/workspace"},{ai:[]});
  assert.equal(result.scope,"Folder · workspace");
  assert.equal(result.largestTool,null);
});

test("linked entries and missing coverage qualify totals even in older completed snapshots",()=>{
  for(const key of ["skippedLinks","skippedMounts","skippedSpecial","errors"]){
    const result=scanReadout({...report,stats:{...report.stats,[key]:9}},groups);
    assert.equal(result.complete,false,key);
    assert.equal(result.total,100n);
  }
  assert.equal(scanReadout({...report,roots:[{...report.roots[0],sizeComplete:false}]},groups).complete,false);
  assert.equal(scanReadout({...report,stats:{...report.stats,excludedEntries:7}},groups).complete,true);
});

test("a selected folder keeps its own AI subtotal and empty state",()=>{
  const selected={...report,scope:"recursive",root:"C:/Data/Demo",aiToolId:null};
  const model=scanReadout(selected,{ai:[{...groups.ai[0],logicalBytes:"42"}]});
  assert.equal(model.scope,"Folder · Demo");
  assert.equal(model.total,42n);
  assert.equal(scanReadout({...selected,totalSizeComplete:false},{ai:[]}).complete,false);
  assert.equal(scanReadout(selected,{ai:[]}).total,0n);
});
