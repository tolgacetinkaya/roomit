import test from "node:test";
import assert from "node:assert/strict";
import {AlertMonitor,alertSettings,metrics} from "../src/resource-alerts.ts";

function monitor(cooldown=0) {
  const settings=alertSettings(null);
  settings.duration=10;
  settings.cooldown=cooldown;
  for(const metric of metrics)settings.rules[metric].enabled=true;
  return new AlertMonitor(settings);
}
const sample=(at,changes={})=>({at,cpu:80,ram:79,gpu:null,gpuPartial:false,breakBefore:false,...changes});
const disk=(path,free="10")=>({path,totalSpace:"100",availableSpace:free});

test("alerts are opt-in and invalid settings never enable a rule",()=>{
  for(const raw of [null,"not JSON","null",'{"rules":{"disk":{"enabled":true,"percent":101}}}']) {
    const m=new AlertMonitor(alertSettings(raw));
    assert.equal(m.needsResources,false);
    assert.equal(m.settings.rules.disk.enabled,false);
  }
  const saved=monitor(15).settings;
  saved.rules.ram.percent=1;
  saved.rules.gpu.percent=100;
  assert.deepEqual(alertSettings(JSON.stringify(saved)),saved);
});

test("each threshold is inclusive, spikes reset and dismissing waits for recovery",()=>{
  const m=monitor();
  m.settings.rules.ram.percent=79;
  for(const at of [1000,6000,11000])m.resources(sample(at,{cpu:at===6000?79:80}));
  assert.deepEqual([...m.notices.keys()],["ram"]);
  m.notices.delete("ram");
  for(const at of [16000,21000])m.resources(sample(at));
  assert.deepEqual([...m.notices.keys()],["cpu"]);
  m.resources(sample(22000,{cpu:20,ram:10}));
  assert.equal(m.notices.size,0);
  for(const at of [23000,28000,33000])m.resources(sample(at));
  assert.equal(m.notices.size,2);
});

test("missing values, long gaps, pause and changes to partial GPU coverage restart duration",()=>{
  for(const change of [{gpu:null},{gpu:NaN},{gpu:120},{breakBefore:true},{gpuPartial:true}]) {
    const m=monitor();
    for(const at of [1000,6000,11000])m.resources(sample(at,{gpu:88,...(at===6000?change:{})}));
    assert.equal(m.notices.has("gpu"),false);
  }
  const m=monitor();
  for(const at of [1000,9000,14000])m.resources(sample(at,{gpu:90,gpuPartial:true}));
  assert.equal(m.notices.size,0);
  m.resources(sample(19000,{gpu:92,gpuPartial:true}));
  assert.equal(m.notices.get("gpu").partial,true);
  m.reset(false);
  assert.equal(m.notices.size,0);
});

test("cooldown limits a new episode independently for each metric",()=>{
  const m=monitor(5);
  for(let at=1000;at<=310000;at+=1000)m.resources(sample(at,{cpu:at===12000?0:90,ram:at>12000?90:0}));
  assert.deepEqual([...m.notices.keys()],["ram"]);
  m.resources(sample(311000));
  assert.deepEqual([...m.notices.keys()],["cpu"]);
  assert.equal(m.notices.get("cpu").at,311000);
});

test("disk pressure is independent per mount and resets on disconnect or invalid capacity",()=>{
  const m=monitor();
  m.disks(1000,[disk("C:/"),disk("/Volumes/Test")]);
  m.disks(11000,[disk("C:/"),disk("D:/")]);
  assert.deepEqual([...m.notices.keys()],["disk:C:/"]);
  m.disks(21000,[disk("C:/","11"),disk("D:/"),disk("/Volumes/Test")]);
  assert.deepEqual([...m.notices.keys()],["disk:D:/"]);
  m.disks(31000,[disk("D:/","bad"),disk("/Volumes/Test")]);
  assert.deepEqual([...m.notices.keys()],["disk:/Volumes/Test"]);
  m.disks(41000,[{...disk("/Volumes/Test","0"),totalSpace:"0"}]);
  assert.equal(m.notices.size,0);
  m.disks(51000,[disk("D:/")]);
  m.disks(82000,[disk("D:/")]);
  assert.equal(m.notices.size,0);
});
