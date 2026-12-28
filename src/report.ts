export type Category = "buildOutput" | "dependencies" | "pythonCache" | "aiUserData" | "aiSettings" | "aiModels" | "protectedData";
export type EntryKind = "file" | "directory";
export type ScanStatus = "completed" | "cancelled" | "limited";
export interface SizedEntry {
  allocatedBytes?: string | null;
  path: string;
  kind: EntryKind;
  logicalBytes: string;
  sizeComplete: boolean;
}
export interface Finding extends SizedEntry {
  category: Category;
  disposition: "reviewRequired" | "protected";
  tool: string;
  ruleId: string;
  reason: string;
}
export interface ProjectSize { allocatedBytes?: string | null; logicalBytes: string; sizeComplete: boolean }
export interface Project {
  path: string; ecosystems: string[]; nodeModules?: ProjectSize | null;
  lastFileChangeTime?: number | null; directoryCreatedTime?: number | null; fileActivityComplete?: boolean;
}
export type ProjectGit = { state: "noRepository" | "unavailable" }
  | { state: "repository"; lastCommitTime: number | null; localCheckoutTime?: number | null; dirty: boolean | null };
export interface ScanStats {
  filesScanned: number;
  directoriesScanned: number;
  entriesSeen: number;
  skippedLinks: number;
  skippedSpecial: number;
  skippedMounts: number;
  excludedEntries?: number;
  errors: number;
  projectsFound: number;
  findingsFound: number;
  totalLogicalBytes: string;
  totalAllocatedBytes?: string | null;
  knownAllocatedBytes?: string | null;
  allocationUnavailable?: number;
  readErrors?: { permissionDenied:number; notFound:number; unavailable:number; other:number } | null;
  recognizedLogicalBytes: string;
}
export interface ScanProgress { stats: ScanStats; currentPath: string; finished: boolean; rootIndex: number; rootCount: number }
export interface RootReport {
  allocatedBytes?: string | null;
  path: string;
  status: "completed" | "cancelled" | "limited" | "failed" | "notScanned" | "excluded";
  logicalBytes: string;
  sizeComplete: boolean;
  error: string | null;
}
export type SessionOwner = {kind:"project"; project:string} | {kind:"shared"|"unmatched"|"reclassified"};
export interface SessionGroup {
  tool?:string;
  page: number;
  families: number;
  owner: SessionOwner;
  bytes: string;
  delta: string;
  count: number;
  largestPath: string | null;
}
export interface SessionAgent {
  thread:string;
  bytes:string|null;
  delta:string|null;
  count:number;
  largestPath:string|null;
  children:number;
}
export interface SessionFamily {
  treeId?:number;
  thread: string | null;
  parentMeasured: boolean;
  descendants: number;
  count: number;
  bytes: string;
  delta: string | null;
  largestPath: string;
}
export interface SessionInsights {
  opencodeUnavailable?:boolean;
  previousMs:number|null;
  metadataMissing:boolean;
  incomplete:boolean;
  reclassified:number;
  aliases:number;
  files:number;
  bytes:string;
  added:string;
  removed:string;
  groups:SessionGroup[];
}
export interface ComparedRoot { tool:string; path:string; before:string; after:string }
export interface ScanPoint { atMs:number; bytes:string; tools:Record<string,string> }
export interface InspectionReport {
  modelGroups?: {bytes:string;paths:string[]}[] | null;
  skippedModels?: number;
  growth?: {aiRoots?:ComparedRoot[]|null; timeline?:ScanPoint[]; previousMs:number|null; netBytes?:string|null; sessions?:SessionInsights|null; note:string; changes:{ label:string; location:string; delta:string }[]} | null;
  breakdown?: Record<string, import("./storage-insights").ToolStorage>;
  root: string;
  scope: "recursive" | "computer" | "disk" | "ai";
  status: ScanStatus;
  totalSizeComplete: boolean;
  stats: ScanStats;
  projects: Project[];
  projectGit?: Record<string, ProjectGit>;
  findings: Finding[];
  largestEntries: SizedEntry[];
  sizeIndexId: string;
  scannedAtMs?: number;
  scanDurationMs?: number | null;
  aiRootOwners?: Record<string,string>;
  aiToolId?: string | null;
  persistenceError?: string | null;
  warnings: string[];
  warningsOmitted: number;
  resultsTruncated: boolean;
  roots: RootReport[];
}
export type FindingFilter = "all" | "development" | "ai" | "protected";
export const categoryLabels: Record<Category, string> = {
  buildOutput: "Build output", dependencies: "Dependencies", pythonCache: "Python cache",
  aiUserData: "AI user data", aiSettings: "AI settings / instructions", aiModels: "AI models", protectedData: "Protected data",
};
const number = new Intl.NumberFormat("en-US");
export const formatCount = (count: number): string => number.format(count);

// Decimal GB, not GiB. Integer arithmetic preserves large u64 IPC byte counts.
export function formatBytes(value: string): string {
  const bytes = BigInt(value);
  if (bytes < 0n) throw new RangeError("Byte count must be nonnegative");
  const units = ["B", "KB", "MB", "GB", "TB", "PB", "EB"];
  let unit = 0;
  let divisor = 1n;
  while (bytes >= divisor * 1000n && unit < units.length - 1) { divisor *= 1000n; unit += 1; }
  if (unit === 0) return `${number.format(bytes)} B`;
  const rounded = (bytes * 100n + divisor / 2n) / divisor;
  const fraction = (rounded % 100n).toString().padStart(2, "0").replace(/0+$/, "");
  return `${number.format(rounded / 100n)}${fraction ? `.${fraction}` : ""} ${units[unit]}`;
}
export function sizeLabel(bytes: string, complete: boolean): string {
  return complete ? formatBytes(bytes) : `At least ${formatBytes(bytes)} · partial`;
}
export function matchesFilter(finding: Finding, filter: FindingFilter): boolean {
  switch (filter) {
    case "development": return finding.disposition === "reviewRequired";
    case "ai": return finding.category.startsWith("ai");
    case "protected": return finding.disposition === "protected";
    default: return true;
  }
}
export function scanSummary(report: InspectionReport): string {
  const status = report.status === "cancelled" ? "Scan cancelled. Results are partial."
    : report.status === "limited" ? "Scan limit reached. Results are partial."
    : !report.totalSizeComplete ? "Scan completed. Sizes are partial because some items were skipped."
    : "Scan completed.";
  const roots = report.scope === "computer"
    ? ` ${report.roots.filter((root) => !["failed", "notScanned", "excluded"].includes(root.status)).length}/${report.roots.length} disks processed.` : "";
  return `${status}${roots} ${formatCount(report.stats.filesScanned)} files, ${formatCount(report.stats.directoriesScanned)} folders. No files were changed.`;
}
