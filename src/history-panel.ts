import {invoke} from "@tauri-apps/api/core";
import {formatBytes} from "./report";
import {formatMemory} from "./workspace-model";
import {percentText} from "./resource-cards";
import {boundaries,metrics,scale,summarize,type Bucket,type HistoryResult,type Metric,type Period} from "./history-model";
import {historyCopy as copy} from "./locales/en-history";
import "./history-panel.css";

function el<T extends keyof HTMLElementTagNameMap>(tag:T,text="",css="") {
  const node=document.createElement(tag);
  node.className=css;
  node.textContent=text;
  return node;
}

export function resourceValue(key:Metric,n:number) {
  if(key==="cpu"||key==="gpu") return percentText(n);
  const bytes=String(Math.round(n));
  return key==="ram"?formatMemory(bytes):formatBytes(bytes)+"/s";
}

function interval(at:number,period:Period,short=false) {
  const date=new Date(at);
  if(period==="week") return date.toLocaleDateString("en-US",short?{weekday:"short"}:{weekday:"short",month:"short",day:"numeric"});
  return date.toLocaleString("en-US",{hour:"2-digit",minute:"2-digit",hourCycle:"h23",
    ...(!short?{month:"short",day:"numeric",timeZoneName:"shortOffset"} as const:{})});
}

function lane(key:Metric,buckets:Bucket[],summary:Bucket) {
  const row=el("div","","history-row metric-"+key);
  const label=el("div","","history-metric");
  const note=el("small","","hint");
  label.append(el("strong",copy.metric[key]),note);
  const chart=el("div","","history-bars");
  chart.setAttribute("aria-hidden","true");
  const average=el("strong"),peak=el("strong");
  const high=scale(key,summary);
  const bars=buckets.map(bucket=>{
    const bar=el("span");
    const stat=bucket[key];
    if(stat) {
      const fill=el("i"),cap=el("i");
      bar.className="measured";
      fill.style.height=Math.min(100,stat.average*100/high)+"%";
      cap.style.height=Math.min(100,stat.peak*100/high)+"%";
      bar.append(cap,fill);
    }
    chart.append(bar);
    return bar;
  });
  row.append(label,chart,average,peak);
  let previous=-1;
  function select(index:number) {
    bars[previous]?.classList.remove("chosen");
    bars[index]?.classList.add("chosen");
    previous=index;
    const bucket=buckets[index]??summary;
    const stat=bucket[key];
    average.textContent=stat?resourceValue(key,stat.average):"—";
    peak.textContent=stat?resourceValue(key,stat.peak):"—";
    note.textContent=stat?(stat.partial?copy.partial(stat.count,bucket.samples):""):copy.unavailable;
    label.title=stat?copy.observed(stat.count,bucket.samples):copy.unavailable;
  }
  return {row,chart,select};
}

