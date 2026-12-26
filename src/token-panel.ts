import {invoke,isTauri} from "@tauri-apps/api/core";
import {agentCopy} from "./locales/en-agent-insights";
import {tokenCopy as copy} from "./locales/en-tokens";
import {node,toggle} from "./usage-panel";
import {projectLabels} from "./usage-model";
import {toolLogo} from "./tool-logos";
import {calendarRange,categories,formatShare,formatTokens,localToday,tokenGroups,type Amount,type Axis,type CalendarPeriod,type TokenRange,type TokenRow,type TokenReport} from "./token-model";
import "./token-panel.css";

function button(label:string,cls="secondary") {
  const el=node("button",label,cls);
  el.type="button";
  return el;
}

type Period="all"|CalendarPeriod|"custom";
const calendarDate=new Intl.DateTimeFormat("en-US",{dateStyle:"medium",timeZone:"UTC"});
const dateLabel=(day:string)=>calendarDate.format(new Date(day+"T00:00:00Z"));

function dateControls(change:()=>void) {
  const element=node("div","","history-heading token-dates");
  const custom=node("div","","token-custom");
  const pager=node("div","","token-pager");
  const caption=node("span");
  const previous=button("‹"),next=button("›");
  previous.setAttribute("aria-label",copy.previous);
  next.setAttribute("aria-label",copy.next);
  const current=button(copy.current.day,"text-button");
  pager.append(previous,caption,next,current);
  const field=(title:string)=>{
    const label=node("label",title);
    const input=node("input");
    input.type="date";input.required=true;
    label.append(input);custom.append(label);
    return input;
  };
  const from=field(copy.from),to=field(copy.to);
  let period:Period="all",anchor=localToday();
  let range:TokenRange|undefined;
  function sync() {
    custom.hidden=period!=="custom";
    pager.hidden=period==="custom"||period==="all";
    if(period==="all")range=undefined;
    else if(period==="custom") {
      range={start:from.value,end:to.value};
    } else {
      range=calendarRange(period,anchor);
      caption.textContent=period==="day"?dateLabel(range.start):dateLabel(range.start)+" – "+dateLabel(range.end);
      next.disabled=range.end>=localToday();
      current.textContent=copy.current[period];
      current.hidden=next.disabled;
    }
  }
  const presets=toggle<Period>(copy.period,["all","day","week","month","custom"],copy,value=>{
    if(value==="custom"&&(!from.value||!to.value)) {
      from.value=range?.start??localToday();
      to.value=range?.end??localToday();
    }
    if(period==="all"||period==="custom")anchor=localToday();
    period=value;sync();change();
  });
  function move(step:number) {
    if(period==="all"||period==="custom")return;
    anchor=step?calendarRange(period,anchor,step).start:localToday();
    sync();change();
  }
  previous.onclick=()=>move(-1);
  next.onclick=()=>move(1);
  current.onclick=()=>move(0);
  from.onchange=to.onchange=()=>{sync();change();};
  element.append(presets,pager,custom);
  sync();
  return {element,get range(){return range;},get invalid(){
    return period==="custom"&&(!from.value||!to.value||from.value>to.value||
      from.value.length!==10||to.value.length!==10);
  }};
}

