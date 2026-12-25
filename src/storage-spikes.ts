import type {ComparedRoot, InspectionReport, SessionGroup} from "./report";
import {sessionCopy} from "./locales/en-sessions.ts";

export const thresholds = [100, 500, 1000, 5000, 10000];
export function thresholdMb(value:string|null) {
  return thresholds.includes(Number(value)) ? Number(value) : 1000;
}

export interface Spike {
  tool:string;
  before:bigint;
  after:bigint;
  peak:bigint;
  roots:(ComparedRoot & {delta:bigint})[];
  projects:SessionGroup[];
}

const maximum = (a:bigint,b:bigint)=> a>b?a:b;
const descending = (a:bigint,b:bigint)=> a>b?-1:a<b?1:0;

export function storageSpikes(report:InspectionReport, minimumMb:number) {
  const growth=report.growth, at=report.scannedAtMs;
  if(report.scope!=="ai" || report.status!=="completed" || !report.totalSizeComplete ||
    report.resultsTruncated || !at || !growth?.previousMs || growth.previousMs>=at ||
    growth.netBytes==null || !growth.aiRoots?.length) return null;
  const minimum=BigInt(thresholdMb(String(minimumMb)))*1_000_000n;
  const tools=new Map<string,Spike>();
  let net=0n;
  for(const root of growth.aiRoots) {
    const before=BigInt(root.before), after=BigInt(root.after), delta=after-before;
    const row:Spike=tools.get(root.tool)??{tool:root.tool,before:0n,after:0n,peak:0n,roots:[],projects:[]};
    row.before+=before;
    row.after+=after;
    net+=delta;
    row.peak=maximum(row.peak,delta);
    if(delta) row.roots.push({...root,delta});
    tools.set(root.tool,row);
  }
  if(net!==BigInt(growth.netBytes)) return null;
  // Storage and session histories can have different last complete scans.
  const sessions=growth.sessions;
  const aligned=!!sessions && !sessions.incomplete && sessions.previousMs===growth.previousMs;
  if(aligned) {
    for(const group of sessions.groups) {
      if(group.tool==="opencode" || group.owner.kind==="reclassified" || !group.count) continue;
      const row=tools.get(sessionCopy.tools[group.tool??"codex"]);
      const change=BigInt(group.delta);
      if(!row || change<=0n) continue;
      row.projects.push(group);
      row.peak=maximum(row.peak,change);
    }
  }
  const rows=Array.from(tools.values()).filter(row=>{
    // A shrinking cache can offset a project spike. Never add the two views.
    row.peak=maximum(row.peak,row.after-row.before);
    if(row.peak<minimum) return false;
    row.roots.sort((a,b)=>descending(a.delta,b.delta));
    row.projects.sort((a,b)=>descending(BigInt(a.delta),BigInt(b.delta)));
    return true;
  }).sort((a,b)=>descending(a.peak,b.peak)||a.tool.localeCompare(b.tool));
  return {rows,net,minimum,from:growth.previousMs,to:at,aligned};
}
