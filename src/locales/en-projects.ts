export const projectCopy = {
  months: "Inactivity threshold (months)",
  onlyReview: "Only show review candidates",
  summary: "Each project shows its own node_modules size. Activity uses file changes, local Git history and known workspaces. Opening files can leave no record.",
  atScan: (date: string) => `Activity assessed as of the scan on ${date}.`,
  noCandidates: "No matching projects meet this threshold.",
  status: {
    open: "Workspace open", changes: "Uncommitted changes", recent: "Recent activity recorded",
    unknown: "Activity uncertain", review: "Review candidate",
  },
  age: (months: number) => `No activity recorded for at least ${months} ${months === 1 ? "month" : "months"}`,
  signal: {session:"Last known session", checkout:"Local Git activity", file:"File modified", created:"Folder created", commit:"Project commit"},
  rescan: "Scan the project folder again to measure activity.",
};
