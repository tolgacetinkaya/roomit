import test from 'node:test';
import assert from 'node:assert/strict';
import {projectReview, reviewCutoff} from '../src/project-review.ts';

const seconds = date => Date.parse(date + 'T12:00:00Z') / 1000;
const cutoff = reviewCutoff(seconds('2026-11-29') * 1000, 5);
const old = seconds('2025-01-01'), recent = seconds('2026-11-22');
const project = {lastFileChangeTime:old, directoryCreatedTime:old, fileActivityComplete:true};
const git = {state:'repository', dirty:false, lastCommitTime:old, localCheckoutTime:old};

test('review uses calendar months relative to the saved scan, including month-end and the exact boundary', () => {
  assert.equal(cutoff, seconds('2026-06-29'));
  assert.equal(reviewCutoff(seconds('2024-03-31') * 1000, 1), seconds('2024-02-29'));
  assert.equal(projectReview({...project,lastFileChangeTime:cutoff}, git, undefined, cutoff).state, 'review');
  assert.equal(projectReview({...project,lastFileChangeTime:cutoff+1}, git, undefined, cutoff).state, 'recent');
  for (const months of [0, -1, 1.5, NaN]) assert.equal(reviewCutoff(Date.now(), months), null);
});

test('old upstream commits do not mask a fresh clone, extraction, edit or known session', () => {
  for (const [p,g,w,signal] of [
    [project,{...git,localCheckoutTime:recent},undefined,'checkout'],
    [{...project,directoryCreatedTime:recent},{state:'noRepository'},undefined,'created'],
    [{...project,lastFileChangeTime:recent},git,undefined,'file'],
    [project,git,{running:[],lastUsed:recent},'session'],
  ]) {
    const result = projectReview(p,g,w,cutoff);
    assert.equal(result.state,'recent'); assert.deepEqual(result.latest,{kind:signal,time:recent});
  }
});

test('only projects with sufficient old evidence are candidates', () => {
  assert.equal(projectReview(project,git,undefined,cutoff).state,'review');
  assert.equal(projectReview(project,{state:'noRepository'},undefined,cutoff).state,'review');
  assert.equal(projectReview(project,git,{running:['VS Code']},cutoff).state,'open');
  assert.equal(projectReview(project,{...git,dirty:true},undefined,cutoff).state,'changes');
  for (const [p,g,c] of [
    [project,git,null], [{},git,cutoff], [project,undefined,cutoff],
    [project,{...git,dirty:null},cutoff], [project,{state:'unavailable'},cutoff],
    [{...project,directoryCreatedTime:null},{...git,localCheckoutTime:null},cutoff],
    [{...project,directoryCreatedTime:null},{state:'noRepository'},cutoff],
  ]) assert.equal(projectReview(p,g,undefined,c).state,'unknown');
});
