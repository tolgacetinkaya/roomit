import test from "node:test";
import assert from "node:assert/strict";
import {modelOwners} from "../src/model-owners.ts";

test("inventory respects explicit owners and keeps nested locations distinct", () => {
  const owners = modelOwners({
    aiRootOwners: {"D:\\AI\\": "Ollama", "D:/AI/weights": "LM Studio"},
    findings: [
      {kind:"directory", category:"aiModels", path:"d:/ai", tool:"Other"},
      {kind:"directory", category:"aiUserData", path:"/AI/A", tool:"Claude"},
      {kind:"directory", category:"aiUserData", path:"/AI/a", tool:"Codex"},
      {kind:"file", category:"aiSettings", path:"/AI/file", tool:"Gemini"},
      {kind:"directory", category:"dependencies", path:"/project", tool:"npm"},
    ],
  });
  assert.deepEqual(owners, {"d:/ai":"Ollama","d:/ai/weights":"LM Studio","/AI/A":"Claude","/AI/a":"Codex"});
});

test("an unclassified folder has no inferred model owner", () => {
  assert.deepEqual(modelOwners({findings: []}), {});
});
