import {Channel,invoke,isTauri} from "@tauri-apps/api/core";
import {matchDevices,totalAllocated} from "./device-model";
import type {DeviceInventory,DeviceSample,DeviceUsage,VirtualDevice} from "./device-model";
import {deviceCopy as copy} from "./locales/en-devices";
import {ideCopy as common} from "./locales/en-ide";
import {memoryText,percentText} from "./resource-cards";
import type {MemoryMode} from "./resource-history";
import {formatMemory,gpuText} from "./workspace-model";
import {formatBytes} from "./report";
import {revealActions} from "./reveal";
import "./ide.css";
import "./devices.css";

function node<T extends keyof HTMLElementTagNameMap>(tag:T,text="",cls=""){
  const item=document.createElement(tag);
  item.className=cls;
  item.textContent=text;
  return item;
}

function size(bytes:string|null,partial:boolean){
  if(bytes===null||partial&&bytes==="0")return copy.unavailable;
  return (partial?copy.partial+" ":"")+formatBytes(bytes);
}

function allocation(disk:DeviceUsage|null){
  return disk?size(disk.allocated,disk.partial):copy.pending;
}

function metric(label:string){
  const item=node("span","","device-metric");
  const value=node("span");
  item.append(node("small",label),value);
  return {item,value};
}

function deviceRow(device:VirtualDevice){
  const details=node("details","","ide-group device-row");
  details.dataset.owner=device.path;
  const summary=node("summary"),identity=node("span","","device-identity");
  const status=node("small");
  identity.append(node("strong",device.name),node("small",[device.platform,device.runtime].filter(Boolean).join(" · ")),status);
  const cpu=metric(copy.cpu),ram=metric(copy.ram),gpu=metric(copy.gpu),disk=metric(copy.disk);
  disk.value.textContent=allocation(device.disk);
  summary.append(identity,cpu.item,ram.item,gpu.item,disk.item);
  const body=node("div","","device-details"),stats=node("div","","device-stats");
  const process=node("span");
  const detail=(label:string,value:string)=>{
    const entry=metric(label);
    entry.value.textContent=value;
    stats.append(entry.item);
  };
  if(device.disk){
    const {logical,snapshots,partial}=device.disk;
    detail(copy.logical,size(logical,partial));
    detail(copy.data,size(String(BigInt(logical)-BigInt(snapshots)),partial));
    detail(copy.snapshots,size(snapshots,partial));
  }
  if(device.capacity)detail(copy.capacity,formatMemory(device.capacity));
  const location=node("div","","ide-folder device-location");
  location.append(node("span",device.path),revealActions([device.path]));
  body.append(stats,process,location);
  details.append(summary,body);
  return {details,device,status,process,cpu:cpu.value,ram:ram.value,gpu:gpu.value};
}

