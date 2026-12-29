import test from "node:test";
import assert from "node:assert/strict";
import {matchDevices,totalAllocated,savedAvdLocations,reviewChecks,deviceDisplayOrder} from "../src/device-model.ts";
import {deviceCopy} from "../src/locales/en-devices.ts";

test("AVD review shows the blocking check without claiming later checks passed",()=>{
  const checks=reviewChecks("listing");
  assert.deepEqual(checks.map(c=>c.stage),Object.keys(deviceCopy.checks));
  assert.deepEqual(checks.map(c=>c.status),["passed","passed","passed","passed","passed","failed","pending","pending"]);
  assert.ok(reviewChecks("unknown").every(c=>c.status==="pending"));
  assert.ok(reviewChecks().every(c=>c.status==="passed"));
});

const devices=[{id:"phone"},{id:"tablet",booted:true}];
const processes=[
  {pid:1,cpuPercent:1.5,memoryBytes:"9007199254740993"},
  {pid:2,cpuPercent:3,memoryBytes:"101"},
];
const gpu={status:"partial",percent:3};

test("live Android and Apple devices precede booted snapshots and idle rows without changing discovery order",()=>{
  const rows=["off","boot","android","idle","apple","duplicate","duplicate"].map(id=>({
    device:{id,platform:id==="android"?"Android":"Apple",booted:id==="boot"},
  }));
  const live=matchDevices(rows.map(row=>row.device),{processes,deviceGroups:[
    {id:"apple",pids:[2],gpu},{id:"android",pids:[1],gpu},{id:"duplicate",pids:[1],gpu},
  ]});
  const order=readings=>deviceDisplayOrder(rows,readings).map(row=>row.device.id);
  assert.deepEqual(order(live.readings),["android","apple","boot","off","idle","duplicate","duplicate"]);
  assert.deepEqual(order(new Map([["idle",{}]])),["idle","boot","off","android","apple","duplicate","duplicate"]);
  assert.deepEqual(order(null),["boot","off","android","idle","apple","duplicate","duplicate"]);
  assert.equal(rows[0].device.id,"off");
});
const deviceGroups=[{id:"phone",pids:[1,1,2],gpu},{id:"unknown",pids:[3]}];

test("virtual devices count identified host processes once and keep GPU coverage",()=>{
  const {readings,unmatched}=matchDevices(devices,{processes,deviceGroups});
  assert.equal(unmatched,1);
  assert.deepEqual(readings.get("phone"),{cpu:4.5,memory:"9007199254741094",gpu,count:2});
  assert.equal(readings.has("tablet"),false);
  const warm=matchDevices(devices,{processes:[processes[0],{...processes[1],cpuPercent:null}],deviceGroups});
  assert.equal(warm.readings.get("phone").cpu,null);
  const partial=matchDevices(devices,{processes:[processes[0],{...processes[1],memoryBytes:null}],deviceGroups});
  assert.equal(partial.readings.get("phone").memory,null);
});

test("custom AVD selections survive a reload without duplicate roots",()=>{
  const paths=["G:\\project\\.local\\avd","/Users/demo/project"];
  assert.deepEqual(savedAvdLocations(null),[]);
  assert.deepEqual(savedAvdLocations(JSON.stringify([...paths,...paths])),paths);
  assert.throws(()=>savedAvdLocations('["",null]'));
  assert.throws(()=>savedAvdLocations("invalid"));
});

test("a missing device sample, an empty sample and ambiguous matches are distinct",()=>{
  assert.equal(matchDevices(devices,{processes}),null);
  assert.equal(matchDevices(devices,{processes,deviceGroups:[]}).readings.size,0);
  const result=matchDevices([...devices,devices[0]],{processes,deviceGroups});
  assert.equal(result.readings.size,0);
  assert.equal(result.ambiguous.has("phone"),true);
  assert.equal(result.unmatched,2);
  assert.equal(matchDevices(devices,{processes:[],deviceGroups}).readings.size,0);
});

test("allocated totals exclude virtual capacity, logical sizes and missing storage",()=>{
  const disk={allocated:"10",logical:"800",snapshots:"300",partial:false};
  assert.deepEqual(totalAllocated([{disk,capacity:"1000"},{disk}]),{bytes:"20",partial:false});
  assert.deepEqual(totalAllocated([{disk},{disk:null}]),{bytes:"10",partial:true});
  assert.equal(totalAllocated([{disk:{...disk,allocated:null}}]),null);
  assert.deepEqual(totalAllocated([{disk:{...disk,allocated:"0"}}]),{bytes:"0",partial:false});
});
