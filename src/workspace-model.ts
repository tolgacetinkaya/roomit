export type GpuStatus="measured"|"partial"|"warmingUp"|"noCounter"|"unavailable"|"unsupported"|"noProcess";
export interface GpuReading {percent:number|null;status:GpuStatus;reason:string;measuredProcesses:number;totalProcesses:number}
export interface TcpUsage {connections:number;measured:number;receivedPerSecond:number|null;sentPerSecond:number|null}
export interface ProcessExtras {vramBytes?:string|null;vramPartial?:boolean;tcp?:TcpUsage|null;tcpPartial?:boolean}
export interface ProcessRow extends ProcessExtras { pid:number; name:string; toolId:string|null; cpuPercent:number|null; memoryBytes:string|null;gpu?:GpuReading;appId?:string;appName?:string;appCategory?:"ai"|"development"|"other" }
export type ProcessSort="memory"|"cpu"|"gpu"|"vram"|"tcp";
export interface NetworkRow {name:string;receivedPerSecond:number|null;sentPerSecond:number|null}
export function selectNetworkName(adapters: readonly NetworkRow[], selected: string): string {
  if (adapters.some(adapter => adapter.name === selected)) return selected;
  let name = "", busiest = 0;
  for (const adapter of adapters) {
    const traffic = (adapter.receivedPerSecond ?? 0) + (adapter.sentPerSecond ?? 0);
    if (traffic > busiest) {
      busiest = traffic;
      name = adapter.name;
    }
  }
  return name;
}
const memoryNumber=new Intl.NumberFormat("en-US");
// RAM follows binary units. Disk sizes and the user's decimal GB filter use
// their existing formatter; neither can be reused for physical/process memory.
export function formatMemory(value:string):string {
  const bytes=BigInt(value);
  if(bytes<0n)throw new RangeError("Memory byte count must be nonnegative");
  const units=["B","KiB","MiB","GiB","TiB","PiB","EiB"];
  let unit=0,divisor=1n;
  while(bytes>=divisor*1024n&&unit<units.length-1){divisor*=1024n;unit++;}
  if(!unit)return `${memoryNumber.format(bytes)} B`;
  const rounded=(bytes*100n+divisor/2n)/divisor;
  const fraction=(rounded%100n).toString().padStart(2,"0").replace(/0+$/,"");
  return `${memoryNumber.format(rounded/100n)}${fraction?`.${fraction}`:""} ${units[unit]}`;
}
export function memoryCapacity(total:string,installed?:string|null):string {
  // Installed capacity and OS-visible capacity differ when firmware reserves
  // memory. Do not round the OS total up to the user's expected DIMM capacity.
  if(installed&&BigInt(installed)>0n&&BigInt(installed)>=BigInt(total))return `${formatMemory(installed)} installed · ${formatMemory(total)} system memory`;
  return `${formatMemory(total)} system memory · Installed RAM unavailable`;
}
export function gpuText(reading?:GpuReading):string {
  if(!reading)return "Unavailable";
  if(reading.status==="noProcess")return "No running processes";
  if(reading.status==="warmingUp")return "Waiting for measurement";
  const percent=gpuUsagePercent(reading);
  if(percent!==null){
    const value=`${percent.toLocaleString("en-US",{maximumFractionDigits:1})}%`;
    return reading.status==="partial"?`At least ${value} · partial`:value;
  }
  return "Unavailable";
}
export function gpuUsagePercent(reading?:GpuReading):number|null {
  return reading&&(reading.status==="measured"||reading.status==="partial")&&reading.percent!==null&&Number.isFinite(reading.percent)&&reading.percent>=0&&reading.percent<=100?reading.percent:null;
}
export interface ToolUsage { processes:number; cpu:number|null; memory:string|null }
export function toolUsage(rows:ProcessRow[],id:string):ToolUsage {
  const selected=[...new Map(rows.filter(p=>p.toolId===id).map(p=>[p.pid,p])).values()];
  const cpu=selected.length&&selected.every(p=>p.cpuPercent!==null&&Number.isFinite(p.cpuPercent))
    ?Math.min(100,selected.reduce((s,p)=>s+p.cpuPercent!,0)):null;
  const memory=selected.every(p=>p.memoryBytes!=null)
    ?selected.reduce((s,p)=>s+BigInt(p.memoryBytes!),0n).toString():null;
  return {processes:selected.length,cpu,memory};
}
export function processPage(rows:ProcessRow[],query:string,aiOnly:boolean,sort:ProcessSort,page:number):ProcessRow[]{
  const key=query.trim().toLocaleLowerCase("en");
  const matched=rows.filter(p=>(!aiOnly||p.toolId)&&(!key||`${p.name} ${p.pid} ${p.toolId||""}`.toLocaleLowerCase("en").includes(key)));
  matched.sort((a,b)=>sort==="gpu"?(gpuUsagePercent(b.gpu)??-1)-(gpuUsagePercent(a.gpu)??-1)||a.pid-b.pid:sort==="cpu"?(b.cpuPercent??-1)-(a.cpuPercent??-1)||a.pid-b.pid:BigInt(a.memoryBytes??-1)>BigInt(b.memoryBytes??-1)?-1:BigInt(a.memoryBytes??-1)<BigInt(b.memoryBytes??-1)?1:a.pid-b.pid);
  return matched.slice(page*50,(page+1)*50);
}
