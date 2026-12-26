export const agentCopy = {
  timeline: "Agent activity timeline",
  info: "Observed periods by AI tool while monitoring. Gaps over six seconds start a new period. Peaks combine recognized processes, including helpers. They cannot identify individual tasks.",
  empty: "No AI processes observed yet.",
  peak: "Peak",
  cpu: "CPU",
  ram: "RAM",
  missing: "Unknown",
  earlier: "Show earlier periods",
  counts: {input:"Input", output:"Output", cacheRead:"Cache read", cacheWrite:"Cache write"},
  title: (count:number) => count.toLocaleString("en-US") + " observed periods",
} as const;
