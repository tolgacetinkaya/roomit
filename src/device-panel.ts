import {Channel,invoke,isTauri} from "@tauri-apps/api/core";
import {open} from "@tauri-apps/plugin-dialog";
import {deviceDisplayOrder,matchDevices,totalAllocated,savedAvdLocations,reviewChecks} from "./device-model";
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

const locationKey="roomit.avd.locations.v1";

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

type RemovalPreview={token:string;name:string;avdId:string;path:string;descriptor:string;disk:DeviceUsage};

function verificationList(failed?:string){
  const list=node("ul","","device-checks");
  for(const {stage,status} of reviewChecks(failed)){
    const row=node("li");
    row.append(node("span",copy.checks[stage]),node("strong",copy.checkStatus[status],status==="failed"?"warning":"hint"));
    list.append(row);
  }
  return list;
}

function deviceRow(device:VirtualDevice,reviewAvd:(id:string)=>void){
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
  if(device.platform==="Android"){
    const review=node("button",copy.review,"text-button");
    review.type="button";
    review.disabled=!isTauri();
    review.setAttribute("aria-haspopup","dialog");
    review.onclick=()=>reviewAvd(device.id);
    body.append(review);
  }
  details.append(summary,body);
  return {details,device,status,process,cpu:cpu.value,ram:ram.value,gpu:gpu.value};
}

function setText(element:HTMLElement,value:string){
  if(element.textContent!==value)element.textContent=value;
}

// Keep the first visible device in place when rows above it move or wrap.
// At the top, let newly running devices appear first without scrolling past them.
function keepReadingPosition(list:HTMLElement,moving:ReadonlySet<Element>){
  const main=list.closest("main");
  if(!main||!main.scrollTop)return;
  const viewport=main.getBoundingClientRect();
  if(list.getBoundingClientRect().top>=viewport.top)return;
  for(const row of list.children){
    if(moving.has(row))continue;
    const {top,bottom}=row.getBoundingClientRect();
    if(top>=viewport.bottom)break;
    if(bottom<=viewport.top)continue;
    return ()=>{
      const delta=row.getBoundingClientRect().top-top;
      if(Math.abs(delta)>=1)main.scrollTop+=Math.round(delta);
    };
  }
}

