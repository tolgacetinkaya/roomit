import type {InspectionReport,SessionGroup} from "./report";
import {formatBytes} from "./report";
import {pathName} from "./groups";
import {deltaText} from "./storage-review";
import {storageSpikes,thresholdMb,thresholds,type Spike} from "./storage-spikes";
import {spikeCopy as copy} from "./locales/en-spikes";
import {addFamilies} from "./session-panel";
import {revealActions} from "./reveal";
import "./spike-panel.css";

const preference="roomit-spike-mb";

function node<T extends keyof HTMLElementTagNameMap>(tag:T,text="",css="") {
  const el=document.createElement(tag);
  el.className=css;
  el.textContent=text;
  return el;
}

function line(title:string,delta:bigint) {
  const summary=node("summary","","session-line");
  summary.append(node("span",title),node("strong",deltaText(delta)));
  return summary;
}

function page<T>(title:string,items:T[],render:(item:T)=>HTMLElement) {
  const list=node("div","","spike-list");
  const more=node("button",copy.more,"text-button");
  more.type="button";
  list.append(node("h4",title),more);
  let offset=0;
  function append() {
    for (const item of items.slice(offset,offset+5)) list.insertBefore(render(item),more);
    offset+=5;
    more.hidden=offset>=items.length;
  }
  more.onclick=append;
  append();
  return list;
}

function projectRow(group:SessionGroup,indexId:string) {
  const row=node("details","","session-tool");
  const owner=group.owner;
  const name=owner.kind==="project"?pathName(owner.project):owner.kind==="shared"?copy.shared:copy.unmatched;
  row.append(line(name,BigInt(group.delta)));
  if(owner.kind==="project") row.append(node("p",owner.project,"report-path"));
  row.ontoggle=()=>{
    if(!row.open) return;
    row.ontoggle=null;
    addFamilies(row,group,indexId);
  };
  return row;
}

function toolRow(item:Spike,indexId:string) {
  const row=node("details","","spike-tool");
  const net=item.after-item.before;
  const summary=line(item.tool,item.peak);
  if(net!==item.peak) summary.firstElementChild!.append(node("small"," · "+copy.peak,"hint"));
  row.append(summary);
  row.ontoggle=()=>{
    if(!row.open) return;
    row.ontoggle=null;
    const sizes=formatBytes(String(item.before))+" → "+formatBytes(String(item.after));
    row.append(node("p",copy.tools+" · "+sizes+" ("+deltaText(net)+")","hint"));
    if(item.projects.length) row.append(page(copy.projects,item.projects,g=>projectRow(g,indexId)));
    else row.append(node("p",copy.missing,"hint"));
    if(item.roots.length) row.append(page(copy.roots,item.roots,root=>{
      const folder=node("details","","session-tool");
      folder.dataset.revealOwner="";
      folder.append(line(pathName(root.path),root.delta),node("p",root.path,"report-path"),
        node("p",formatBytes(root.before)+" → "+formatBytes(root.after),"hint"),revealActions([root.path]));
      return folder;
    }));
  };
  return row;
}

export function spikePanel(report:InspectionReport) {
  const panel=node("section","","panel session-panel spike-panel");
  const header=node("div","","session-line");
  const threshold=node("select"), label=node("label",copy.threshold);
  let selected=1000;
  try {selected=thresholdMb(localStorage.getItem(preference));} catch { /* Use the default for this view. */ }
  for(const mb of thresholds) threshold.add(new Option(formatBytes(String(mb*1_000_000)),String(mb)));
  threshold.value=String(selected);
  label.append(threshold);
  const status=node("span","","hint");
  status.setAttribute("role","status");
  header.append(node("h3",copy.title),status,label);
  const body=node("div");
  panel.append(header,body);
  function draw() {
    body.replaceChildren();
    const data=storageSpikes(report,selected);
    panel.classList.toggle("has-spikes",!!data?.rows.length);
    if(!data) {
      status.textContent=report.status!=="completed" || !report.totalSizeComplete || report.resultsTruncated
        ?copy.partial:copy.first;
      return;
    }
    status.textContent=data.rows.length?copy.toolsCount(data.rows.length):copy.none;
    const dates=[data.from,data.to].map(ms=>new Date(ms).toLocaleString("en-US",{dateStyle:"medium",timeStyle:"medium"}));
    const context=node("p",dates.join(" → ")+" · "+copy.net+" "+deltaText(data.net),"hint");
    if(data.rows.length) {
      body.append(context);
      for(const item of data.rows) body.append(toolRow(item,report.sizeIndexId));
      body.append(node("p",copy.note,"hint"));
    }
  }
  threshold.onchange=()=>{
    selected=thresholdMb(threshold.value);
    try {localStorage.setItem(preference,String(selected));} catch { /* Keep this view usable. */ }
    draw();
  };
  draw();
  return panel;
}
