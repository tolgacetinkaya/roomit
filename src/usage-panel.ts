import {invoke} from "@tauri-apps/api/core";
import {icon} from "./icons";
import {toolLogo} from "./tool-logos";
import {usageCopy as copy} from "./locales/en-usage";
import {metrics} from "./history-model";
import {resourceValue} from "./history-panel";
import {usageDays,usageGroups,projectLabels,type Grouping,type Measure,type Sort,type UsagePeriod,type UsageReport,type UsageRow} from "./usage-model";
import "./usage-panel.css";

export function node<K extends keyof HTMLElementTagNameMap>(tag:K,text="",cls="") {
  const element=document.createElement(tag);
  element.className=cls;
  element.textContent=text;
  return element;
}

function picker<T extends string>(label:string,options:readonly T[],labels:Record<T,string>,change:(value:T)=>void) {
  const select=node("select");
  select.setAttribute("aria-label",label);
  for(const option of options) select.add(new Option(labels[option],option));
  select.onchange=()=>change(select.value as T);
  return select;
}

export function toggle<T extends string|number>(label:string,options:readonly T[],labels:Record<T,string>,change:(value:T)=>void) {
  const group=node("div","","view-switch");
  group.setAttribute("role","group");
  group.setAttribute("aria-label",label);
  for(const option of options) {
    const button=node("button",labels[option],"secondary");
    button.type="button";
    button.setAttribute("aria-pressed",String(option===options[0]));
    button.onclick=()=>{
      if(button.getAttribute("aria-pressed")==="true")return;
      for(const child of group.children)child.setAttribute("aria-pressed",String(child===button));
      change(option);
    };
    group.append(button);
  }
  return group;
}

function daily(row:UsageRow,days:number[],date:Intl.DateTimeFormat,time:Intl.DateTimeFormat) {
  const block=node("div","","usage-daily");
  block.append(node("span",copy.last+" "+time.format(row.lastSeenMs)));
  if(days.length===1)return block;
  const bars=node("div","","usage-days");
  const max=Math.max(1,...row.dailyMs.map(n=>n??0));
  const labels:string[]=[];
  row.dailyMs.forEach((ms,i)=>{
    const bar=node("span");
    bar.title=date.format(days[i])+" · "+(ms===null?copy.missing:copy.duration(ms));
    labels.push(bar.title);
    if(ms!==null) {
      const fill=node("i");
      fill.style.height=ms*100/max+"%";
      bar.append(fill);
    }
    bars.append(bar);
  });
  bars.setAttribute("role","img");
  bars.setAttribute("aria-label",copy.breakdown+". "+labels.join(", "));
  block.append(node("span",copy.breakdown),node("span",date.format(days[0])),bars,node("span",date.format(days[days.length-1])));
  return block;
}

