import {pathKey} from "./groups.ts";
import type {InspectionReport} from "./report";

// Explicitly assigned data folders override inferred owners at the same path.
export function modelOwners(report:Pick<InspectionReport, "aiRootOwners" | "findings">) {
  const owners = new Map<string, string>();
  for (const finding of report.findings) {
    if (finding.kind === "directory" && finding.category.startsWith("ai")) {
      owners.set(pathKey(finding.path), finding.tool);
    }
  }
  for (const [path, tool] of Object.entries(report.aiRootOwners ?? {})) {
    owners.set(pathKey(path), tool);
  }
  return Object.fromEntries(owners);
}
