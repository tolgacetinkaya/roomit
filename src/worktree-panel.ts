import {Channel,invoke,isTauri} from "@tauri-apps/api/core";
import {pathKey} from "./groups";
import {toolId,toolLogo} from "./tool-logos";
import {formatCount,sizeLabel} from "./report";
import {revealActions} from "./reveal";
import {groupWorktrees} from "./worktree-model";
import type {WorktreeReport} from "./worktree-model";
import {worktreeCopy as copy} from "./locales/en-worktrees";
import "./worktrees.css";

function node<T extends keyof HTMLElementTagNameMap>(tag:T,text="",className="") {
  const element=document.createElement(tag);
  element.textContent=text;
  element.className=className;
  return element;
}

function size(value:bigint|string|null,partial:boolean) {
  return value===null || (partial && String(value)==="0") ? copy.unavailable : sizeLabel(String(value),!partial);
}

function sizes(bytes:bigint|string,allocated:bigint|string|null,partial:boolean) {
  const element=node("div","","worktree-sizes");
  element.append(node("strong",copy.logical+" · "+size(bytes,partial)),
    node("small",copy.allocated+" · "+size(allocated,partial)));
  return element;
}

function render(target:HTMLElement,report:WorktreeReport,query:string) {
  const expanded=new Set([...target.querySelectorAll<HTMLDetailsElement>("details[open]")].map(d=>d.dataset.projectRow));
  const groups=groupWorktrees(report.rows,query);
  target.replaceChildren();
  if(query.trim() && groups.length)target.append(node("p",copy.filtered,"hint"));
  if(!groups.length)target.append(node("p",report.rows.length?copy.noMatches:copy.empty,"hint"));
  for(const group of groups) {
    const details=node("details","","worktree-project");
    details.dataset.projectRow="worktree:"+pathKey(group.project);
    const header=node("summary");
    const label=node("div");
    label.append(node("strong",group.title),node("small",copy.count(group.rows.length)));
    const owners=node("div","","worktree-owners");
    for(const [tool,total] of group.owners) {
      const name=tool?copy.likely(tool):copy.unknown;
      const entry=node("span",group.owners.size>1?name+" · "+size(total.bytes,total.partial):name);
      const id=tool&&toolId(tool);
      if(id)entry.prepend(toolLogo(id,14));
      owners.append(entry);
    }
    label.append(owners);
    header.append(label,sizes(group.bytes,group.allocated,group.partial));
    details.append(header);
    details.ontoggle=()=>{
      if(!details.open||details.childElementCount>1)return;
      details.append(node("p",group.project,"report-path"));
      for(const tree of group.rows) {
        const row=node("div","","worktree-row"),info=node("div");
        row.dataset.revealOwner="";
        info.append(node("strong",tree.tool?copy.likely(tree.tool):copy.unknown));
        if(tree.usedBy.length)info.append(node("small",copy.usage(tree.usedBy)));
        if(tree.duplicateLinks)info.append(node("small",copy.shared(formatCount(tree.duplicateLinks))));
        info.append(node("small",tree.path,"report-path"));
        row.append(info,sizes(tree.bytes,tree.allocated,tree.partial),revealActions([tree.path]));
        details.append(row);
      }
    };
    details.open=expanded.has(details.dataset.projectRow);
    target.append(details);
  }
  if(report.skipped)target.append(node("p",copy.skipped(formatCount(report.skipped)),"warning"));
  if(report.duplicates)target.append(node("p",copy.duplicates(formatCount(report.duplicates)),"hint"));
}

export function worktreePanel(blocked:()=>boolean,setBusy:(value:boolean)=>void) {
  const panel=node("section","","panel worktree-panel");
  const heading=node("div","","panel-heading"), date=node("span","","hint");
  const button=node("button",copy.measure,"secondary");
  button.type="button";
  const status=node("p","","hint"), results=node("div");
  status.setAttribute("role","status");
  const help=node("details","","project-help");
  help.append(node("summary",copy.help),node("p",copy.explanation));
  heading.append(node("h2",copy.title),date,button);
  panel.append(heading,node("p",copy.scope,"hint"),status,results,help);

  let report:WorktreeReport|undefined;
  let query="",id="",cancelling=false;
  function sync() {
    button.disabled=id?cancelling:!isTauri()||blocked();
    button.textContent=id?(cancelling?copy.cancelling:copy.cancel):(report?copy.refresh:copy.measure);
  }
  button.onclick=async()=>{
    if(id) {
      const scanId=id;
      cancelling=true;
      sync();
      try {await invoke("cancel_scan",{scanId});}
      catch(error) {
        if(id===scanId){cancelling=false;status.textContent=String(error);sync();}
      }
      return;
    }
    if(blocked()){status.textContent=copy.busy;return;}
    const scanId="worktrees-"+crypto.getRandomValues(new Uint32Array(4)).join("-");
    id=scanId;
    setBusy(true);
    sync();
    status.textContent=copy.measuring;
    try {
      const onProgress=new Channel<number>();
      onProgress.onmessage=count=>{
        if(id===scanId&&!cancelling)status.textContent=copy.progress(formatCount(count));
      };
      const next=await invoke<WorktreeReport>("worktree_storage",{scanId,onProgress});
      if(cancelling){status.textContent=copy.cancelled;return;}
      report=next;
      render(results,report,query);
      date.textContent=copy.captured(new Date().toLocaleString("en-US"));
      status.textContent="";
    } catch(error) {
      status.textContent=cancelling?copy.cancelled:String(error);
    } finally {
      id="";
      cancelling=false;
      setBusy(false);
      sync();
    }
  };
  return {sync,show(search:string) {
    if(report && query!==search)render(results,report,search);
    query=search;
    sync();
    return panel;
  }};
}
