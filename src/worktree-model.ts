import {pathKey} from "./groups.ts";

export interface Worktree {
  project:string;
  path:string;
  tool:string|null;
  usedBy:string[];
  duplicateLinks:number;
  bytes:string;
  allocated:string|null;
  partial:boolean;
}
export interface WorktreeReport {
  rows:Worktree[];
  skipped:number;
  duplicates:number;
}

interface Group {
  project:string;
  title:string;
  owners:Map<string|null,{bytes:bigint;partial:boolean}>;
  rows:Worktree[];
  bytes:bigint;
  allocated:bigint|null;
  partial:boolean;
}

function largest(a:bigint,b:bigint) {return a===b?0:a>b?-1:1;}

export function groupWorktrees(rows:Worktree[],query:string):Group[] {
  const filter=query.trim().toLowerCase();
  const groups=new Map<string,Group>();
  for(const row of rows) {
    if(filter && ![row.project,row.path,row.tool??"",...row.usedBy].some(value=>value.toLowerCase().includes(filter)))continue;
    const key=pathKey(row.project);
    let group=groups.get(key);
    if(!group) {
      group={project:row.project,title:"",owners:new Map(),rows:[],bytes:0n,allocated:0n,partial:false};
      groups.set(key,group);
    }
    group.rows.push(row);
    const owner=group.owners.get(row.tool)??{bytes:0n,partial:false};
    owner.bytes+=BigInt(row.bytes);
    owner.partial ||= row.partial;
    group.owners.set(row.tool,owner);
    group.bytes+=BigInt(row.bytes);
    if(row.allocated===null)group.allocated=null;
    else if(group.allocated!==null)group.allocated+=BigInt(row.allocated);
    group.partial ||= row.partial;
  }
  // Keep names short while distinguishing repositories on different drives.
  const suffixes=new Map<string,number>();
  for(const key of groups.keys()){
    const parts=key.split("/");
    for(let n=1;n<=parts.length;n++){
      const suffix=parts.slice(-n).join("/");
      suffixes.set(suffix,(suffixes.get(suffix)??0)+1);
    }
  }
  for(const [key,group] of groups) {
    const parts=key.split("/");
    let n=1;
    while(n<parts.length && suffixes.get(parts.slice(-n).join("/"))!==1)n++;
    group.title=group.project.replace(/\\/g,"/").split("/").slice(-n).join("/");
    group.rows.sort((a,b)=>largest(BigInt(a.bytes),BigInt(b.bytes))||a.path.localeCompare(b.path));
  }
  return [...groups.values()].sort((a,b)=>largest(a.bytes,b.bytes)||a.project.localeCompare(b.project));
}