export function usagePanel(names:Map<string,string>) {
  const element=node("section","","panel usage-panel");
  const heading=node("div","","history-heading");
  const filters=node("div","","history-heading usage-filters");
  const status=node("p","","hint");
  status.setAttribute("role","status");
  const retry=node("button",copy.retry,"secondary");
  retry.type="button";
  retry.onclick=()=>void load(true);
  const result=node("div","","usage-results");
  const summary=node("strong");
  const sortLabel=node("label",copy.sort);
  const notes=node("details","","history-notes");
  notes.append(node("summary",copy.details),...[copy.method,copy.ownership,copy.metrics,copy.gpu,copy.network,copy.privacy].map(text=>node("p",text)));
  let grouping:Grouping="tools",period:UsagePeriod=1,sort:Sort="time",measure:Measure="average";
  let report:UsageReport|null=null,days:number[]=[];
  let version=0,loading=false,lastRead=0;
  const expanded=new Set<string>();
  heading.append(node("h2",copy.title),
    toggle<Grouping>(copy.grouping,["tools","projects"],copy,value=>{
      grouping=value;expanded.clear();render();
    }),
    toggle<UsagePeriod>(copy.period,[1,7,30],copy.ranges,value=>{
      period=value;void load(true);
    }));
  sortLabel.append(picker<Sort>(copy.sort,["time",...metrics],copy.columns,value=>{sort=value;render();}));
  filters.append(summary,sortLabel,picker<Measure>(copy.measure,["average","peak"],copy,value=>{measure=value;render();}));
  element.append(heading,status,retry,filters,result,notes);

  function render() {
    if(!report)return;
    const {total,rows}=report;
    if(!total) {
      status.hidden=false;
      status.textContent=report.samples?copy.noTools:copy.empty;
      filters.hidden=result.hidden=true;
      result.replaceChildren();
      return;
    }
    status.hidden=true;
    filters.hidden=result.hidden=false;
    summary.textContent=copy.summary(copy.duration(total.runningMs),copy.duration(report.monitoredMs));
    const date=new Intl.DateTimeFormat("en-US",{month:"short",day:"numeric"});
    const time=new Intl.DateTimeFormat("en-US",{month:"short",day:"numeric",hour:"numeric",minute:"2-digit"});
    const groups=usageGroups(rows,grouping,sort,measure);
    const projects=projectLabels(rows,copy.unassigned);
    const top=Math.max(1,total.runningMs);
    const table=node("table");
    const head=table.createTHead().insertRow();
    const subject=grouping==="tools"?copy.tools:copy.projects;
    table.setAttribute("aria-label",subject+" · "+copy[measure]);
    const labels=[subject,copy.columns.time,...metrics.map(key=>copy.columns[key])];
    for(const label of labels) {
      const cell=node("th",label);
      cell.scope="col";
      head.append(cell);
    }
    const body=table.createTBody();
    const rowButtons=new Map<string,HTMLButtonElement>();
    const focus=document.activeElement;
    const focused=focus instanceof HTMLButtonElement && result.contains(focus)?focus.dataset.row:undefined;

    function addRow(row:UsageRow,kind:Grouping,parentId?:string) {
      const tr=body.insertRow();
      const key=kind==="tools"?row.toolId!:row.projectId!;
      const name=kind==="tools"?(names.get(key)??key):(projects.get(key)??copy.unassigned);
      const label=node("th");
      label.scope="row";
      tr.append(label);
      const title=node("span",name,"usage-name");
      title.title=key==="?"?copy.unknownHint:name;
      const image=kind==="tools"?toolLogo(key,19):icon("project");
      if(parentId!==undefined) {
        tr.className="usage-child";
        const inner=node("span","","usage-child-name");
        inner.append(image,title);
        label.append(inner);
      } else {
        const button=node("button","","text-button usage-expand");
        button.type="button";
        button.dataset.row=key;
        rowButtons.set(key,button);
        button.setAttribute("aria-expanded",String(expanded.has(key)));
        button.append(image,title);
        button.onclick=()=>{
          if(expanded.has(key))expanded.delete(key);else expanded.add(key);
          render();
        };
        label.append(button);
      }
      const elapsed=tr.insertCell();
      elapsed.className="usage-time";
      elapsed.textContent=copy.duration(row.runningMs);
      elapsed.title=copy.days(row.dailyMs.filter(n=>n!==null).length)+" · "+copy.last+" "+time.format(row.lastSeenMs);
      const track=node("span","","usage-track");
      const fill=node("i");
      fill.style.width=Math.min(100,row.runningMs*100/top)+"%";
      track.append(fill);elapsed.append(track);
      for(const metric of metrics) {
        const stat=row.metrics[metric];
        const cell=tr.insertCell();
        cell.dataset.metric=copy.columns[metric];
        if(!stat) {
          cell.textContent="—";
          cell.title=copy.missing;
        } else {
          cell.textContent=resourceValue(metric,stat[measure]);
          if(stat.partial) {
            const note=node("small",copy.partial);
            note.title=stat.count+"/"+row.metrics.samples+" · "+copy.metrics;
            cell.append(note);
          }
        }
      }
    }
    for(const {id,row,children} of groups) {
      addRow(row,grouping);
      if(!expanded.has(id))continue;
      const info=body.insertRow().insertCell();
      info.colSpan=labels.length;
      info.className="usage-detail";
      info.append(daily(row,days,date,time));
      for(const child of children)addRow(child,grouping==="tools"?"projects":"tools",id);
    }
    const note=grouping==="projects"&&projects.has("?")?copy.unknownHint+" "+copy.scope:copy.scope;
    result.replaceChildren(table,node("p",note,"hint"));
    if(focused)rowButtons.get(focused)?.focus({preventScroll:true});
  }

  async function load(reset:boolean) {
    const request=++version;
    loading=true;
    retry.hidden=true;
    const now=Date.now();
    lastRead=now;
    const nextDays=usageDays(period,now);
    if(reset) {
      report=null;
      status.hidden=false;
      status.textContent=copy.loading;
      result.hidden=filters.hidden=true;
    }
    try {
      const data=await invoke<UsageReport>("ai_usage",{days:nextDays});
      if(request!==version)return;
      report=data;days=nextDays;
      render();
    } catch {
      if(request!==version)return;
      status.textContent=copy.error;
      status.hidden=retry.hidden=false;
      result.hidden=filters.hidden=true;
      report=null;
    } finally {
      if(request===version)loading=false;
    }
  }
  return {
    element, open:()=>void load(true),
    sample:()=>{
      const age=Date.now()-lastRead;
      const refreshMs=report?.total?.runningMs?15000:3000;
      if(element.isConnected && !loading && (age<0 || age>=refreshMs))void load(false);
    }
  };
}
