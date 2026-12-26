import {test} from "node:test";
import assert from "node:assert/strict";
import {calendarRange,formatShare,formatTokens,tokenGroups} from "../src/token-model.ts";

const row=(toolId,projectId,model)=>({
  day:null,toolId,projectId,projectName:projectId?"demo":null,model,
  usage:{input:1_000_000,output:500_000,cacheRead:200_000,cacheWrite:50_000},
});

test("calendar periods span Monday to Sunday, leap days and year boundaries",()=>{
  assert.deepEqual(calendarRange("week","2025-01-05"),{start:"2024-12-30",end:"2025-01-05"});
  assert.deepEqual(calendarRange("month","2024-03-31",-1),{start:"2024-02-01",end:"2024-02-29"});
  assert.deepEqual(calendarRange("day","2025-03-09",1),{start:"2025-03-10",end:"2025-03-10"});
});

test("inclusive dates aggregate each tool, project and model exactly once",()=>{
  const rows=[null,"2026-05-31","2026-06-01","2026-06-30","2026-07-01"]
    .map(day=>({...row("codex","sample","model"),day}));
  for(const axis of ["projects","tools","models"]) {
    const data=tokenGroups(rows,axis,{start:"2026-06-01",end:"2026-06-30"});
    assert.equal(data.undated,1_750_000);
    assert.equal(data.total.tokens,3_500_000);
    assert.equal(data.groups[0].entries.length,1);
    assert.equal(data.groups[0].entries[0].usage.input,2_000_000);
    assert.equal(tokenGroups(rows,axis).total.tokens,8_750_000);
  }
});

test("grouping preserves all token categories and unassigned usage",()=>{
  const rows=[row("codex","one","shared"),row("claude-code","two","shared"),row("codex",null,null)];
  for(const [axis,n] of [["projects",3],["tools",2],["models",2]]) {
    const {total,groups}=tokenGroups(rows,axis);
    assert.equal(groups.length,n);
    assert.equal(total.tokens,5_250_000);
    assert.equal(groups.reduce((sum,g)=>sum+g.tokens,0),total.tokens);
    assert.equal(formatShare(groups[0].entries[0].tokens,total.tokens),"33.3%");
  }
});

test("counts support compact and exact decimal units",()=>{
  assert.equal(formatTokens(0),"0");
  assert.equal(formatTokens(999),"999");
  assert.equal(formatTokens(12_500),"12.5K");
  assert.equal(formatTokens(3_500_000),"3.5M");
  assert.equal(formatTokens(1_000_000_000),"1B");
  assert.equal(formatTokens(3_500_000,true),"3,500,000");
});

test("small shares stay visible and missing totals have no percentage",()=>{
  assert.equal(formatShare(0,0),"—");
  assert.equal(formatShare(1,100_000),"<0.1%");
  assert.equal(formatShare(99_999,100_000),">99.9%");
  assert.equal(formatShare(100,100),"100%");
});
