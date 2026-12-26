import test from "node:test";
import assert from "node:assert/strict";
import {reportSlot,selectionSlot,workspaceSlot} from "../src/scan-slots.ts";

test("a selected Demo folder never supplies the computer AI summary",()=>{
  const selected=reportSlot({scope:"recursive",root:"D:/Demo/.codex"});
  assert.equal(selected,"folder");
  for(const present of [true,false]){
    assert.equal(workspaceSlot("control",selected,present),"ai");
    assert.equal(workspaceSlot("tools",selected,present),"ai");
    assert.equal(workspaceSlot("ai",selected,present),"folder");
  }
});
test("tool, all locations, folder, and drive histories stay distinct",()=>{
  for(const [mode,tool,slot] of [["folder","","folder"],["ai","","ai"],["ai","codex","tool"],["disk","","device"],["computer","","device"]]){
    assert.equal(selectionSlot(mode,tool),slot);
    assert.equal(reportSlot({scope:mode==="folder"?"recursive":mode,aiToolId:tool}),slot);
  }
  assert.equal(workspaceSlot("control","tool",true),"ai");
  assert.equal(workspaceSlot("tools","tool",true),"tool");
});
