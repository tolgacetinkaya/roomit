import { pathName } from "./groups";
import { invoke } from "@tauri-apps/api/core";
import { formatBytes, type SessionAgent, type SessionFamily, type SessionGroup, type SessionInsights } from "./report";
import { revealActions } from "./reveal";
import { sessionCopy as copy } from "./locales/en-sessions";
import { byProject, type SessionProject } from "./session-projects";
import "./session-panel.css";

function node<T extends keyof HTMLElementTagNameMap>(tag:T, text="", className="") {
  const el=document.createElement(tag);
  el.className=className;
  el.textContent=text;
  return el;
}

function signed(n:bigint) {
  return (n > 0n ? "+" : n < 0n ? "−" : "") + formatBytes(String(n < 0n ? -n : n));
}

function label(group:Pick<SessionGroup,"owner">) {
  const owner=group.owner;
  return owner.kind==="project" ? pathName(owner.project)
    : owner.kind==="reclassified" ? copy.changed : copy[owner.kind];
}

function familyRow(item:SessionFamily, database:boolean, indexId:string) {
  const row=node("details","","session-family");
  row.dataset.revealOwner="";
  const line=node("summary","","session-line");
  const name=item.thread ? item.thread.slice(-12) : pathName(item.largestPath);
  line.append(node("span",name));
  if(item.descendants) line.append(node("small",copy.descendants(item.descendants)));
  const change=item.delta!==null ? " · "+signed(BigInt(item.delta)) : "";
  line.append(node("strong",database ? copy.dbLabel : formatBytes(item.bytes)+change));
  row.append(line);
  const treeId=item.treeId;
  if(treeId && item.descendants && !database) {
    const largest=revealActions([item.largestPath]);
    largest.prepend(node("small",copy.largest+" · "+pathName(item.largestPath),"hint"));
    row.append(largest);
    row.ontoggle=()=>{
      if(!row.open) return;
      row.ontoggle=null;
      agentTree(row,indexId,treeId);
    };
    return row;
  }
  if(item.thread && item.thread!==name) row.append(node("p",item.thread,"report-path"));
  if(item.descendants && !item.parentMeasured) row.append(node("p",copy.outside,"hint"));
  if(!database) row.append(node("p",copy.files(item.count)+" · "+copy.largest,"hint"));
  row.append(node("p",item.largestPath,"report-path"),revealActions([item.largestPath]));
  return row;
}

function pages<T>(row:HTMLElement, count:number, loadItems:(offset:number)=>Promise<T[]>,
  render:(item:T)=>HTMLElement, range:typeof copy.range) {
  const list=node("div");
  const status=node("p","","hint");
  status.setAttribute("role","status");
  const controls=node("div","","session-line");
  const previous=node("button",copy.previousPage,"text-button");
  const next=node("button",copy.nextPage,"text-button");
  const last=node("button",copy.lastPage,"text-button");
  const retry=node("button",copy.retryPage,"text-button");
  const pageSize=10;
  for(const button of [previous,next,last,retry]) button.type="button";
  controls.append(previous,next,last,retry);
  async function load(offset:number) {
    previous.disabled=next.disabled=last.disabled=true;
    controls.hidden=count<=pageSize;
    retry.hidden=true;
    status.textContent=copy.loading;
    try {
      const items=await loadItems(offset);
      if(!items.length) throw new Error();
      if(!row.isConnected) return;
      list.replaceChildren(...items.map(render));
      const end=offset+items.length;
      status.textContent=range(offset+1,end,count);
      previous.disabled=offset===0;
      next.disabled=end>=count;
      last.disabled=end>=count;
      previous.onclick=()=>void load(Math.max(0,offset-pageSize));
      next.onclick=()=>void load(end);
      last.onclick=()=>void load(Math.floor((count-1)/pageSize)*pageSize);
    } catch {
      status.textContent=copy.retry;
      controls.hidden=retry.hidden=false;
      retry.onclick=()=>void load(offset);
    }
  }
  row.append(status,controls,list);
  void load(0);
}

