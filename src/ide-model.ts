import type {ProcessRow} from "./workspace-model";

export interface IdeFolder {
  owner:string;
  kind:string;
  path:string;
  bytes:string;
  partial:boolean;
}
export interface IdeStorage {
  folders:IdeFolder[];
  projects:[string,string][];
  skipped:number;
  duplicates:number;
}

export function editorProcesses(rows:ProcessRow[]) {
  return rows.filter(row=>row.appCategory==="development" && !row.toolId && row.appName!=="Docker Desktop");
}

const bySize=(a:bigint,b:bigint)=>a===b?0:a>b?-1:1;
export function editorStorage(report:IdeStorage) {
  const apps=new Map<string, {owner:string; folders:IdeFolder[]; bytes:bigint; partial:boolean; projects:Set<string>}>();
  function entry(owner:string) {
    let item=apps.get(owner);
    if(!item) {
      item={owner,folders:[],bytes:0n,partial:false,projects:new Set()};
      apps.set(owner,item);
    }
    return item;
  }
  for(const folder of report.folders) {
    const app=entry(folder.owner);
    app.folders.push(folder);
    app.bytes+=BigInt(folder.bytes);
    app.partial ||= folder.partial;
  }
  for(const [owner,path] of report.projects) entry(owner).projects.add(path);
  for(const app of apps.values()) app.folders.sort((a,b)=>bySize(BigInt(a.bytes),BigInt(b.bytes)));
  return [...apps.values()].sort((a,b)=>bySize(a.bytes,b.bytes)||a.owner.localeCompare(b.owner));
}
