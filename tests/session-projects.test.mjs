import test from "node:test";
import assert from "node:assert/strict";
import {byProject} from "../src/session-projects.ts";

const row=(tool,project,page,bytes,delta)=>({tool,owner:{kind:"project",project},page,
  count:tool==="opencode"?0:1,families:2,bytes,delta});

test("one project spans tools without allocating the OpenCode database to each session",()=>{
  const groups=[row("codex","G:\\demo\\App",4,"9007199254740993","-100"),
    row("claude-code","g:/demo/app",2,"3","4"),row("gemini","G:/DEMO/app",7,"5","8"),
    row("opencode","G:/demo/app",6,"0","0"),row("opencode","G:/demo/other",1,"0","0")];
  const sizes=byProject(groups,false);
  assert.equal(sizes.length,2);
  assert.equal(sizes[0].value,9007199254741001n);
  assert.deepEqual(sizes[0].tools.map(g=>g.page),[4,2,7,6]);
  assert.equal(sizes[0].records,2);
  assert.equal(sizes[1].value,null);
  assert.equal(byProject(groups,true)[0].value,-88n);
});

test("separate equal folder names, legacy Codex rows, shared files and removed sessions",()=>{
  const groups=[row(undefined,"/one/app",3,"24","4"),row("gemini","/two/app",1,"12","9"),
    {...row("shared","",4,"2","1"),owner:{kind:"shared"}},
    {...row("claude-code","/old",7,"0","-6"),count:0,families:0}];
  assert.deepEqual(byProject(groups,false).map(g=>g.value),[24n,12n,2n]);
  assert.deepEqual(byProject(groups,true).map(g=>g.value),[9n,4n,1n,-6n]);
});
