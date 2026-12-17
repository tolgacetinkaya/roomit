import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { editorProcesses, editorStorage } from "./ide-model";
import type { IdeStorage } from "./ide-model";
import { ideCopy as copy } from "./locales/en-ide";
import { createProcessTable } from "./process-table";
import { groupProcesses } from "./process-groups";
import type { MemoryMode } from "./resource-history";
import type { GpuReading, ProcessRow } from "./workspace-model";
import { formatBytes } from "./report";
import { revealActions } from "./reveal";
import "./ide.css";

function node<T extends keyof HTMLElementTagNameMap>(tag:T,text="",cls=""){
  const item=document.createElement(tag);
  item.className=cls;
  item.textContent=text;
  return item;
}

function renderStorage(report:IdeStorage, target:HTMLElement) {
  const opened=new Set([...target.querySelectorAll<HTMLDetailsElement>("details[open]")].map(d=>d.dataset.owner));
  target.replaceChildren();
  const apps=editorStorage(report);
  const largest=apps[0]?.bytes||1n;
  if(!apps.length)target.append(node("p",copy.noData,"hint"));
  for(const app of apps) {
    const details=node("details","","ide-group");
    details.dataset.owner=app.owner;
    details.open=opened.has(app.owner);
    const summary=node("summary");
    const total=app.folders.length ? size(app.bytes.toString(),app.partial) : copy.unknown;
    const track=node("span","","ide-track");
    const bar=node("span");
    bar.style.width=Number(app.bytes*1000n/largest)/10+"%";
    track.append(bar);
    track.setAttribute("aria-hidden","true");
    summary.append(node("strong",app.owner==="shared"?copy.shared:app.owner),track,node("strong",total));
    details.append(summary);
    for(const folder of app.folders) {
      const row=node("div","","ide-folder"), name=node("div");
      name.append(node("strong",copy.kinds[folder.kind]??folder.kind),node("small",folder.path));
      row.append(name,node("span",size(folder.bytes,folder.partial)),revealActions([folder.path]));
      details.append(row);
    }
    if(app.projects.size) {
      details.append(node("p",copy.projects,"hint"));
      for(const path of app.projects) {
        const row=node("div","","ide-folder ide-project");
        row.append(node("span",path),revealActions([path]));
        details.append(row);
      }
    }
    target.append(details);
  }
  if(report.skipped)target.append(node("p",report.skipped+" "+copy.skipped,"warning"));
  if(report.duplicates)target.append(node("p",report.duplicates+" "+copy.duplicates,"hint"));
  if(apps.length)target.append(node("p",copy.note,"hint"));
}

function size(bytes:string, partial:boolean){
  if(partial && bytes==="0")return copy.unavailable;
  return (partial?copy.partial+" ":"")+formatBytes(bytes);
}

interface Sample {
  processes:ProcessRow[];
  appGpu?:{appId:string;reading:GpuReading}[];
  memoryTotal:string;
}

export function idePanel(blocked:()=>boolean, setBusy:(value:boolean)=>void) {
  const element=node("div","","ide-panel");
  const live=node("section","","panel activity-panel");
  const table=createProcessTable({expanded:new Set(),memberPages:new Map(),page:0});
  const status=node("p","","hint");
  live.append(node("h2",copy.title),status,table.element);
  const disk=node("section","","panel");
  const heading=node("div","","panel-heading");
  const button=node("button",copy.measure,"secondary");
  button.type="button";
  button.disabled=!isTauri();
  const date=node("span","","hint");
  const message=node("p","","hint");
  message.setAttribute("role","status");
  const results=node("div");
  heading.append(node("h2",copy.disk),date,button);
  disk.append(heading,node("p",copy.scope,"hint"),message,results);
  element.append(live,disk);

  let id="", cancelling=false;
  button.onclick=async()=>{
    if(id) {
      const current=id;
      cancelling=true;
      button.disabled=true;
      button.textContent=copy.cancelling;
      try {
        await invoke("cancel_scan",{scanId:current});
      } catch(error) {
        if(id===current) {
          cancelling=false;
          button.disabled=false;
          button.textContent=copy.cancel;
          message.textContent=String(error);
        }
      }
      return;
    }
    if(blocked()){message.textContent=copy.busy;return;}
    const scanId="editor-"+crypto.getRandomValues(new Uint32Array(4)).join("-");
    id=scanId;
    setBusy(true);
    button.textContent=copy.cancel;
    message.textContent=copy.computing;
    try {
      const onProgress=new Channel<number>();
      onProgress.onmessage=count=>{
        if(id===scanId&&!cancelling)message.textContent=count.toLocaleString("en-US")+" "+copy.visited;
      };
      const report=await invoke<IdeStorage>("ide_storage",{scanId,onProgress});
      if(cancelling){message.textContent=copy.cancelled;return;}
      renderStorage(report,results);
      date.textContent=copy.captured+" "+new Date().toLocaleTimeString("en-US");
      message.textContent="";
    } catch(error) {message.textContent=cancelling?copy.cancelled:String(error);}
    finally {
      id="";
      cancelling=false;
      button.disabled=false;
      button.textContent=date.textContent?copy.refresh:copy.measure;
      setBusy(false);
    }
  };
  function update(snapshot:Sample|null, mode:MemoryMode, error:string, paused:boolean, waiting:boolean) {
    const rows=snapshot?editorProcesses(snapshot.processes):[];
    const hide=Boolean(error)||!snapshot||!rows.length||waiting&&!paused;
    table.element.hidden=hide;
    status.hidden=!hide;
    status.textContent=error||(paused?copy.paused:waiting||!snapshot?copy.waiting:copy.empty);
    if(!hide && snapshot) {
      const readings=new Map(snapshot.appGpu?.map(g=>[g.appId,g.reading]));
      table.update({groups:groupProcesses(rows,readings),mode,totalMemory:snapshot.memoryTotal,query:"",scope:"all",sort:"memory",error:""});
    }
  }
  return {element,update};
}
