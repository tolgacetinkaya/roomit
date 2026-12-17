import test from "node:test";
import assert from "node:assert/strict";
import {editorProcesses, editorStorage} from "../src/ide-model.ts";

test("live editors retain helpers without counting Docker, AI tools or unrelated runtimes",()=>{
  const rows=["Android Studio","Android Studio","Visual Studio Code","Xcode","Docker Desktop","java","Codex"].map((appName,i)=>({
    appCategory:i===5?"other":"development",appName,toolId:i===6?"codex":null,pid:i,
  }));
  assert.deepEqual(editorProcesses(rows).map(row=>row.pid),[0,1,2,3]);
});

test("editor storage ranks exact totals, marks incomplete rows and keeps shared tools separate",()=>{
  const folders=[
    {owner:"shared",bytes:"9007199254740993",partial:false},
    {owner:"Xcode",bytes:"9007199254740990",partial:false},
    {owner:"Xcode",bytes:"2",partial:true},
  ];
  const groups=editorStorage({folders,projects:[["Xcode","/team/app"],["Xcode","/team/app"],["Xcode","/demo/app"],["Visual Studio Code","/team/app"]]});
  assert.deepEqual(groups.map(row=>row.owner),["shared","Xcode","Visual Studio Code"]);
  assert.equal(groups[1].bytes,9007199254740992n);
  assert.equal(groups[1].partial,true);
  assert.equal(groups[1].projects.size,2);
  assert.equal(groups[2].folders.length,0);
  assert.deepEqual(editorStorage({folders:[],projects:[]}),[]);
});
