import {formatBytes, formatCount, type InspectionReport, type ScanPoint} from "./report.ts";
import {reviewCopy as copy} from "./locales/en-storage-review.ts";

export function deltaText(bytes:bigint) {
  const sign = bytes > 0n ? "+" : bytes < 0n ? "−" : "";
  return sign + formatBytes(String(bytes < 0n ? -bytes : bytes));
}

export function historyWindow(points: ScanPoint[], atMs:number, days:number, tool="") {
  const after = atMs - days * 86_400_000;
  const samples = points.flatMap(point => {
    if (point.atMs < after || point.atMs > atMs) return [];
    const value = tool ? point.tools[tool] : point.bytes;
    return value == null ? [] : [{atMs:point.atMs, value:BigInt(value)}];
  });
  const delta = samples.length < 2 ? null : samples[samples.length-1].value - samples[0].value;
  return {samples, delta};
}

function complete(report:InspectionReport) {
  return report.status==="completed" && report.totalSizeComplete && !report.resultsTruncated;
}

// Build the exported text from a numeric allowlist. Never redact a raw report
// using path patterns, which would miss names embedded in notes or other fields.
export function shareSummary(report:InspectionReport) {
  const stats = report.stats;
  const finished = complete(report);
  const lines = [
    copy.heading,
    [copy.scope[report.scope], finished ? copy.complete : copy.partial].join(" · "),
    "",
    [copy.measured, formatBytes(BigInt(stats.totalLogicalBytes).toString())],
    [copy.files, formatCount(Number(stats.filesScanned))],
    [copy.folders, formatCount(Number(stats.directoriesScanned))],
    [copy.projects, formatCount(Number(stats.projectsFound))],
  ];
  if (report.modelGroups) lines.push([copy.groups, formatCount(report.modelGroups.length)]);
  const sessions = report.growth?.sessions;
  if (sessions?.files) {
    lines.push([copy.sessionFiles, formatCount(Number(sessions.files))],
      [copy.sessionSize, formatBytes(BigInt(sessions.bytes).toString())]);
  }
  if (finished && report.growth?.netBytes != null) lines.push([copy.growth, deltaText(BigInt(report.growth.netBytes))]);
  lines.push("", copy.caution);
  return lines.map(line => typeof line === "string" ? line : line.join(" · ")).join("\n");
}

type Suggestion = {reason:string; target:"details"|"models"|"changes"} | {reason:string; target:"folder"; path:string};

export function suggestions(report:InspectionReport):Suggestion[] {
  const result:Suggestion[] = [];
  if (!complete(report)) result.push({reason:copy.warnings, target:"details"});
  const groups = report.modelGroups?.length;
  if (groups) result.push({reason:copy.copies(formatCount(groups)), target:"models"});
  const increase = report.growth?.changes.find(item => BigInt(item.delta)>0n);
  if (increase) result.push({reason:copy.increase(deltaText(BigInt(increase.delta))), target:"changes"});
  let largest = 0n, projectPath = "";
  for (const project of report.projects) {
    if (!project.nodeModules?.sizeComplete) continue;
    const size = BigInt(project.nodeModules.logicalBytes);
    if (size > largest) { largest = size; projectPath = project.path; }
  }
  if (projectPath) result.push({reason:copy.modules(formatBytes(String(largest))), target:"folder", path:projectPath});
  if (!result.length) {
    const file = report.largestEntries.filter(f=>f.kind==="file" && f.sizeComplete).reduce<typeof report.largestEntries[number]|null>(
      (best,item)=>BigInt(item.logicalBytes)>BigInt(best?.logicalBytes??0)?item:best, null);
    if (file) result.push({reason:copy.file(formatBytes(file.logicalBytes)), target:"folder", path:file.path});
  }
  return result;
}