export function devicePanel(blocked:()=>boolean,setBusy:(busy:boolean)=>void){
  const element=node("div","","ide-panel device-panel"),panel=node("section","","panel");
  const heading=node("div","","panel-heading"),count=node("span","","hint");
  const refresh=node("button",copy.refresh,"secondary"),measure=node("button",copy.measure,"secondary");
  refresh.type=measure.type="button";
  refresh.disabled=measure.disabled=!isTauri();
  const title=node("div","","device-title"),actions=node("div","","device-actions");
  title.append(node("h2",copy.title),count);
  actions.append(refresh,measure);
  heading.append(title,actions);
  const message=node("p","","hint"),coverage=node("p","","hint");
  message.setAttribute("role","status");
  const list=node("div"),total=node("p","","device-total hint");
  const images=node("details","","ide-group device-images");
  const notes=node("details","","device-notes"),warnings=node("p","","hint");
  notes.append(node("summary",copy.detail),node("p",copy.scope,"hint"),node("p",copy.deviceHint,"hint"),
    node("p",copy.bootNote,"hint"),node("p",copy.storageNote,"hint"));
  panel.append(heading,message,total,list,coverage,images,warnings,notes);
  images.hidden=true;
  element.append(panel);

  let report:DeviceInventory|null=null,rows:ReturnType<typeof deviceRow>[]=[];
  let measuredAt="",scanId="",cancelling=false,attempted=false;
  let sample:DeviceSample|null=null,mode:MemoryMode="both",unavailable="";

  function renderLive(){
    if(!report)return;
    const live=matchDevices(report.devices,sample);
    const apple=report.devices.filter(d=>d.platform==="Apple"&&d.booted!==null);
    const counts=[report.devices.length+" "+copy.configured];
    if(live)counts.push(live.readings.size+" "+(apple.length?copy.liveCount:copy.running));
    count.textContent=counts.join(" · ");
    coverage.textContent=[
      unavailable,
      apple.length?copy.appleCount+" · "+apple.filter(d=>d.booted).length+" / "+apple.length:"",
      live?.unmatched?copy.unmatched+" · "+live.unmatched+". "+copy.refreshHint:"",
    ].filter(Boolean).join("  /  ");
    for(const row of rows){
      const {id,booted}=row.device,reading=live?.readings.get(id);
      const state=reading?copy.active:live?.ambiguous.has(id)?copy.ambiguous:live?copy.inactive:"";
      row.status.textContent=reading||booted===null?state:booted?copy.booted:copy.stopped;
      row.status.classList.toggle("device-running",Boolean(reading));
      row.process.textContent=reading?copy.processes+" · "+reading.count:"";
      row.cpu.textContent=reading?percentText(reading.cpu):"—";
      row.ram.textContent=reading&&sample?memoryText(reading.memory,sample.memoryTotal,mode):"—";
      row.gpu.textContent=reading?gpuText(reading.gpu):"—";
      row.gpu.title=reading?.gpu.reason??"";
    }
  }

  function render(next:DeviceInventory,disk:boolean){
    const opened=new Set(rows.filter(r=>r.details.open).map(r=>r.device.path));
    if(disk)measuredAt=new Date().toLocaleString("en-US");
    // A metadata refresh retains only measurements for unchanged identities and paths.
    if(!disk&&report&&measuredAt){
      const old=new Map(report.devices.map(d=>[d.path,d]));
      for(const device of next.devices){
        const prior=old.get(device.path);
        if(prior?.id===device.id)device.disk=prior.disk;
      }
      const priorImages=new Map(report.images.map(i=>[i.path,i.disk]));
      for(const image of next.images)image.disk=priorImages.get(image.path)??null;
    }
    report=next;
    list.replaceChildren();
    rows=next.devices.map(deviceRow);
    if(!rows.length)list.append(node("p",copy.empty,"hint"));
    for(const row of rows){
      row.details.open=opened.has(row.device.path);
      list.append(row.details);
    }
    const deviceSize=totalAllocated(next.devices);
    total.textContent=measuredAt?[deviceSize?copy.deviceDisk+" · "+size(deviceSize.bytes,deviceSize.partial):"",
      copy.last+" "+measuredAt].filter(Boolean).join("   /   "):"";
    const shared=totalAllocated(next.images),summary=node("summary");
    summary.append(node("strong",copy.shared+" ("+next.images.length+")"),
      node("strong",shared?size(shared.bytes,shared.partial):measuredAt?copy.unavailable:copy.pending));
    images.hidden=!next.images.length;
    images.replaceChildren(summary);
    for(const image of next.images){
      const row=node("div","","ide-folder"),name=node("div");
      name.append(node("strong",image.name),node("small",image.path??copy.outside));
      row.append(name,node("span",image.path?allocation(image.disk):copy.unavailable));
      if(image.path)row.append(revealActions([image.path]));
      images.append(row);
    }
    warnings.textContent=[next.skipped?next.skipped+" "+common.skipped:"",
      next.duplicates?next.duplicates+" "+common.duplicates:""].filter(Boolean).join(" ");
    renderLive();
  }

  async function scan(disk:boolean){
    if(scanId||blocked()){message.textContent=common.busy;return;}
    attempted=true;
    const id="devices-"+crypto.getRandomValues(new Uint32Array(4)).join("-");
    scanId=id;
    refresh.disabled=true;
    measure.textContent=common.cancel;
    message.textContent=disk?copy.measuring:copy.discovering;
    setBusy(true);
    try {
      const onProgress=new Channel<number>();
      onProgress.onmessage=count=>{
        if(scanId===id&&!cancelling)message.textContent=count.toLocaleString("en-US")+" "+common.visited;
      };
      const next=await invoke<DeviceInventory>("virtual_devices",{scanId:id,disk,onProgress});
      if(cancelling){message.textContent=common.cancelled;return;}
      render(next,disk);
      message.textContent="";
    }catch(error){
      message.textContent=cancelling?common.cancelled:String(error);
    }finally{
      scanId="";
      cancelling=false;
      refresh.disabled=measure.disabled=false;
      measure.textContent=measuredAt?copy.remeasure:copy.measure;
      setBusy(false);
    }
  }

  refresh.onclick=()=>void scan(false);
  measure.onclick=async()=>{
    if(!scanId)return scan(true);
    const id=scanId;
    cancelling=true;
    measure.disabled=true;
    measure.textContent=common.cancelling;
    try{await invoke("cancel_scan",{scanId:id});}
    catch(error){
      if(scanId===id){
        cancelling=false;
        measure.disabled=false;
        measure.textContent=common.cancel;
        message.textContent=String(error);
      }
    }
  };

  function update(snapshot:DeviceSample|null,display:MemoryMode,error:string,paused:boolean,waiting:boolean){
    mode=display;
    sample=error||waiting||paused?null:snapshot;
    unavailable=error||(paused?copy.paused:!sample?.deviceGroups?copy.waiting:"");
    if(!attempted&&isTauri()){
      if(!blocked())void scan(false);
      else message.textContent=common.busy;
    }
    renderLive();
  }
  return {element,update};
}
