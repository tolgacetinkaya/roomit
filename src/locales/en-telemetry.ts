export const macTelemetry = typeof navigator !== "undefined" && /Mac/i.test(navigator.platform);
export const telemetryCopy = {
  remainingRam:"Est. remaining",
  macRamHint:"Estimated remaining RAM is system total minus reported usage. It includes no swap and can differ from Cached Files in Activity Monitor.",
  shared: (value:string) => "GPU shared memory · " + value + " · device total",
  macGpu: "Estimated from Apple GPU queue time. Parallel queues may overlap. Missing samples stay unavailable.",
  vram: "VRAM",
  tcp: "TCP · partial",
  unknown: "Unavailable",
  partial: (value:string)=>"≥ "+value+" · partial",
  processCoverage: (n:number,total:number)=>n+" of "+total+" processes measured. ",
  ramHint:"Sum of resident memory (Windows working set). Shared pages may count in more than one process. Task Manager may show private working set at a different sample time.",
  cpuHint:"CPU share of the whole device. A stable process identity and two samples are required.",
  processHint:"Expand a group to see the included processes and PIDs. RAM sums resident memory and can include shared pages. Partial totals cover measured processes only.",
  noRates: "Speed unavailable",
  byVram: "VRAM: high to low",
  byTcp: "Most TCP connections",
  vramHint: macTelemetry
    ? "Apple silicon shares memory between the CPU and GPU. The driver reports device-wide usage where available. Do not add it to RAM."
    : "Windows reports dedicated GPU allocations by process. Shared allocations may count more than once. ≥ indicates incomplete coverage.",
  tcpHint: macTelemetry
    ? "Established TCP connections observed by nettop. Rates require two samples for the same connection. UDP and short-lived traffic may be missed."
    : "Established IPv4 and IPv6 TCP connections include local traffic. Rates cover only sampled connections with active Windows counters. UDP and short-lived traffic may be missed.",
  count: (n:number)=>n===1?"1 connection":n+" connections",
  coverage: (n:number,total:number)=>n+" of "+total+" connections measured",
} as const;
