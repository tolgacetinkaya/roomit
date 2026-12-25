export interface AgentSample {
  sampledAtMs: number;
  processes: {toolId?: string | null; cpuPercent: number | null; memoryBytes: string}[];
}
export interface Period {
  tool: string;
  first: number;
  last: number;
  peakCpu: number | null;
  peakRam: number;
}

export interface ActivityHistory { at: number; periods: Period[] }

export function activityPeriods(history: ActivityHistory, sample: AgentSample): ActivityHistory {
  const now = sample.sampledAtMs;
  if (!Number.isFinite(now) || now <= history.at) return history;
  const byTool = new Map<string, {cpu: number | null; ram: number}>();
  for (const proc of sample.processes) {
    if (!proc.toolId) continue;
    const current = byTool.get(proc.toolId) ?? {cpu:0, ram:0};
    current.ram += Number(proc.memoryBytes);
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
      peakRam: Math.max(group.ram, prior?.peakRam ?? 0),
    });
  }
  result.sort((a,b) => b.peakRam - a.peakRam);
  const earlier = history.periods.filter(row => !result.some(next => next.tool === row.tool && next.first === row.first));
  return {at:now, periods:[...result, ...earlier].slice(0, 120)};
}

export interface TokenCounts {
  input:number;
  output:number;
  cacheRead:number;
  cacheWrite:number;
}

export function estimateCost(counts: TokenCounts, rates: Partial<Record<keyof TokenCounts, number>>): number | null {
  let cost = 0;
  for (const key of Object.keys(counts) as (keyof TokenCounts)[]) {
    const rate = rates[key];
    if (!counts[key]) continue;
    if (rate === undefined || !Number.isFinite(rate) || rate < 0) return null;
    cost += counts[key] * rate / 1_000_000;
  }
  return Number.isFinite(cost) ? cost : null;
}
