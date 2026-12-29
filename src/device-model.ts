import type { GpuReading, ProcessRow } from "./workspace-model";

// Keep this order aligned with the native preview. An unrecognized error
// cannot prove that any checks were completed.
const reviewStages=["device","tools","idle","registration","files","listing","recheck","approval"] as const;
export function reviewChecks(failed?:string) {
  const stop=failed===undefined ? reviewStages.length : reviewStages.findIndex(stage=>stage===failed);
  return reviewStages.map((stage,index)=>({
    stage, status:index<stop ? "passed" as const : index===stop ? "failed" as const : "pending" as const,
  }));
}

export interface DeviceUsage {
  logical:string;
  allocated:string|null;
  snapshots:string;
  partial:boolean;
}
export interface VirtualDevice {
  id:string;
  avdId?:string|null;
  descriptor?:string|null;
  platform:"Android"|"Apple";
  name:string;
  runtime:string;
  path:string;
  capacity:string|null;
  booted:boolean|null;
  disk:DeviceUsage|null;
}
export interface DeviceInventory {
  devices:VirtualDevice[];
  locations?:{path:string;status:"ready"|"duplicate"|"empty"|"unsafe"|"excluded"|"unavailable"}[];
  images:{name:string;path:string|null;disk:DeviceUsage|null}[];
  duplicates:number;
  skipped:number;
}
export interface DeviceSample {
  processes:ProcessRow[];
  memoryTotal:string;
  deviceGroups?:{id:string;pids:number[];gpu:GpuReading}[];
}

interface Reading {
  cpu:number|null;
  memory:string|null;
  gpu:GpuReading;
  count:number;
}

export function matchDevices(devices:VirtualDevice[], sample:DeviceSample|null) {
  if(!sample?.deviceGroups)return null;
  const configured=new Set<string>(), ambiguous=new Set<string>();
  for(const {id} of devices) {
    if(configured.has(id))ambiguous.add(id);
    configured.add(id);
  }
  const processes=new Map(sample.processes.map(p=>[p.pid,p]));
  const readings=new Map<string,Reading>();
  let unmatched=0;
  for(const {id,pids,gpu} of sample.deviceGroups) {
    if(!configured.has(id)||ambiguous.has(id)){unmatched++;continue;}
    const members=[...new Set(pids)].map(pid=>processes.get(pid));
    if(!members.length||members.some(p=>!p)){unmatched++;continue;}
    const cpu=members.some(p=>p?.cpuPercent==null)?null:
      Math.min(100,members.reduce((sum,p)=>sum+(p?.cpuPercent??0),0));
    const memory=members.some(p=>p?.memoryBytes==null)?null:
      members.reduce((sum,p)=>sum+BigInt(p!.memoryBytes!),0n).toString();
    readings.set(id,{cpu,memory,gpu,count:members.length});
  }
  return {readings,unmatched,ambiguous};
}

export function deviceDisplayOrder<T extends {device:VirtualDevice}>(rows:readonly T[],readings:ReadonlyMap<string,Reading>|null) {
  const rank=({device}:T)=>readings?.has(device.id)?0:device.booted?1:2;
  // Stable sorting keeps the inventory order within each tier, even after a stop.
  return [...rows].sort((a,b)=>rank(a)-rank(b));
}

export function savedAvdLocations(value:string|null):string[] {
  if(!value)return [];
  const paths:unknown=JSON.parse(value);
  if(!Array.isArray(paths)||paths.some(p=>typeof p!=="string"||!p.trim()))throw new TypeError();
  return [...new Set<string>(paths)];
}

// A missing location may still occupy space. Preserve the measured lower bound.
export function totalAllocated(items:{disk:DeviceUsage|null}[]) {
  let bytes=0n,known=false,partial=false;
  for(const {disk} of items) {
    if(disk?.allocated==null){partial=true;continue;}
    partial ||= disk.partial;
    bytes+=BigInt(disk.allocated);
    known=true;
  }
  return known?{bytes:bytes.toString(),partial}:null;
}
