export interface AgentSample {
  sampledAtMs: number;
  processes: {pid?:number; toolId?: string | null; cpuPercent: number | null; memoryBytes: string | null}[];
}
export interface Period {
  tool: string;
  first: number;
  last: number;
  peakCpu: number | null;
  peakRam: number | null;
}

export interface ActivityHistory { at: number; periods: Period[] }

export function activityPeriods(history: ActivityHistory, sample: AgentSample): ActivityHistory {
  const now = sample.sampledAtMs;
  if (!Number.isFinite(now) || now <= history.at) return history;
  const byTool = new Map<string, {cpu: number | null; ram: number | null}>();
  const seen = new Set<number>();
  for (const proc of sample.processes) {
    if (!proc.toolId || (proc.pid!==undefined && seen.has(proc.pid))) continue;
    if (proc.pid!==undefined) seen.add(proc.pid);
    const current = byTool.get(proc.toolId) ?? {cpu:0, ram:0};
    current.ram = current.ram===null || proc.memoryBytes==null ? null : current.ram+Number(proc.memoryBytes);
    current.cpu = current.cpu === null || proc.cpuPercent === null ? null : current.cpu + proc.cpuPercent;
    byTool.set(proc.toolId, current);
  }
  const result: Period[] = [];
  const previous = history.periods.filter(row => row.last >= now - 6000 && row.last === history.at);
  for (const [tool, group] of byTool) {
    const prior = previous.find(row => row.tool === tool);
    const cpu = group.cpu === null ? null : Math.min(group.cpu, 100);
    result.push({
      tool, first: prior?.first ?? now, last: now,
      peakCpu: cpu === null ? prior?.peakCpu ?? null : Math.max(cpu, prior?.peakCpu ?? 0),
      peakRam: group.ram===null ? prior?.peakRam ?? null : Math.max(group.ram, prior?.peakRam ?? 0),
    });
  }
  result.sort((a,b) => (b.peakRam??-1) - (a.peakRam??-1));
  const earlier = history.periods.filter(row => !result.some(next => next.tool === row.tool && next.first === row.first));
  return {at:now, periods:[...result, ...earlier].slice(0, 120)};
}
