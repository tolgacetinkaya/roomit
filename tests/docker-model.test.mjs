import test from "node:test";
import assert from "node:assert/strict";
import {dockerBytes,sortedContainers} from "../src/docker-model.ts";

test("Docker disk and RAM units sort accurately without estimating unknown bytes",()=>{
  assert.equal(dockerBytes("1.3GB"),1300000000);
  assert.equal(dockerBytes("1.5GiB"),1610612736);
  assert.equal(dockerBytes("64kB"),64000);
  assert.equal(dockerBytes("512B"),512);
  assert.equal(dockerBytes("0B"),0);
  assert.equal(dockerBytes("N/A"),null);
  assert.equal(dockerBytes(null),null);
});

test("container filters preserve CPU above 100% and distinguish a GPU request from measured zero",()=>{
  const rows=[
    {name:"gpu-runner",id:"123",cpu:0,memory:"2GiB",gpu:null,gpuRequested:true},
    {name:"api",id:"abc",cpu:163,memory:"900MiB",gpu:0},
    {name:"worker",id:"f01",cpu:9,memory:"12MiB",gpu:54},
  ];
  const ids=(sort,q="")=>sortedContainers(rows,q,sort).map(r=>r.id);
  assert.deepEqual(ids("cpu"),["abc","f01","123"]);
  assert.deepEqual(ids("ram"),["123","abc","f01"]);
  assert.deepEqual(ids("gpu"),["f01","abc","123"]);
  assert.deepEqual(ids("name","RUNNER"),["123"]);
  assert.deepEqual(ids("name","F01"),["f01"]);
  assert.equal(rows[0].id,"123");
});
