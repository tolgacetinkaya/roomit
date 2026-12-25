export type Period = "hour" | "day" | "week";
export const metrics = ["cpu","ram","gpu","download","upload"] as const;
export type Metric = typeof metrics[number];
export interface Statistic {
  average:number;
  peak:number;
  count:number;
  partial:boolean;
}
export type Bucket = Record<Metric,Statistic|null> & {samples:number};
export interface HistoryResult {
  toolIds:string[];
  buckets:Bucket[];
}

const minute = 60_000;
const hour = minute * 60;

// Include the current, unfinished interval. Elapsed hours stay distinct across
// a clock change, while calendar days start at local midnight even across DST.
export function boundaries(period:Period,now:number) {
  const current = Math.floor(now/minute)*minute;
  const time = new Date(current);
  const starts:number[]=[];
  if(period==="week") {
    for(let i=6;i>=0;i--) {
      starts.push(new Date(time.getFullYear(),time.getMonth(),time.getDate()-i).getTime());
    }
  } else if(period==="day") {
    const start = current-time.getMinutes()*minute;
    for(let i=23;i>=0;i--) starts.push(start-i*hour);
  } else {
    for(let i=59;i>=0;i--) starts.push(current-i*minute);
  }
  return [...starts,current+minute];
}

// Use actual observed counts for each metric. A minute of readings must not
// carry the same weight as an hour, and unavailable counters are never zeroes.
export function summarize(buckets:Bucket[]):Bucket {
  const summary:Bucket={samples:0,cpu:null,ram:null,gpu:null,download:null,upload:null};
  for(const bucket of buckets) {
    summary.samples+=bucket.samples;
    for(const key of metrics) {
      const stat=bucket[key];
      if(!stat?.count) continue;
      const sum=summary[key]??{average:0,peak:0,count:0,partial:false};
      sum.average+=stat.average*stat.count;
      sum.peak=Math.max(sum.peak,stat.peak);
      sum.count+=stat.count;
      sum.partial ||= stat.partial;
      summary[key]=sum;
    }
  }
  for(const key of metrics) {
    const stat=summary[key];
    if(stat) {
      stat.average/=stat.count;
      stat.partial ||= stat.count<summary.samples;
    }
  }
  return summary;
}

export function scale(key:Metric,summary:Bucket) {
  if(key==="cpu"||key==="gpu") return 100;
  if(key==="ram") return Math.max(1,summary.ram?.peak??0);
  return Math.max(1,summary.download?.peak??0,summary.upload?.peak??0);
}
