import type {Bucket,Metric} from "./history-model";

export type UsagePeriod = 1|7|30;
export type Grouping = "tools"|"projects";
export type Measure = "average"|"peak";
export type Sort = "time"|Metric;
export interface UsageRow {
  toolId:string|null;
  projectId:string|null;
  projectName:string|null;
  runningMs:number;
  dailyMs:(number|null)[];
  lastSeenMs:number;
  metrics:Bucket;
}
export interface UsageReport {
  samples:number;
  monitoredMs:number;
  total:UsageRow|null;
  rows:UsageRow[];
}

// Calendar boundaries follow the user's current time zone, including DST.
export function usageDays(count:UsagePeriod, now:number) {
  const date=new Date(now);
  return Array.from({length:count},(_,i)=>
    new Date(date.getFullYear(),date.getMonth(),date.getDate()-count+1+i).getTime());
}

export function usageGroups(rows:UsageRow[],grouping:Grouping,sort:Sort,measure:Measure) {
  // Parent totals were measured at sample time. Adding child durations or
  // peaks here would double-count parallel tools and independent GPU engines.
  const parents:UsageRow[]=[];
  const children=new Map<string,UsageRow[]>();
  const key=(row:UsageRow)=>grouping==="tools"?row.toolId:row.projectId;
  const score=(row:UsageRow)=>sort==="time"?row.runningMs:row.metrics[sort]?.[measure]??-1;
  const compare=(a:UsageRow,b:UsageRow)=>score(b)-score(a)||b.runningMs-a.runningMs||
    (a.toolId??a.projectId??"").localeCompare(b.toolId??b.projectId??"");
  for(const row of rows) {
    const id=key(row);
    if(!id) continue;
    if(row.toolId&&row.projectId) {
      const list=children.get(id)??[];
      list.push(row);
      children.set(id,list);
    } else parents.push(row);
  }
  return parents.sort(compare).map(row=>{
    const id=key(row)!;
    return {id,row,children:(children.get(id)??[]).sort(compare)};
  });
}

export function projectLabels(rows:Pick<UsageRow,"projectId"|"projectName">[],unknown:string) {
  const labels=new Map<string,string>();
  const seen=new Set<string>([unknown]),duplicates=new Set<string>();
  for(const {projectId,projectName} of rows) {
    if(!projectId||labels.has(projectId)) continue;
    if(projectName) {
      if(seen.has(projectName)) duplicates.add(projectName);
      seen.add(projectName);
    }
    labels.set(projectId,projectName||unknown);
  }
  for(const [id,label] of labels) {
    if(id!=="?"&&duplicates.has(label)) labels.set(id,label+" · "+id.slice(0,6));
  }
  return labels;
}
