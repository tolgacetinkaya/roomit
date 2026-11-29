import type { Project, ProjectGit } from "./report";
import type { Workspace } from "./project-context";

export function reviewCutoff(scannedAtMs: number | undefined, months: number): number | null {
  if (!scannedAtMs || !Number.isSafeInteger(months) || months < 1) return null;
  const date = new Date(scannedAtMs);
  const day = date.getUTCDate();
  date.setUTCDate(1);
  date.setUTCMonth(date.getUTCMonth() - months + 1, 0);
  date.setUTCDate(Math.min(day, date.getUTCDate()));
  return Number.isFinite(date.getTime()) ? date.getTime() / 1000 : null;
}

export function projectReview(project: Project | undefined, git: ProjectGit | undefined, workspace: Workspace | undefined, cutoff: number | null) {
  const repository = git?.state === "repository" ? git : undefined;
  const signals = [
    ["session", workspace?.lastUsed], ["checkout", repository?.localCheckoutTime],
    ["file", project?.lastFileChangeTime], ["created", project?.directoryCreatedTime],
    ["commit", repository?.lastCommitTime],
  ] as const;
  let latest: {kind: typeof signals[number][0]; time: number} | null = null;
  for (const [kind, time] of signals) {
    if (typeof time === "number" && Number.isFinite(time) && time > 0 && (!latest || time > latest.time)) latest = {kind, time};
  }
  if (workspace?.running.length) return {state: "open", latest} as const;
  if (repository?.dirty) return {state: "changes", latest} as const;
  if (latest && cutoff !== null && latest.time > cutoff) return {state: "recent", latest} as const;
  if (!latest || cutoff === null || !project?.fileActivityComplete || !git || git.state === "unavailable" ||
      repository?.dirty === null || !(repository?.localCheckoutTime || project.directoryCreatedTime)) {
    return {state: "unknown", latest} as const;
  }
  return {state: "review", latest} as const;
}
