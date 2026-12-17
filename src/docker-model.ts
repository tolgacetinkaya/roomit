export interface DiskCategory {Type:string; Size:string; TotalCount:string; Active:string; Reclaimable:string}
export interface DiskItem {ID:string; Repository:string; Tag:string; Name:string; Names:string; State:string; CacheType:string; Size:string; UniqueSize:string; SharedSize:string; InUse:string; Links:string}
export interface ContainerSample {id:string; name:string; cpu:number|null; memory:string|null; limit:string|null; memoryPercent:number|null; gpuRequested:boolean|null; gpu:number|null}
export interface DockerSnapshot {source:string; rows:ContainerSample[]; gpuOnline:boolean|null}
export type DockerSort="ram"|"cpu"|"gpu"|"name";

// Docker uses decimal units for disk sizes and binary units for memory.
export function dockerBytes(raw:string|null):number|null {
  const match=raw?.match(/^\s*(\d+(?:\.\d+)?)\s*([kmgtpe]?)(i?)B(?:\s|\*|$)/i);
  if(!match)return null;
  const value=Number(match[1])*Math.pow(match[3]?1024:1000," kmgtpe".indexOf(match[2].toLowerCase()||" "));
  return Number.isFinite(value)?value:null;
}

export function sortedContainers(rows:ContainerSample[],query:string,sort:DockerSort) {
  const needle=query.trim().toLowerCase();
  const value=(row:ContainerSample)=>sort==="ram"?dockerBytes(row.memory):sort==="name"?null:row[sort];
  return rows.filter(r=>r.name.toLowerCase().includes(needle)||r.id.includes(needle)).sort((a,b)=>
    (value(b)??-1)-(value(a)??-1) || (sort==="gpu"?Number(b.gpuRequested)-Number(a.gpuRequested):0)
    || a.name.localeCompare(b.name));
}
