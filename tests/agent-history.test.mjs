import {test} from "node:test";
import assert from "node:assert/strict";
import {activityPeriods} from "../src/agent-history.ts";

const proc = (toolId,cpuPercent,memoryBytes="20") => ({toolId,cpuPercent,memoryBytes});
const empty = {at:0,periods:[]};
const observe = (history,at,...processes) => activityPeriods(history,{sampledAtMs:at,processes});

test("activity aggregates known helper processes and keeps distinct observed peaks",()=>{
  const first = observe(empty,2000,proc("codex",5),proc("codex",4),proc(null,99));
  assert.deepEqual(first.periods,[{tool:"codex",first:2000,last:2000,peakCpu:9,peakRam:40}]);
  const next = observe(first,4000,proc("codex",null,"70"));
  assert.deepEqual(next.periods,[{tool:"codex",first:2000,last:4000,peakCpu:9,peakRam:70}]);
  assert.equal(observe(next,4000,proc("codex",20)),next);
});

test("duplicate PIDs do not inflate history and missing RAM never records a zero peak",()=>{
  const primary = {...proc("codex",5),pid:50};
  const helper = {...proc("codex",1,null),pid:51};
  const first = observe(empty,2000,primary,primary,helper);
  assert.equal(first.periods[0].peakCpu,6);
  assert.equal(first.periods[0].peakRam,null);
  assert.equal(observe(first,4000,primary,primary).periods[0].peakRam,20);
});

test("activity separates absences and observation gaps and bounds history",()=>{
  const first = observe(empty,1000,proc("claude-code",null));
  assert.equal(first.periods[0].peakCpu,null);
  const missing = observe(first,3000);
  const resumed = observe(missing,5000,proc("claude-code",1));
  assert.equal(resumed.periods.length,2);
  let history = observe(resumed,12000,proc("claude-code",1));
  assert.equal(history.periods.length,3);
  for (let n=1;n<=150;++n) history=observe(history,12000+7000*n,proc("codex",1));
  assert.equal(history.periods.length,120);
});
