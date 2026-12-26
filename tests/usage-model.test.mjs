import test from "node:test";
import assert from "node:assert/strict";
import {projectLabels,usageDays,usageGroups} from "../src/usage-model.ts";

test("usage periods cover local midnights and include today across DST",()=>{
  const previous=process.env.TZ;
  try {
    process.env.TZ="America/New_York";
    const now=new Date(2026,2,9,14).getTime();
    for(const n of [1,7,30]) {
      const days=usageDays(n,now);
      assert.equal(days.length,n);
      assert.equal(days.at(-1),new Date(2026,2,9).getTime());
      assert.ok(days.every(at=>new Date(at).getHours()===0));
      if(n>1)assert.equal(days.at(-1)-days.at(-2),23*3600000);
    }
  } finally {
    if(previous===undefined)delete process.env.TZ;else process.env.TZ=previous;
  }
});

function row(toolId,projectId,runningMs,cpu=null,projectName=null) {
  return {toolId,projectId,runningMs,metrics:{cpu},projectName};
}

test("parallel rows stay under the measured parent for both grouping directions",()=>{
  const rows=[
    row("codex",null,6000,{average:3,peak:65}),row("gemini",null,5000,{average:6,peak:7}),
    row(null,"project",6000,{average:8,peak:66},"app"),row(null,"?",2000),
    row("codex","project",6000),row("gemini","project",5000),row("codex","?",2000),
  ];
  const projects=usageGroups(rows,"projects","time","average");
  assert.deepEqual(projects.map(group=>group.id),["project","?"]);
  assert.equal(projects[0].row.runningMs,6000);
  assert.equal(projects[0].row.metrics.cpu.peak,66);
  assert.deepEqual(projects[0].children.map(r=>r.toolId),["codex","gemini"]);
  const tools=usageGroups(rows,"tools","cpu","average");
  assert.deepEqual(tools.map(group=>group.id),["gemini","codex"]);
  assert.deepEqual(tools[1].children.map(r=>r.projectId),["project","?"]);
  assert.equal(usageGroups(rows,"tools","cpu","peak")[0].id,"codex");
  assert.deepEqual(usageGroups([],"projects","time","peak"),[]);
});

test("missing counters sort below zero and duplicate folder labels remain distinguishable",()=>{
  const rows=[row(null,"abc123",4000,null,"client"),row(null,"def456",500,{average:0,peak:0},"client"),
    row(null,"?",2000),row(null,"app789",3000,null,"Unassigned")];
  assert.equal(usageGroups(rows,"projects","cpu","average")[0].id,"def456");
  const labels=projectLabels(rows,"Unassigned");
  assert.equal(labels.get("?"),"Unassigned");
  assert.equal(new Set(labels.values()).size,4);
  assert.equal(labels.get("abc123"),"client · abc123");
});
