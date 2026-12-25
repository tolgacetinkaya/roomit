import test from "node:test";
import assert from "node:assert/strict";
import {storageSpikes,thresholdMb} from "../src/storage-spikes.ts";

const Gi=1_000_000_000n;
const root=(tool,path,a,b)=>({tool,path,before:String(a),after:String(b)});
const project=(tool,delta,kind="project")=>({tool,delta:String(delta),owner:{kind,project:"example"},count:2});
function report(){
  return {scope:"ai",status:"completed",totalSizeComplete:true,scannedAtMs:200,
    growth:{previousMs:100,netBytes:String(7n*Gi),aiRoots:[
      root("Codex","a",0,8n*Gi),root("Codex","b",3n*Gi,Gi),
      root("Ollama","c",2n**60n,2n**60n+Gi)],
      sessions:{previousMs:100,incomplete:false,groups:[project("codex",8n*Gi)]}}};
}

test("root, folder and project evidence are not added to scan growth",()=>{
  const actual=storageSpikes(report(),1000);
  assert.equal(actual.net,7n*Gi);
  assert.deepEqual(actual.rows.map(r=>r.tool),["Codex","Ollama"]);
  const [codex,ollama]=actual.rows;
  assert.equal(codex.after-codex.before,6n*Gi);
  assert.equal(codex.peak,8n*Gi);
  assert.equal(codex.projects.length,1);
  assert.equal(ollama.after-ollama.before,Gi);
  assert.equal(storageSpikes(report(),10000).rows.length,0);
  assert.equal(thresholdMb("0"),1000);
  assert.equal(thresholdMb(null),1000);
  assert.equal(thresholdMb("500"),500);
});

test("partial, first, cancelled, old and mismatched reports cannot create spikes",()=>{
  for(const patch of [{scope:"computer"},{status:"limited"},{status:"cancelled"},{resultsTruncated:true},
    {totalSizeComplete:false},{scannedAtMs:99},{growth:null}]){
    assert.equal(storageSpikes({...report(),...patch},100),null);
  }
  for(const patch of [{netBytes:"31"},{netBytes:null},{previousMs:null},{aiRoots:undefined}]){
    const data=report(); Object.assign(data.growth,patch);
    assert.equal(storageSpikes(data,100),null);
  }
});

test("a growing project remains visible during a net decrease with matching session coverage only",()=>{
  const data=report(),g=data.growth;
  g.aiRoots=[root("Codex","a",9n*Gi,8n*Gi)];
  g.netBytes=String(-Gi);
  g.sessions.groups.push(project("codex",9n*Gi,"reclassified"),project("opencode",12n*Gi));
  const {rows}=storageSpikes(data,5000);
  assert.equal(rows[0].projects.length,1);
  assert.equal(rows[0].peak,8n*Gi);
  g.sessions.previousMs=80;
  assert.equal(storageSpikes(data,5000).rows.length,0);
  g.sessions.previousMs=100;
  g.sessions.incomplete=true;
  assert.equal(storageSpikes(data,5000).rows.length,0);
});

test("multiple small folders can trigger a tool spike, unmatched sessions keep their status",()=>{
  const data=report(),g=data.growth;
  g.aiRoots=[root("Claude Code","a",0,Gi/2n),root("Claude Code","b",0,Gi/2n)];
  g.netBytes=String(Gi);
  g.sessions.groups=[project("claude-code",Gi/2n,"unmatched")];
  const {rows}=storageSpikes(data,1000);
  assert.equal(rows[0].peak,Gi);
  assert.equal(rows[0].projects[0].owner.kind,"unmatched");
});