export function tokenDashboard(names:Map<string,string>,scanTime:()=>number|undefined) {
  const element=node("section","","panel token-panel");
  const header=node("div","","history-heading");
  const read=button(copy.read);
  read.disabled=!isTauri();
  header.append(node("h2",copy.title),read);
  const status=node("p",copy.intro,"hint");
  status.setAttribute("role","status");
  const body=node("div","","token-body");
  const notes=node("details","","history-notes");
  notes.append(node("summary",copy.notes),...[copy.counting,copy.dates,copy.bounds,copy.attribution].map(text=>node("p",text)));
  element.append(header,status,body,notes);
  const exact=node("input");
  exact.type="checkbox";
  const display=node("label","","token-display");
  display.append(exact,copy.exact);
  const name=(id:string)=>names.get(id)??id;
  const model=(row:Pick<TokenRow,"model">)=>row.model??copy.missingModel;
  let request=0;
  let refreshRange:(()=>void)|undefined;
  const dates=dateControls(()=>refreshRange?.());

  function show(report:TokenReport) {
    let axis:Axis="projects",visible=30;
    const open=new Map<string,number>();
    const projects=projectLabels(report.rows,copy.missingProject);
    const project=(row:Pick<TokenRow,"projectId">)=>row.projectId?projects.get(row.projectId)??copy.missingProject:copy.missingProject;
    const overview=node("div","","token-overview");
    const toolbar=node("div","","history-heading");
    const notice=node("p","","hint token-notice");
    notice.setAttribute("role","status");
    let data=tokenGroups(report.rows,axis,dates.range);
    const tableArea=node("div","","token-table");
    const controls=toggle<Axis>(copy.group,["projects","tools","models"],copy,value=>{
      axis=value;open.clear();refreshRange?.();
    });
    toolbar.append(controls,display);
    body.replaceChildren(dates.element,notice,overview,toolbar,tableArea);
    refreshRange=()=>{
      visible=30;
      data=tokenGroups(report.rows,axis,dates.range);
      draw();
    };

    function counter(value:number) {
      const text=node("span",formatTokens(value,exact.checked));
      text.title=formatTokens(value,true);
      return text;
    }

    function cells(tr:HTMLTableRowElement,amount:Amount) {
      const total=tr.insertCell();
      total.dataset.label=copy.tokens;
      total.append(counter(amount.tokens));
      const share=tr.insertCell();
      share.dataset.label=copy.share;
      const bar=node("progress");
      bar.max=data.total.tokens;
      bar.value=amount.tokens;
      bar.setAttribute("aria-hidden","true");
      share.append(formatShare(amount.tokens,data.total.tokens),bar);
      for(const key of categories) {
        const cell=tr.insertCell();
        cell.dataset.label=agentCopy.counts[key];
        cell.append(counter(amount.usage[key]));
      }
    }

    function draw() {
      const {total,groups,undated}=data;
      const empty=dates.invalid||!total.tokens;
      overview.hidden=toolbar.hidden=tableArea.hidden=empty;
      notice.textContent=dates.invalid?copy.invalidRange:[
        empty?(dates.range?copy.emptyRange:copy.none):"",
        undated?copy.undated(formatTokens(undated,exact.checked),!!dates.range):"",
      ].filter(Boolean).join(" ");
      if(empty) {
        tableArea.replaceChildren();overview.replaceChildren();return;
      }
      overview.replaceChildren();
      for(const key of ["tokens",...categories] as const) {
        const metric=node("div");
        const value=node("strong");
        value.append(counter(key==="tokens"?total.tokens:total.usage[key]));
        metric.append(node("span",key==="tokens"?copy.total:agentCopy.counts[key]),value);
        overview.append(metric);
      }
      const table=node("table");
      table.setAttribute("aria-label",copy[axis]+" · "+copy.title);
      const head=table.createTHead().insertRow();
      for(const label of [copy[axis],copy.tokens,copy.share,...categories.map(k=>agentCopy.counts[k])]) {
        const cell=node("th",label);cell.scope="col";head.append(cell);
      }
      const list=table.createTBody();
      for(const group of groups.slice(0,visible)) {
        const row=group.entries[0];
        const label=axis==="tools"?name(row.toolId):axis==="projects"?project(row):model(row);
        const main=list.insertRow();
        const th=node("th");th.scope="row";
        const expand=button(label,"text-button token-expand");
        expand.setAttribute("aria-expanded",String(open.has(group.id)));
        if(axis==="tools")expand.prepend(toolLogo(row.toolId,18));
        expand.onclick=()=>{
          if(open.has(group.id))open.delete(group.id);else open.set(group.id,30);
          const position=main.sectionRowIndex;
          draw();
          tableArea.querySelector<HTMLButtonElement>("tbody tr:nth-child("+(position+1)+") button")?.focus({preventScroll:true});
        };
        th.append(expand);main.append(th);cells(main,group);
        const limit=open.get(group.id);
        if(!limit)continue;
        const entries=group.entries.sort((a,b)=>b.tokens-a.tokens);
        for(const item of entries.slice(0,limit)) {
          const child=list.insertRow();child.className="token-child";
          const identity=node("th");identity.scope="row";
          const parts=[axis!=="projects"&&project(item),axis!=="tools"&&name(item.toolId),axis!=="models"&&model(item)];
          identity.append(node("span",parts.filter(Boolean).join(" · ")));
          child.append(identity);cells(child,item);
        }
        if(group.entries.length>limit) {
          const next=list.insertRow(),cell=next.insertCell();
          cell.colSpan=7;
          const more=button(copy.more,"text-button");
          more.onclick=()=>{
            const position=main.sectionRowIndex;
            open.set(group.id,limit+30);draw();
            tableArea.querySelector<HTMLButtonElement>("tbody tr:nth-child("+(position+1)+") button")?.focus({preventScroll:true});
          };
          cell.append(more);
        }
      }
      tableArea.replaceChildren(table);
      if(groups.length>visible) {
        const more=button(copy.more);
        more.onclick=()=>{visible+=30;draw();};
        tableArea.append(more);
      }
    }
    exact.onchange=draw;
    draw();
  }

  function reset() {
    request++;
    refreshRange=undefined;
    exact.onchange=null;
    read.disabled=!isTauri();read.textContent=copy.read;
    status.textContent=copy.intro;body.replaceChildren();
  }
  read.onclick=async()=>{
    const id=++request;
    refreshRange=undefined;
    exact.onchange=null;
    read.disabled=true;
    status.textContent=copy.reading;
    body.replaceChildren();
    try {
      const report=await invoke<TokenReport>("token_usage");
      if(id!==request)return;
      const expected=scanTime();
      if(expected&&expected!==report.scannedAtMs)throw new Error(copy.refreshScan);
      const {codex,claude}=report;
      const info=[copy.scan+" · "+new Date(report.scannedAtMs).toLocaleString("en-US"),copy.logs(codex.files+claude.files,codex.skipped+claude.skipped)];
      if(codex.skipped||codex.partial||claude.skipped||claude.partial)info.push(copy.partial);
      if(report.rows.length)show(report);else info.push(copy.none);
      status.textContent=info.join(" · ");
      read.textContent=copy.refresh;
    } catch(error) {if(id===request)status.textContent=String(error);}
    finally {if(id===request)read.disabled=!isTauri();}
  };
  return {element,read,reset};
}