function agentTree(container:HTMLDetailsElement,indexId:string,treeId:number) {
  function branch(parent:string|null, count:number, depth:number) {
    const list=node("div","","agent-branch");
    if(depth>0 && depth<=4) list.classList.add("agent-indent");
    pages(list,count,
      offset=>invoke<SessionAgent[]>("session_agents",{indexId,treeId,parent,offset}),
      item=>agent(item,depth),parent===null||count<=10?()=>"":copy.agentRange);
    return list;
  }

  function agent(item:SessionAgent, depth:number) {
    const row=node("details","","agent-row");
    row.dataset.revealOwner="";
    const line=node("summary","","session-line");
    const title=depth===0?copy.main:copy.subagent;
    line.append(node("span",title+" · "+item.thread.slice(-12)));
    if(item.children) line.append(node("small",copy.children(item.children)));
    const delta=item.delta===null?"":" · "+signed(BigInt(item.delta));
    line.append(node("strong",item.bytes===null?copy.notMeasured:formatBytes(item.bytes)+delta));
    row.append(line);
    if(item.thread.length>12) row.append(node("p",item.thread,"report-path"));
    if(item.largestPath) {
      if(item.count>1) row.append(node("small",copy.files(item.count)+" · "+copy.largest,"hint"));
      row.append(node("p",item.largestPath,"report-path"),revealActions([item.largestPath]));
    } else row.append(node("p",copy.missingAgent,"hint"));
    if(item.children) {
      row.ontoggle=()=>{
        if(!row.open) return;
        row.ontoggle=null;
        row.append(branch(item.thread,item.children,depth+1));
      };
    }
    if(depth===0) row.open=true;
    return row;
  }
  container.append(node("h4",copy.explorer),node("p",copy.ownSize,"hint"),branch(null,1,0));
}

export function addFamilies(row:HTMLDetailsElement,group:SessionGroup,indexId:string) {
  pages(row,group.families,
    offset=>invoke<SessionFamily[]>("session_families",{indexId,project:group.page,offset}),
    item=>familyRow(item,group.tool==="opencode",indexId),copy.range);
}

function toolName(group:SessionGroup) {
  return copy.tools[group.tool??"codex"]??group.tool??copy.tools.codex;
}

function toolRow(group:SessionGroup,growth:boolean,indexId:string) {
  const row=node("details","","session-tool");
  const summary=node("summary","","session-line");
  const database=group.tool==="opencode";
  summary.append(node("span",toolName(group)));
  if(!database && group.count) summary.append(node("small",copy.files(group.count),"hint"));
  summary.append(node("strong",database ? copy.records(group.families)
    : growth ? signed(BigInt(group.delta)) : formatBytes(group.bytes)));
  row.append(summary);
  if(group.families) {
    let loaded=false;
    row.addEventListener("toggle",()=>{
      if(!row.open || loaded) return;
      loaded=true;
      addFamilies(row,group,indexId);
    });
  } else if(group.largestPath) {
    row.append(node("p",group.largestPath,"report-path"),revealActions([group.largestPath]));
  } else return summary;
  return row;
}

function groupRow(group:SessionProject, growth:boolean, max:bigint, indexId:string) {
  const row=node("details","","session-row");
  row.dataset.revealOwner="";
  const summary=node("summary");
  const value=group.value??0n;
  const track=node("span","","size-track");
  const fill=node("span");
  fill.style.width=Number(max ? (value<0n?-value:value)*1000n/max : 0n)/10+"%";
  if(value<0n) fill.className="decrease";
  track.append(fill);
  summary.append(node("strong",label(group)),node("small",group.tools.length>1?
    copy.toolsCount(group.tools.length):toolName(group.tools[0]),"hint"));
  if(group.value===null) summary.append(node("strong",copy.records(group.records)));
  else summary.append(track,node("strong",growth?signed(value):formatBytes(String(value))));
  row.append(summary);
  if(group.owner.kind==="project") row.append(node("p",group.owner.project,"report-path"));
  else row.append(node("p",copy.reason[group.owner.kind],"hint"));
  for(const tool of group.tools) row.append(toolRow(tool,growth,indexId));
  return row;
}

