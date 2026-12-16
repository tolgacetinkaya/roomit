export const workspacePages = {
  control: { title: "AI control center", description: "" },
  tools: { title: "Your AI tools", description: "" },
  activity: { title: "Live resources", description: "" },
  ai: { title: "AI storage map", description: "" },
  overview: { title: "Overview", description: "" },
  projects: { title: "Projects", description: "" },
  largest: { title: "Large items", description: "" },
  details: { title: "Scan details", description: "" },
} as const;

export const inspectionCopy = {
  chooseScope: "Choose scan scope",
  empty: {
    overview: "Choose a folder or disk to see what takes up space.",
    largest: "Scan a folder or disk to rank its files and folders by size.",
    details: "After a scan, you can check which locations were measured or skipped.",
  },
  search: {
    overview: "Find a project or tool",
    largest: "Filter files and folders",
    details: "Find a location or group",
  },
} as const;

export const scanTimeCopy = {
  label: (duration: string) => `Scan time ${duration}`,
  underOneSecond: "<1s",
} as const;
