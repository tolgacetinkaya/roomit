import test from "node:test";
import assert from "node:assert/strict";
import { storageOwners } from "../src/tool-storage.ts";
import { groupReport } from "../src/groups.ts";

test("the unified ChatGPT card links to the existing Codex measurement without duplicating it", () => {
  const tool = {id:"chatgpt", dataPaths:[], sharesCodexStorage:true};
  const path = "/Users/demo/.codex";
  const groups = groupReport({projects:[], findings:[], aiRootOwners:{[path]:"Codex"},
    roots:[{path, status:"completed", logicalBytes:"42", sizeComplete:true}]});
  assert.deepEqual(storageOwners(tool, false), ["codex"]);
  assert.deepEqual(groups.ai.map(g => [g.id,g.logicalBytes]), [["ai:Codex","42"]]);
  assert.deepEqual(storageOwners({...tool, dataPaths:["/Users/demo/Library/Application Support/com.openai.chat"]}, false), ["chatgpt","codex"]);
  assert.deepEqual(storageOwners(tool, true), ["chatgpt","codex"]);
  assert.deepEqual(storageOwners({...tool, sharesCodexStorage:false}, false), ["chatgpt"]);
});