export function sessionPanel(data:SessionInsights, query:string, compact:boolean, indexId:string) {
  const panel=node("section","","panel session-panel");
  const head=node("div","","session-line");
  head.append(node("h3",copy.title));
  panel.append(head);
  if(data.incomplete) {
    panel.append(node("p",copy.unavailable,"hint"));
  }
  if(data.opencodeUnavailable) panel.append(node("p",copy.dbMissing,"hint"));
  if(!data.groups.length) return panel;
  const comparable=!data.incomplete && data.previousMs!==null;
  let growth=comparable;
  const total=node("strong");
  head.append(total);
  const description=node("p","","hint");
  const toolbar=node("div","","session-line");
  const list=node("div");
  const more=node("button",copy.more,"text-button");
  more.type="button";
  panel.append(description,toolbar,list,more);
  const size=node("button",copy.size,"text-button"), change=node("button",copy.growth,"text-button");
  const tools=new Set(data.groups.map(group=>group.tool??"codex"));
  const filter=node("select");
  if(tools.size>1) {
    filter.setAttribute("aria-label",copy.filter);
    filter.add(new Option(copy.all,""));
    for(const id of Object.keys(copy.tools)) if(tools.has(id)) filter.add(new Option(copy.tools[id],id));
    filter.onchange=draw;
    toolbar.append(filter);
  }
  if(comparable) {
    size.type=change.type="button";
    size.onclick=()=>{growth=false;draw()};
    change.onclick=()=>{growth=true;draw()};
    toolbar.append(change,size);
  }
  function draw() {
    list.replaceChildren();
    const needle=query.trim().toLowerCase();
    const selected=data.groups.filter(g=>(!filter.value || filter.value===(g.tool??"codex")) &&
      (!needle || (toolName(g)+" "+label(g)+" "+(g.owner.kind==="project"?g.owner.project:"")).toLowerCase().includes(needle)));
    const measured=selected.some(g=>g.tool!=="opencode");
    const showGrowth=growth&&measured;
    const rows=byProject(selected,showGrowth);
    const sum=rows.reduce((n,row)=>n+(row.value??0n),0n);
    const files=selected.reduce((n,g)=>n+g.count,0);
    const records=rows.reduce((n,row)=>n+row.records,0);
    total.textContent=!rows.length?"":!measured?copy.records(records):showGrowth?signed(sum)
      :(data.incomplete?copy.partial+" · ":"")+formatBytes(String(sum));
    description.textContent=measured?(showGrowth?copy.previous(new Date(data.previousMs!).toLocaleString())+
      (filter.value || needle?"":" · "+copy.totals(formatBytes(data.added),formatBytes(data.removed)))
      :copy.files(files)+(comparable||data.incomplete?"":" · "+copy.baseline)):"";
    if(records) description.textContent+=measured?" · "+copy.records(records)+" ("+copy.dbLabel.toLowerCase()+")":copy.dbNotice;
    change.hidden=size.hidden=!measured;
    change.setAttribute("aria-pressed",String(growth));
    size.setAttribute("aria-pressed",String(!growth));
    const max=rows.reduce((m,g)=>{
      const n=g.value??0n;
      return n>m?n:-n>m?-n:m;
    },0n);
    let offset=0;
    function appendPage(count:number) {
      for (const group of rows.slice(offset,offset+count)) list.append(groupRow(group,showGrowth,max,indexId));
      offset+=count;
      more.hidden=offset>=rows.length;
    }
    if(!rows.length) list.append(node("p",copy.empty,"hint"));
    more.onclick=()=>appendPage(20);
    appendPage(compact?3:5);
  }
  draw();
  if(data.metadataMissing) panel.append(node("p",copy.metadata,"hint"));
  const details=node("details","","additional-details");
  details.append(node("summary",copy.coverage),node("p",copy.logical,"hint"),
    node("p",copy.reason.project,"hint"),node("p",copy.evidence,"hint"));
  if(data.reclassified) details.append(node("p",copy.reclassified(data.reclassified),"hint"));
  if(data.aliases) details.append(node("p",copy.aliases(data.aliases),"hint"));
  panel.append(details);
  return panel;
}
