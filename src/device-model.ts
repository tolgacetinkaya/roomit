import type { GpuReading, ProcessRow } from "./workspace-model";

export interface DeviceUsage {
  logical:string;
  allocated:string|null;
  snapshots:string;
  partial:boolean;
}
export interface VirtualDevice {
  id:string;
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
  memory:string;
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
    const memory=members.reduce((sum,p)=>sum+BigInt(p!.memoryBytes),0n).toString();
    readings.set(id,{cpu,memory,gpu,count:members.length});
  }
  return {readings,unmatched,ambiguous};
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
