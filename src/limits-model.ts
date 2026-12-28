import {limitsCopy as copy} from "./locales/en-limits.ts";

export function codexDiscovery(binary:string|null|undefined,desktop:boolean) {
  const status=binary===undefined?copy.cliUnknown:binary?copy.cliFound:copy.cliMissing;
  return desktop?copy.desktop+" · "+status:status;
}

export function limitsError(reason:unknown) {
  switch(reason) {
    case "missing_cli": case "timeout": case "no_windows": case "busy":
    case "sign_in": case "launch": case "unsupported": case "protocol":
      return copy[reason];
    default:return copy.unavailable;
  }
}

export type WindowInfo={usedPercent:number|null; windowDurationMins:number|null; resetsAt:number|null};
export interface Limits {
  sampledAtMs:number;
  buckets:{id:string;primary:WindowInfo|null;secondary:WindowInfo|null}[];
}
export const refreshMs=180_000;
export const expiryMs=300_000;
export const lowThreshold=20;

export function limitState(data:Limits|null,now:number,failed:boolean) {
  if(!data||!Number.isFinite(data.sampledAtMs)||!data.buckets.length)return {stale:false,rows:[]};
  const age=now-data.sampledAtMs;
  const stale=failed||age<0||age>=expiryMs;
  const rows=data.buckets.flatMap((bucket,index)=>
    (["primary","secondary"] as const).flatMap(slot=>{
      const w=bucket[slot];
      if(!w)return [];
      const {usedPercent,windowDurationMins:minutes,resetsAt}=w;
      const reset=typeof resetsAt==="number"&&Number.isSafeInteger(resetsAt)&&resetsAt>0&&resetsAt<=253402300799?resetsAt*1000:null;
      const expired=reset!==null&&reset<=now;
      const remaining=typeof usedPercent==="number"&&usedPercent>=0&&usedPercent<=100?100-usedPercent:null;
      return [{id:bucket.id,index,slot,minutes,reset,expired,remaining,low:!stale&&!expired&&remaining!==null&&remaining<=lowThreshold}];
    }));
  return {stale,rows};
}

export function countdown(ms:number) {
  if(!Number.isFinite(ms)||ms<=0)return null;
  const mins=Math.ceil(ms/60000);
  const days=Math.floor(mins/1440),hours=Math.floor(mins/60)%24;
  return {days,hours,minutes:mins%60};
}