export function historyPanel(names:Map<string,string>) {
  const element=el("section","","panel history-panel");
  const heading=el("div","","history-heading");
  const tool=el("select"),picker=el("select");
  tool.setAttribute("aria-label",copy.tools);
  tool.add(new Option(copy.all,""));
  picker.setAttribute("aria-label",copy.choose);
  const ranges=el("div","","view-switch");
  ranges.setAttribute("role","group");
  ranges.setAttribute("aria-label",copy.period);
  let period:Period="hour";
  let selected:number|null=null;
  for(const id of ["hour","day","week"] as const) {
    const button=el("button",copy.range[id],"secondary");
    button.type="button";
    button.setAttribute("aria-pressed",String(period===id));
    button.onclick=()=>{
      if(period===id) return;
      period=id;
      for(const control of ranges.children) control.setAttribute("aria-pressed",String(control===button));
      void load(true);
    };
    ranges.append(button);
  }
  const state=el("p","","hint"),retry=el("button",copy.retry,"secondary");
  state.setAttribute("role","status");
  retry.type="button";
  retry.hidden=true;
  retry.onclick=()=>void load(true);
  const details=el("details","","history-notes");
  details.append(el("summary",copy.explain),el("p",copy.method),el("p",copy.coverage),el("p",copy.partialNote));
  const graph=el("div","","history-grid");
  const toolbar=el("div","","history-heading");
  const caption=el("span","","hint");
  toolbar.append(caption,picker);
  heading.append(el("h2",copy.title),tool,ranges);
  element.append(heading,state,retry,toolbar,graph,details);
  tool.onchange=()=>void load(true);

  function draw(data:HistoryResult,edges:number[]) {
    const id=tool.value;
    const ids=[...new Set([...data.toolIds,...(id?[id]:[])])].sort();
    if(JSON.stringify(Array.from(tool.options).slice(1).map(o=>o.value))!==JSON.stringify(ids)) {
      tool.replaceChildren(new Option(copy.all,""),...ids.map(id=>new Option(names.get(id)??id,id)));
      tool.value=id;
    }
    const summary=summarize(data.buckets);
    state.hidden=!!summary.samples;
    graph.hidden=toolbar.hidden=!summary.samples;
    if(!summary.samples) {
      state.textContent=copy.empty;
      return;
    }
    const times=edges.slice(0,-1);
    if(selected!==null && !times.includes(selected)) selected=null;
    if(picker.options[1]?.value!==String(times[0]) || picker.options.length!==times.length+1) {
      picker.replaceChildren(new Option(copy.whole,""),...times.map(at=>new Option(interval(at,period),String(at))));
    }
    picker.value=selected===null?"":String(selected);
    const header=el("div","","history-row history-axis");
    const ticks=el("div");
    for(const i of [0,Math.floor(times.length/2),times.length-1]) {
      ticks.append(el("span",interval(times[i],period,true)));
    }
    header.append(el("span",copy.step[period]),ticks,el("span",copy.average),el("span",copy.peak));
    const lanes=metrics.map(key=>lane(key,data.buckets,summary));
    graph.replaceChildren(header,...lanes.map(l=>l.row),el("p",copy.legend,"hint"));
    function inspect(index:number) {
      for(const l of lanes) l.select(index);
      const bucket=data.buckets[index]??summary;
      const when=times[index]===undefined?interval(times[0],period)+" – "+interval(lastRead,period,true):picker.options[index+1].text;
      caption.textContent=when+" · "+copy.readings(bucket.samples);
    }
    const restore=()=>inspect(selected===null?-1:times.indexOf(selected));
    picker.onchange=()=>{
      selected=picker.value?Number(picker.value):null;
      restore();
    };
    for(const {chart} of lanes) {
      function indexAt(e:MouseEvent) {
        const rect=chart.getBoundingClientRect();
        return Math.min(times.length-1,Math.max(0,Math.floor((e.clientX-rect.left)*times.length/rect.width)));
      }
      chart.onpointermove=e=>inspect(indexAt(e));
      chart.onpointerleave=restore;
      chart.onclick=e=>{
        const at=times[indexAt(e)];
        selected=selected===at?null:at;
        picker.value=selected===null?"":String(selected);
        restore();
      };
    }
    restore();
  }

  let generation=0,lastRead=0,loading=false;
  async function load(reset:boolean) {
    const version=++generation;
    loading=true;
    retry.hidden=true;
    lastRead=Date.now();
    if(reset) {
      selected=null;
      state.hidden=false;
      graph.hidden=toolbar.hidden=true;
      state.textContent=copy.loading;
    }
    const edges=boundaries(period,lastRead);
    try {
      const data=await invoke<HistoryResult>("resource_history",{toolId:tool.value||null,boundaries:edges});
      if(version!==generation) return;
      if(data.buckets.length!==edges.length-1) throw new Error();
      draw(data,edges);
    } catch {
      if(version!==generation) return;
      state.textContent=copy.failed;
      state.hidden=retry.hidden=false;
      graph.hidden=toolbar.hidden=true;
    } finally {if(version===generation) loading=false;}
  }
  return {
    element,
    open:()=>void load(true),
    sample:()=>{
      const age=Date.now()-lastRead;
      if(element.isConnected && !loading && (age<0 || age>=(graph.hidden?5000:15000))) void load(false);
    },
  };
}