export function devicePanel(blocked:()=>boolean,setBusy:(busy:boolean)=>void){
  const element=node("div","","ide-panel device-panel"),panel=node("section","","panel");
  const heading=node("div","","panel-heading"),count=node("span","","hint");
  const refresh=node("button",copy.refresh,"secondary"),measure=node("button",copy.measure,"secondary");
  const add=node("button",copy.add,"secondary");
  const locations=node("details","","device-notes"),locationList=node("div");
  const locationSummary=node("summary",copy.locations);
  locations.append(locationSummary,node("p",copy.locationHint,"hint"),locationList);
  refresh.type=measure.type=add.type="button";
  refresh.disabled=measure.disabled=add.disabled=!isTauri();
  const title=node("div","","device-title"),actions=node("div","","device-actions");
  title.append(node("h2",copy.title),count);
  actions.append(add,refresh,measure);
  heading.append(title,actions);
  const message=node("p","","hint"),coverage=node("p","","hint");
  message.setAttribute("role","status");
  const list=node("div"),total=node("p","","device-total hint");
  const images=node("details","","ide-group device-images");
  const notes=node("details","","device-notes"),warnings=node("p","","hint");
  notes.append(node("summary",copy.detail),node("p",copy.scope,"hint"),node("p",copy.deviceHint,"hint"),
    node("p",copy.bootNote,"hint"),node("p",copy.storageNote,"hint"));
  panel.append(heading,message,total,list,coverage,images,warnings,locations,notes);
  images.hidden=true;
  const preview=node("dialog","","device-impact");
  preview.setAttribute("aria-label",copy.review);
  element.append(panel,preview);

  let report:DeviceInventory|null=null,rows:ReturnType<typeof deviceRow>[]=[];
  let orderedRunning=new Set<string>();
  let measuredAt="",scanId="",cancelling=false,attempted=false;
  let sample:DeviceSample|null=null,mode:MemoryMode="both",unavailable="";
  let avdLocations:string[]=[],storageReady=true;
  let reviewing=false;
  try {avdLocations=savedAvdLocations(localStorage.getItem(locationKey));}
  catch {storageReady=false;}

  async function reviewRemoval(id:string){
    if(reviewing||scanId||blocked()){message.textContent=common.busy;return;}
    reviewing=true;
    setBusy(true);
    message.textContent=copy.checking;
    let removed=false,attemptedRemoval=false,failed="";
    try{
      const target=await invoke<RemovalPreview>("preview_avd_removal",{id});
      if(!element.getClientRects().length){message.textContent="";return;}
      const {name,avdId,path,descriptor,disk}=target;
      const cancel=node("button",common.cancel,"secondary"),confirm=node("button",copy.confirm,"secondary");
      cancel.type=confirm.type="button";
      cancel.autofocus=true;
      const consent=node("label"),check=node("input");
      check.type="checkbox";
      confirm.disabled=true;
      check.onchange=()=>{confirm.disabled=!check.checked;};
      consent.append(check,copy.acknowledge);
      const buttons=node("div","","device-actions");
      buttons.append(cancel,confirm);
      const impact=node("div","","device-loss");
      impact.append(node("strong",copy.warning+" · "+name),node("p",copy.loss));
      preview.replaceChildren(node("h2",copy.review),node("strong",name),node("p",copy.sdkId+" · "+avdId,"hint"),
        node("strong",copy.verified),verificationList(),
        node("strong",copy.registration),node("p",descriptor,"hint"),
        node("strong",copy.folder),node("p",path,"hint"),
        node("p",[copy.disk+" · "+allocation(disk),copy.logical+" · "+formatBytes(disk.logical),
          copy.snapshots+" · "+formatBytes(disk.snapshots)].join(" / ")),
        impact,node("p",copy.safety,"hint"),consent,buttons);
      message.textContent="";
      const proceed=await new Promise<boolean>(resolve=>{
        preview.returnValue="";
        preview.onclose=()=>resolve(preview.returnValue==="reviewed");
        cancel.onclick=()=>preview.close();
        confirm.onclick=()=>{if(check.checked)preview.close("reviewed");};
        preview.showModal();
      });
      if(!proceed)return;
      message.textContent=copy.confirming;
      attemptedRemoval=true;
      removed=await invoke<boolean>("confirm_avd_removal",{token:target.token});
      message.textContent=removed?copy.removed:common.cancelled;
    }catch(error){
      if(!attemptedRemoval && error && typeof error==="object" && "stage" in error &&
          typeof error.stage==="string" && "message" in error && typeof error.message==="string"){
        failed=error.message;
        if(element.getClientRects().length){
          const device=report?.devices.find(item=>item.id===id);
          const close=node("button",copy.close,"secondary");
          close.type="button";
          close.autofocus=true;
          preview.replaceChildren(node("h2",copy.blocked),node("strong",device?.name??""),
            node("p",copy.sdkId+" · "+(device?.avdId??copy.unavailable),"hint"),
            node("p",failed,"warning"),verificationList(error.stage),node("p",copy.noChanges,"hint"),close);
          await new Promise<void>(resolve=>{
            preview.onclose=()=>resolve();
            close.onclick=()=>preview.close();
            preview.showModal();
          });
        }
      } else failed=String(error);
      message.textContent=failed;
      message.scrollIntoView({block:"nearest"});
    }finally{
      preview.replaceChildren();
      reviewing=false;
      setBusy(false);
    }
    if(removed||attemptedRemoval&&failed){
      await scan(false);
      message.textContent=[removed?copy.removed:failed,message.textContent].filter(Boolean).join(" ");
      message.scrollIntoView({block:"nearest"});
    }
  }

  function showLocations(){
    locationSummary.textContent=copy.locations+" ("+avdLocations.length+")";
    locationList.replaceChildren();
    if(!storageReady)locationList.append(node("p",copy.sessionOnly,"warning"));
    for(const path of avdLocations){
      const item=node("div","","ide-folder device-location-choice");
      const text=node("div"),unlink=node("button",copy.unlink,"text-button");
      const status=report?.locations?.find(location=>location.path===path)?.status;
      text.append(node("span",path),node("small",status?copy.locationStatus[status]:copy.pending));
      unlink.type="button";
      unlink.setAttribute("aria-label",copy.unlink+" "+path);
      unlink.onclick=()=>void scan(false,avdLocations.filter(value=>value!==path));
      item.append(text,unlink);
      locationList.append(item);
    }
  }
  showLocations();

  add.onclick=async()=>{
    if(reviewing||scanId||blocked()){message.textContent=common.busy;return;}
    try{
      add.disabled=true;
      const path=await open({directory:true,multiple:false,canCreateDirectories:false,
        title:copy.picker,fileAccessMode:"scoped"});
      if(!path)return;
      if(avdLocations.includes(path)){message.textContent=copy.locationStatus.duplicate;return;}
      locations.open=true;
      await scan(false,[...avdLocations,path],path);
    }catch{message.textContent=copy.pickError;}
    finally{add.disabled=!!scanId;}
  };

  function renderLive(initial=false){
    if(!report)return;
    const live=matchDevices(report.devices,sample);
    const moving=new Set<Element>();
    if(live)for(const {device,details} of rows){
      if(live.readings.has(device.id)!==orderedRunning.has(device.id))moving.add(details);
    }
    const restore=initial?undefined:keepReadingPosition(list,moving);
    // A pause or a missed sample clears the readings, not the last known order.
    if(initial||moving.size){
      orderedRunning=new Set(live?.readings.keys());
      const order=deviceDisplayOrder(rows,live?.readings??null);
      const focused=document.activeElement;
      for(const [index,row] of order.entries()){
        const current=list.children[index];
        if(current!==row.details)list.insertBefore(row.details,current??null);
      }
      if(focused instanceof HTMLElement&&list.contains(focused)&&document.activeElement!==focused){
        focused.focus({preventScroll:true});
      }
    }
    const apple=report.devices.filter(d=>d.platform==="Apple"&&d.booted!==null);
    const counts=[report.devices.length+" "+copy.configured];
    if(live)counts.push(live.readings.size+" "+(apple.length?copy.liveCount:copy.running));
    setText(count,counts.join(" · "));
    setText(coverage,[
      unavailable,
      apple.length?copy.appleCount+" · "+apple.filter(d=>d.booted).length+" / "+apple.length:"",
      live?.unmatched?copy.unmatched+" · "+live.unmatched+". "+copy.refreshHint:"",
    ].filter(Boolean).join("  /  "));
    for(const row of rows){
      const {id,booted}=row.device,reading=live?.readings.get(id);
      const state=reading?copy.active:live?.ambiguous.has(id)?copy.ambiguous:live?copy.inactive:"";
      setText(row.status,reading||booted===null?state:booted?copy.booted:copy.stopped);
      row.status.classList.toggle("device-running",Boolean(reading));
      setText(row.process,reading?copy.processes+" · "+reading.count:"");
      setText(row.cpu,reading?percentText(reading.cpu):"—");
      setText(row.ram,reading&&sample?reading.memory===null?copy.unavailable:
        memoryText(reading.memory,sample.memoryTotal,mode):"—");
      setText(row.gpu,reading?gpuText(reading.gpu):"—");
      const reason=reading?.gpu.reason??"";
      if(row.gpu.title!==reason)row.gpu.title=reason;
    }
    return restore;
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
    rows=next.devices.map(device=>deviceRow(device,reviewRemoval));
    if(!rows.length)list.append(node("p",copy.empty,"hint"));
    for(const row of rows){
      row.details.open=opened.has(row.device.path);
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
    renderLive(true);
  }

  async function scan(disk:boolean,selection=avdLocations,added?:string){
    if(reviewing||scanId||blocked()){message.textContent=common.busy;return;}
    attempted=true;
    const id="devices-"+crypto.getRandomValues(new Uint32Array(4)).join("-");
    scanId=id;
    refresh.disabled=add.disabled=true;
    measure.textContent=common.cancel;
    message.textContent=disk?copy.measuring:copy.discovering;
    setBusy(true);
    try {
      const onProgress=new Channel<number>();
      onProgress.onmessage=count=>{
        if(scanId===id&&!cancelling)message.textContent=count.toLocaleString("en-US")+" "+common.visited;
      };
      const next=await invoke<DeviceInventory>("virtual_devices",{scanId:id,disk,onProgress,avdLocations:selection});
      if(cancelling){message.textContent=common.cancelled;return;}
      if(added){
        const status=next.locations?.find(item=>item.path===added)?.status??"unavailable";
        if(status!=="ready"){message.textContent=copy.locationStatus[status];return;}
      }
      if(selection!==avdLocations){
        if(storageReady){
          try{localStorage.setItem(locationKey,JSON.stringify(selection));}
          catch{message.textContent=copy.saveError;return;}
        }
        avdLocations=selection;
        measuredAt="";
      }
      render(next,disk);
      showLocations();
      message.textContent="";
    }catch(error){
      message.textContent=cancelling?common.cancelled:String(error);
    }finally{
      scanId="";
      cancelling=false;
      refresh.disabled=measure.disabled=add.disabled=false;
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
    return renderLive();
  }
  return {element,update};
}
