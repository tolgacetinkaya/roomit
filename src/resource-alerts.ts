import { validPercent } from "./resource-history.ts";
import type { UsagePoint } from "./resource-history.ts";
import { usedPercent } from "./scan.ts";
import type { LocalDisk } from "./scan.ts";

export const metrics = ["cpu", "ram", "gpu", "disk"] as const;
export type Metric = typeof metrics[number];
export const durations = [10, 30, 60, 120, 300];
export const cooldowns = [0, 5, 15, 60];
export const diskInterval = 10_000;

export interface AlertSettings {
  rules: Record<Metric, {enabled:boolean; percent:number}>;
  duration: number;
  cooldown: number;
}

export function alertSettings(raw: string | null): AlertSettings {
  const result: AlertSettings = {
    rules: {
      cpu: {enabled:false, percent:80}, ram: {enabled:false, percent:80},
      gpu: {enabled:false, percent:80}, disk: {enabled:false, percent:90},
    },
    duration:30, cooldown:5,
  };
  if (!raw) return result;
  let parsed;
  try { parsed=JSON.parse(raw); } catch { return result; }
  if (durations.includes(parsed?.duration)) result.duration=parsed.duration;
  if (cooldowns.includes(parsed?.cooldown)) result.cooldown=parsed.cooldown;
  for (const metric of metrics) {
    const rule=parsed?.rules?.[metric];
    if (typeof rule?.enabled==="boolean" && Number.isInteger(rule.percent) && rule.percent>=1 && rule.percent<=100) {
      result.rules[metric]={enabled:rule.enabled,percent:rule.percent};
    }
  }
  return result;
}

export interface Notice {
  id:string; metric:Metric; disk?:string; at:number; percent:number; partial:boolean;
}
interface Observation {
  start:number; last:number; partial:boolean; notified:boolean;
}

export class AlertMonitor {
  private samples=new Map<string,Observation>();
  private quietUntil=new Map<string,number>();
  readonly notices=new Map<string,Notice>();
  readonly settings:AlertSettings;

  constructor(settings:AlertSettings) { this.settings=settings; }

  get needsResources() {
    const {cpu,ram,gpu}=this.settings.rules;
    return cpu.enabled || ram.enabled || gpu.enabled;
  }

  private clear(id:string) {
    this.samples.delete(id);
    this.notices.delete(id);
  }

  reset(disks:boolean) {
    for(const id of this.samples.keys()) {
      if(id.startsWith("disk:")===disks)this.clear(id);
    }
  }

  private observe(metric:Metric, at:number, value:number|null, partial=false, disk?:string) {
    const id=disk ? "disk:"+disk : metric;
    const rule=this.settings.rules[metric];
    const percent=validPercent(value);
    if(!rule.enabled || !Number.isFinite(at) || at<=0 || percent===null || percent<rule.percent) {
      this.clear(id);
      return;
    }
    const sample=this.samples.get(id);
    const maxGap=disk ? diskInterval*2 : 6000;
    if(!sample || at<sample.last || at-sample.last>maxGap || sample.partial!==partial) {
      this.notices.delete(id);
      this.samples.set(id,{start:at,last:at,partial,notified:false});
      return;
    }
    sample.last=at;
    if(sample.notified || at-sample.start<this.settings.duration*1000 || at<(this.quietUntil.get(id)??0))return;
    sample.notified=true;
    this.quietUntil.set(id,at+this.settings.cooldown*60_000);
    this.notices.set(id,{id,metric,at,percent,partial,disk});
  }

  resources(point:UsagePoint) {
    if(point.breakBefore)this.reset(false);
    this.observe("cpu",point.at,point.cpu);
    this.observe("ram",point.at,point.ram);
    this.observe("gpu",point.at,point.gpu,point.gpuPartial);
  }

  disks(at:number, disks:LocalDisk[]) {
    const connected=new Set<string>();
    for(const disk of disks) {
      if(!disk.path)continue;
      connected.add("disk:"+disk.path);
      const valid=/^\d+$/.test(disk.totalSpace) && /^\d+$/.test(disk.availableSpace)
        && BigInt(disk.availableSpace)<=BigInt(disk.totalSpace);
      this.observe("disk",at,valid?usedPercent(disk):null,false,disk.path);
    }
    for(const id of this.samples.keys()) {
      if(id.startsWith("disk:") && !connected.has(id))this.clear(id);
    }
    for(const [id,until] of this.quietUntil)if(until<=at)this.quietUntil.delete(id);
  }
}
