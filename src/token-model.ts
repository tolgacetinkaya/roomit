export const categories=["input","output","cacheRead","cacheWrite"] as const;
type TokenCounts=Record<typeof categories[number],number>;
export type Axis="projects"|"tools"|"models";
export type CalendarPeriod="day"|"week"|"month";
export interface TokenRange {start:string;end:string}
export interface TokenRow {
  day:string|null;
  toolId:string;
  projectId:string|null;
  projectName:string|null;
  model:string|null;
  usage:TokenCounts;
}
interface Coverage {files:number; skipped:number; partial:boolean}
export interface TokenReport {scannedAtMs:number; codex:Coverage; claude:Coverage; rows:TokenRow[]}
export interface Amount {usage:TokenCounts; tokens:number}
type Entry=Omit<TokenRow,"day"> & Amount;
interface TokenGroup extends Amount {id:string; entries:Entry[]}

export function localToday(date=new Date()) {
  return [date.getFullYear(),date.getMonth()+1,date.getDate()].map(n=>String(n).padStart(2,"0")).join("-");
}

// Dates are already local calendar labels. Use UTC arithmetic on the labels
// so a daylight-saving transition never adds or removes a day.
export function calendarRange(period:CalendarPeriod,anchor:string,step=0):TokenRange {
  const start=new Date(anchor+"T00:00:00Z");
  if(period==="month")start.setUTCMonth(start.getUTCMonth()+step,1);
  else if(period==="week")start.setUTCDate(start.getUTCDate()-(start.getUTCDay()+6)%7+7*step);
  else start.setUTCDate(start.getUTCDate()+step);
  const end=new Date(start);
  if(period==="month")end.setUTCMonth(end.getUTCMonth()+1,0);
  if(period==="week")end.setUTCDate(end.getUTCDate()+6);
  return {start:start.toISOString().slice(0,10),end:end.toISOString().slice(0,10)};
}

const compact=new Intl.NumberFormat("en-US",{notation:"compact",maximumFractionDigits:2});
const full=new Intl.NumberFormat("en-US");
const percent=new Intl.NumberFormat("en-US",{style:"percent",maximumFractionDigits:1});

export function formatTokens(tokens:number,exact=false) {
  return (exact?full:compact).format(tokens);
}

export function formatShare(tokens:number,total:number) {
  if(!total)return "—";
  const fraction=tokens/total;
  if(fraction>0&&fraction<0.001)return "<0.1%";
  if(fraction>0.999&&fraction<1)return ">99.9%";
  return percent.format(fraction);
}

function blank():Amount {
  return {usage:{input:0,output:0,cacheRead:0,cacheWrite:0},tokens:0};
}

function add(to:Amount,part:Amount) {
  to.tokens+=part.tokens;
  for(const key of categories)to.usage[key]+=part.usage[key];
}

export function tokenGroups(rows:TokenRow[],axis:Axis,range?:TokenRange) {
  const total=blank();
  const groups=new Map<string,TokenGroup>();
  const entries=new Map<string,Entry>();
  let undated=0;
  for(const row of rows) {
    const tokens=categories.reduce((n,k)=>n+row.usage[k],0);
    if(!tokens)continue;
    if(!row.day)undated+=tokens;
    if(range&&(!row.day||row.day<range.start||row.day>range.end))continue;
    const amount={usage:row.usage,tokens};
    add(total,amount);
    const key=JSON.stringify([row.toolId,row.projectId,row.model]);
    let entry=entries.get(key);
    if(!entry) {
      const {toolId,projectId,projectName,model}=row;
      entry={toolId,projectId,projectName,model,...blank()};
      entries.set(key,entry);
    }
    add(entry,amount);
  }
  for(const row of entries.values()) {
    const id=axis==="tools"?row.toolId:axis==="projects"?row.projectId??"?":row.model??"?";
    const group:TokenGroup=groups.get(id)??{...blank(),id,entries:[]};
    add(group,row);
    group.entries.push(row);
    groups.set(id,group);
  }
  return {total,undated,groups:[...groups.values()].sort((a,b)=>b.tokens-a.tokens||a.id.localeCompare(b.id))};
}
