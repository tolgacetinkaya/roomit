export const controlCopy = {
  live: "Live activity",
  lastScan: "Last storage scan",
  dataOnDisk: "Data on disk",
  discovered: (count: number) => `${count} ${count === 1 ? "tool" : "tools"} found`,
  dataOnly: (count: number) => `${count} with data only`,
  running: (count: number) => `${count} running now`,
  pendingDiscovery: "Checking installed tools…",
  discoveryFailed: "Tool discovery unavailable",
  processes: (count: number) => `${count} ${count === 1 ? "process" : "processes"}`,
  allTools: "View all tools",
  resources: "View live resources",
  activity: {
    live: "No AI tools are running.",
    paused: "Monitoring is paused. Resume it in Live resources.",
    unavailable: "Live measurements are unavailable.",
    waiting: "Checking which tools are running…",
  },
} as const;
