import assert from "node:assert/strict";
import test from "node:test";
import {groupReport,sumAllocated} from "../src/groups.ts";
import {scanReadout} from "../src/scan-readout.ts";
import {scanNotes} from "../src/scan-notes.ts";
import {aiMapTree} from "../src/map-model.ts";
import {diskLabel,measuredSize} from "../src/space-label.ts";

const finding=(path,logicalBytes,allocatedBytes)=>({
  path,logicalBytes,allocatedBytes,tool:"Codex",kind:"directory",sizeComplete:true,category:"aiUserData"
});
const sample={
  scope:"recursive",root:"/work",status:"completed",totalSizeComplete:true,resultsTruncated:false,
  projects:[],roots:[],findings:[finding("/work/.codex","1200","800"),finding("/work/.codex/log","300","200")],
  stats:{totalLogicalBytes:"18000",totalAllocatedBytes:"13000",filesScanned:15,errors:0},
  warnings:[],warningsOmitted:0
};

test("folder map counts outer AI locations only and keeps the volume totals separate",()=>{
  const groups=groupReport(sample);
  const model=scanReadout(sample,groups);
  assert.equal(model.total,1200n);
  assert.equal(model.allocatedBytes,"800");
  const node=aiMapTree(groups).children[0];
  assert.equal(node.allocatedBytes,"800");
  assert.equal(node.children.length,1);
  assert.equal(node.children[0].allocatedBytes,"800");
  assert.equal(scanReadout({...sample,scope:"ai",aiToolId:"codex"},groups).allocatedBytes,"13000");
});

test("separately scanned parent and child roots include only their own blocks",()=>{
  const roots=sample.findings.map(item=>({...item,status:"completed"}));
  const scan={...sample,scope:"ai",roots,aiRootOwners:{"/work/.codex":"Codex","/work/.codex/log":"Claude"}};
  const groups=groupReport(scan);
  assert.equal(scanReadout(scan,groups).allocatedBytes,"1000");
  assert.equal(groups.ai.length,2);
});

test("missing or older allocation data stays unavailable while a measured zero is valid",()=>{
  assert.equal(sumAllocated([]),null);
  for (const allocatedBytes of [null,undefined]) {
    assert.equal(sumAllocated([{allocatedBytes:"5600"},{allocatedBytes}]),null);
    assert.equal(diskLabel(allocatedBytes,true),"Allocation unavailable");
  }
  assert.equal(sumAllocated([{allocatedBytes:"0"}]),"0");
  assert.equal(sumAllocated([{allocatedBytes:"9007199254740992"},{allocatedBytes:"1"}]),"9007199254740993");
  assert.equal(diskLabel("0",true),"0 B on disk");
  assert.equal(measuredSize("1100000000000",true),"1.1 TB");
  assert.equal(diskLabel("43690000000",false),"At least 43.69 GB on disk");
});

test("project dependency measurement carries its own allocation from a matching finding",()=>{
  const item={...finding("/work/node_modules","1600","2048"),category:"dependencies",ruleId:"node-project-dependencies"};
  const report={...sample,projects:[{path:"/work",ecosystems:["Node.js"]}],findings:[item]};
  assert.equal(groupReport(report).projects[0].nodeModules.allocatedBytes,"2048");
});

test("read error buckets use the whole scan even when its log is truncated and filtered",()=>{
  const report={...sample,stats:{errors:14,readErrors:{permissionDenied:9,notFound:2,unavailable:1,other:2}},
    warnings:["sample"],warningsOmitted:13};
  const notes=scanNotes(report,"missing");
  assert.equal(notes.messages.length,0);
  assert.deepEqual(notes.categories.map(({count})=>count),[9,2,1,2]);
  assert.deepEqual(scanNotes({...report,stats:{errors:14}},"").categories,
    [{label:"Unclassified read errors",count:14}]);
});
