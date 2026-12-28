import type { Finding, InspectionReport, Project, ProjectSize } from "./report";

export type GroupKind = "project" | "ai" | "protected";
export interface ResultGroup {
  id: string;
  kind: GroupKind;
  title: string;
  location: string;
  tools: string[];
  logicalBytes: string;
  allocatedBytes?: string | null;
  sizeComplete: boolean;
  items: Finding[];
  nodeModules?: ProjectSize | null;
}
export interface GroupedReport { projects: ResultGroup[]; ai: ResultGroup[]; protected: ResultGroup[] }

export function pathKey(path: string): string {
  const normal = path.replace(/\\/g, "/").replace(/\/+$/, "") || "/";
  return /^[a-z]:/i.test(normal) || normal.startsWith("//") ? normal.toLowerCase() : normal;
}
function parentKey(path: string): string {
  if (!path || path === "/") return "";
  const slash = path.lastIndexOf("/");
  return slash < 0 ? "" : slash === 0 ? "/" : path.slice(0, slash);
}
export function pathName(path: string): string {
  const clean = path.replace(/\\/g, "/").replace(/\/+$/, "");
  return clean.slice(clean.lastIndexOf("/") + 1) || path;
}
function parentPath(path: string): string {
  const separator = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return separator > 0 ? path.slice(0, separator) : path;
}

/** Parent directory findings already contain the bytes of nested findings.
 * Retain the visible outer boundary once, before any category/tool grouping. */
export function topLevelFindings<T extends { path: string; kind: "file" | "directory" }>(findings: T[]): T[] {
  const directories = new Set(findings.filter((item) => item.kind === "directory").map((item) => pathKey(item.path)));
  const seen = new Set<string>();
  return findings.filter((item) => {
    const key = pathKey(item.path);
    if (seen.has(key)) return false;
    seen.add(key);
    for (let parent = parentKey(key); parent; parent = parentKey(parent)) {
      if (directories.has(parent)) return false;
    }
    return true;
  });
}

// Call only on disjoint entries. Never fill gaps with logical file lengths.
export function sumAllocated(entries: {allocatedBytes?:string|null}[]): string|null {
  if (!entries.length) return null;
  let sum = 0n;
  for (const entry of entries) {
    if (entry.allocatedBytes == null) return null;
    sum += BigInt(entry.allocatedBytes);
  }
  return sum.toString();
}

export function groupReport(report: InspectionReport): GroupedReport {
  const projects = new Map<string, Project>(report.projects.map((project) => [pathKey(project.path), project]));
  const groups = new Map<string, ResultGroup>();
  for (const [key, project] of projects) {
    const id = `project:${key}`;
    groups.set(id, {id, kind: "project", location: project.path, title: pathName(project.path),
      logicalBytes: "0", sizeComplete: !report.resultsTruncated, tools: [...project.ecosystems],
      items: [], nodeModules: project.nodeModules});
  }
  // A targeted root has an owner even with a custom directory name or a truncated findings list.
  const measuredRoots: Finding[] = [];
  const owners = new Map(Object.entries(report.aiRootOwners ?? {}).map(([path, name]) => [pathKey(path), name]));
  for (const root of report.roots ?? []) {
    const tool = owners.get(pathKey(root.path));
    if (tool && ["completed","limited","cancelled"].includes(root.status)) {
      measuredRoots.push({path:root.path, kind:"directory", tool, category:"aiUserData", disposition:"protected",
        logicalBytes:root.logicalBytes, allocatedBytes:root.allocatedBytes, sizeComplete:root.sizeComplete, ruleId:"ai-data-root", reason:"Measured data in this tool's selected local folder."});
    }
  }
  // Scan roots have disjoint totals even when one folder contains another.
  // Only ordinary findings include their descendants.
  const visible = topLevelFindings([...measuredRoots, ...report.findings]);
  const included = new Set(visible.map(item=>pathKey(item.path)));
  for(const root of measuredRoots){
    const key=pathKey(root.path);
    if(!included.has(key)){visible.push(root);included.add(key);}
  }
  for (const item of visible) {
    let project: Project | undefined;
    for (let key = pathKey(item.path); key && !project; key = parentKey(key)) project = projects.get(key);
    const ai = item.category.startsWith("ai");
    const kind: GroupKind = ai ? "ai" : item.disposition === "protected" ? "protected" : "project";
    const location = project?.path ?? parentPath(item.path);
    const id = ai ? `ai:${item.tool}` : `${kind}:${pathKey(location)}`;
    let group = groups.get(id);
    if (!group) {
      group = { id, kind, title: ai ? item.tool : pathName(location), location: ai ? "" : location,
        tools: [], logicalBytes: "0", sizeComplete: !report.resultsTruncated, items: [] };
      groups.set(id, group);
    }
    group.items.push(item);
    // Older reports can still supply the measured direct node_modules finding.
    if (!group.nodeModules && item.ruleId === "node-project-dependencies" &&
        parentKey(pathKey(item.path)) === pathKey(group.location)) {
      group.nodeModules = { logicalBytes: item.logicalBytes, allocatedBytes: item.allocatedBytes, sizeComplete: item.sizeComplete };
    }
    if (!group.tools.includes(item.tool)) group.tools.push(item.tool);
    group.logicalBytes = (BigInt(group.logicalBytes) + BigInt(item.logicalBytes)).toString();
    group.sizeComplete &&= item.sizeComplete;
  }
  const result: GroupedReport = { projects: [], ai: [], protected: [] };
  for (const group of groups.values()) {
    group.allocatedBytes = sumAllocated(group.items);
    group.items.sort((a, b) => compareBytes(a.logicalBytes, b.logicalBytes) || a.path.localeCompare(b.path));
    result[group.kind === "project" ? "projects" : group.kind].push(group);
  }
  for (const items of [result.projects, result.ai, result.protected]) items.sort((a, b) => compareBytes(a.logicalBytes, b.logicalBytes) || a.id.localeCompare(b.id));
  return result;
}
function compareBytes(a: string, b: string): number { return BigInt(a) > BigInt(b) ? -1 : BigInt(a) < BigInt(b) ? 1 : 0; }
export function filterGroups(groups: ResultGroup[], query: string): ResultGroup[] {
  const key = query.trim().toLocaleLowerCase("en");
  if (!key) return groups;
  return groups.filter((group) => [group.title, group.location, ...group.tools, ...group.items.map((item) => item.path)]
    .some((text) => text.toLocaleLowerCase("en").includes(key)));
}
export type GroupSort = "size" | "name";
export function sortGroups(groups: ResultGroup[], sort: GroupSort, byModules = false): ResultGroup[] {
  const collator = new Intl.Collator("en", { numeric: true, sensitivity: "base" });
  return [...groups].sort((a, b) => {
    if (sort === "size" && byModules) {
      const order = Number(Boolean(b.nodeModules)) - Number(Boolean(a.nodeModules))
        || compareBytes(a.nodeModules?.logicalBytes ?? "0", b.nodeModules?.logicalBytes ?? "0");
      if (order) return order;
    }
    return (sort === "name" ? collator.compare(a.title, b.title) : compareBytes(a.logicalBytes, b.logicalBytes)) || a.id.localeCompare(b.id);
  });
}
