export const macTelemetry = typeof navigator !== "undefined" && /Mac/i.test(navigator.platform);
export const telemetryCopy = {
  shared: (value:string) => "GPU shared memory · " + value + " · device total",
  macGpu: "Estimated from Apple GPU queue time. Parallel queues may overlap. Missing samples stay unavailable.",
  vram: "VRAM",
  tcp: "TCP · partial",
  unknown: "Unavailable",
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
