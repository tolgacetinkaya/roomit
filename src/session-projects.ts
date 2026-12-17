import type { SessionGroup, SessionOwner } from "./report";

export interface SessionProject {
  owner: SessionOwner;
  tools: SessionGroup[];
  value: bigint | null;
  records: number;
}

// Preserve the backend page IDs when sorting, searching or filtering tools.
// A database-only project has no measured byte value, even on a repeat scan.
export function byProject(groups: SessionGroup[], growth: boolean) {
  const rows = new Map<string, SessionProject>();
  for (const group of groups) {
    const records = group.tool === "opencode";
    if (!growth && !records && !group.count) continue;
    const owner = group.owner;
    let key: string = owner.kind;
    if (owner.kind === "project") {
      const path = owner.project;
      key = "project:" + (/^[A-Za-z]:[\\/]/.test(path) ? path.replace(/\\/g,"/").toLowerCase() : path);
    }
    let row = rows.get(key);
    if (!row) {
      row = {owner, tools: [], value: null, records: 0};
      rows.set(key,row);
    }
    row.tools.push(group);
    if (records) row.records += group.families;
    else row.value = (row.value ?? 0n) + BigInt(growth ? group.delta : group.bytes);
  }
  return Array.from(rows.values()).sort((a,b) => {
    if (a.value === null || b.value === null) {
      if (a.value === b.value) return b.records - a.records;
      return a.value === null ? 1 : -1;
    }
    return a.value > b.value ? -1 : a.value < b.value ? 1 : 0;
  });
}
