import assert from "node:assert/strict";
import test from "node:test";
import {groupWorktrees} from "../src/worktree-model.ts";

function tree(project,path,bytes,tool=null,usedBy=[]) {
  return {project,path,tool,usedBy,bytes,allocated:"4096",partial:false};
}

test("worktree projects use full paths and sort exact logical totals largest first",()=>{
  const groups=groupWorktrees([
    tree("D:/first/web","D:/wt/small","1"),
    tree("D:/second/web","D:/wt/mid","9007199254740992"),
    tree("d:\\First\\web","D:/wt/large","9007199254740992","Codex"),
  ],"");
  assert.deepEqual(groups.map(g=>g.project),["D:/first/web","D:/second/web"]);
  assert.deepEqual(groups.map(g=>g.title),["first/web","second/web"]);
  assert.equal(groups[0].bytes,9007199254740993n);
  assert.equal(groups[0].allocated,8192n);
  assert.deepEqual(groups[0].rows.map(r=>r.path),["D:/wt/large","D:/wt/small"]);
});

test("per-tool subtotals count a checkout once even when several tools used it",()=>{
  const [first,second]=groupWorktrees([
    tree("D:/src/demo","D:/wt/a","17","Codex",["Claude Code"]),
    tree("D:/src/demo","D:/wt/b","23","Codex"),
    tree("D:/src/demo","D:/wt/c","12",null,["Codex"]),
    tree("E:/src/demo","E:/wt/a","4","Cursor"),
  ],"");
  assert.notEqual(first.title,second.title);
  assert.equal(first.owners.get("Codex").bytes,40n);
  assert.equal(first.owners.get(null).bytes,12n);
  assert.equal(first.owners.size,2);
  assert.equal(first.bytes,52n);
});

test("activity never implies creation, and a missing allocation stays unknown",()=>{
  const rows=[
    {...tree("/src/web","/wt/one","20",null,["Codex","Claude Code"]),partial:true,allocated:null},
    tree("/src/web","/wt/two","10","Cursor"),
  ];
  const [all]=groupWorktrees(rows,"web");
  assert.equal(all.partial,true);
  assert.equal(all.bytes,30n);
  assert.equal(all.allocated,null);
  const [recent]=groupWorktrees(rows,"  claUDE ");
  assert.equal(recent.rows[0].tool,null);
  assert.equal(recent.bytes,20n);
  assert.equal(groupWorktrees(rows,"cursor")[0].bytes,10n);
  assert.equal(groupWorktrees(rows,"wt/two")[0].partial,false);
  assert.deepEqual(groupWorktrees(rows,"none"),[]);
});
