import {test} from "node:test";
import assert from "node:assert/strict";
import {limitState,countdown,expiryMs,codexDiscovery,limitsError} from "../src/limits-model.ts";
const now=1_800_000_000_000;
const data={sampledAtMs:now,buckets:[{id:"codex",
  primary:{usedPercent:80,windowDurationMins:10080,resetsAt:now/1000+600},
  secondary:{usedPercent:null,windowDurationMins:300,resetsAt:null}}]};

test("independent windows, seconds and missing fields",()=>{
  const {rows}=limitState(data,now,false);
  assert.equal(rows[0].remaining,20);
  assert.equal(rows[0].low,true);
  assert.equal(rows[0].reset,now+600000);
  assert.equal(rows[1].remaining,null);
  assert.equal(rows[1].reset,null);
  assert.equal(rows[1].low,false);
  assert.deepEqual(countdown(90061000),{days:1,hours:1,minutes:2});
  assert.equal(countdown(0),null);
});
test("failure, age, clock changes and expired resets cannot generate live warnings",()=>{
  for(const [at,failed] of [[now,true],[now+expiryMs,false],[now-1,false]]) {
    const state=limitState(data,at,failed);
    assert.equal(state.stale,true);
    assert.equal(state.rows[0].low,false);
  }
  const expired=limitState({...data,sampledAtMs:now+600000},now+600000,false);
  assert.equal(expired.rows[0].expired,true);
  assert.equal(expired.rows[0].low,false);
  assert.equal(limitState(null,now,true).rows.length,0);
  assert.equal(limitState(data,now+expiryMs-1,false).stale,false);
});
test("missing or invalid usage never appears as a full allowance",()=>{
  for(const value of [undefined,null,NaN,105,-1]) {
    const bucket={id:"codex",primary:{usedPercent:value},secondary:null};
    assert.equal(limitState({...data,buckets:[bucket]},now,false).rows[0].remaining,null);
  }
});

test("Codex desktop presence is independent of native CLI discovery",()=>{
  assert.equal(codexDiscovery(undefined,false),"CLI not checked");
  assert.equal(codexDiscovery(null,true),"Desktop · CLI not located");
  assert.equal(codexDiscovery("/bin/codex",false),"CLI binary found");
  assert.equal(codexDiscovery("/bin/codex",true),"Desktop · CLI binary found");
});
test("CLI failure stages use distinct messages and never echo external errors",()=>{
  const stages=["missing_cli","sign_in","launch","unsupported","protocol","timeout","no_windows"];
  assert.equal(new Set(stages.map(limitsError)).size,stages.length);
  assert.equal(limitsError("private details"),limitsError(null));
  assert.doesNotMatch(limitsError("private details"),/private/);
});
