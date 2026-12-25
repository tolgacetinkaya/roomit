import test from 'node:test';
import assert from 'node:assert/strict';
import {historyWindow, shareSummary, suggestions} from '../src/storage-review.ts';

const day = 86_400_000;
const secret = 'private-user';
const sample = () => ({
  scannedAtMs:91*day, scope:'ai', root:secret, totalSizeComplete:true, status:'completed',
  stats:{filesScanned:500, directoriesScanned:60, projectsFound:1, totalLogicalBytes:'1234567890'},
  growth:{previousMs:89*day, changes:[{location:secret, label:secret,delta:'7'}], netBytes:'-25',note:secret},
  projects:[{path:secret,nodeModules:{sizeComplete:true,logicalBytes:'5432'}}],
  modelGroups:[{bytes:'91000',paths:[secret,secret]}],
  warnings:[secret],largestEntries:[{kind:'file',sizeComplete:true,path:secret,logicalBytes:'2'}],
});

test('storage history uses scan-relative rolling windows, exact totals and available tool samples',()=>{
  const large=9007199254740993n;
  const points = [0,1,61,84,91,92].map(n=>({atMs:n*day,bytes:String(large+BigInt(n)),tools:n===84?{}:{codex:String(100-n)}}));
  for(const days of [7,30,90]) {
    assert.equal(historyWindow(points,91*day,days).delta, BigInt(days));
  }
  assert.equal(historyWindow(points,91*day,7,'codex').delta,null);
  assert.equal(historyWindow(points,91*day,30,'codex').delta,-30n);
  assert.equal(historyWindow(points,91*day,90,'missing').samples.length,0);
});

test('redacted preview only includes safe aggregates and suppresses partial deltas',()=>{
  const report = sample();
  const text = shareSummary(report);
  assert.doesNotMatch(text,/private-user/);
  assert.match(text,/1.23 GB/);
  assert.match(text,/−25 B/);
  assert.doesNotMatch(text,/5432|91000/);
  report.totalSizeComplete = false;
  assert.match(shareSummary(report),/Partial scan/);
  assert.doesNotMatch(shareSummary(report),/Net change/);
  report.stats.projectsFound = secret;
  assert.doesNotMatch(shareSummary(report),/private-user/);
});

test('recommendations link to evidence and never sum overlapping measurements',()=>{
  const report = sample();
  assert.deepEqual(suggestions(report).map(s=>s.target),['models','changes','folder']);
  assert.equal(suggestions(report)[2].path,secret);
  report.projects[0].nodeModules.sizeComplete=false;
  report.status='cancelled';
  assert.deepEqual(suggestions(report).map(s=>s.target),['details','models','changes']);
  report.status='completed';
  report.growth=null;
  report.modelGroups=[];
  assert.equal(suggestions(report)[0].path,secret);
  report.largestEntries=[];
  assert.deepEqual(suggestions(report),[]);
});
