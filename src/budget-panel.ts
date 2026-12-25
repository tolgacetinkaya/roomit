import {invoke} from "@tauri-apps/api/core";
import catalog from "./ai-catalog.json";
import {budgetCopy as copy} from "./locales/en-budgets";
import {macTelemetry,telemetryCopy} from "./locales/en-telemetry";
import "./budgets.css";

const keys = ["cpuPercent", "ramGib", "gpuPercent"] as const;
type Metric = typeof keys[number];
type Limits = Record<Metric,number|null>;
type Rules = Record<string,Limits>;
export type BudgetRow = {
  toolId: string;
  limits: Limits;
  usage: Limits & {gpuPartial:boolean};
  status: Record<Metric,string>;
  recommendation:"not_detected"|"defer_parallel_work"|"check_usage_first"|"within_budget";
};

function el<K extends keyof HTMLElementTagNameMap>(tag:K, label="") {
  const node=document.createElement(tag);
  node.textContent=label;
  return node;
}

export function installBudgets() {
  const trigger=el("button",copy.trigger);
  trigger.type="button";
  trigger.className="secondary";
  trigger.setAttribute("aria-haspopup","dialog");
  trigger.hidden=true;
  document.querySelector(".heading-actions")!.prepend(trigger);
  const dialog=el("dialog"), title=el("h2",copy.title), form=el("form");
  title.id="budget-title";
  dialog.className="resource-alert-settings budget-settings";
  dialog.setAttribute("aria-labelledby",title.id);
  const table=el("table"), head=table.createTHead().insertRow(), body=table.createTBody();
  for(const label of [copy.tool,...keys.map(k=>copy[k])]) head.append(el("th",label));
  const rows=catalog.map(tool=>{
    const row=body.insertRow(), name=el("th",tool.name), state=el("small");
    name.scope="row";
    name.append(state);
    row.append(name);
    const fields=keys.map(key=>{
      const cell=row.insertCell(), input=el("input"), value=el("small");
      input.type="number";
      input.min=input.step=key==="ramGib"?"0.01":"1";
      input.max=key==="ramGib"?"65536":"100";
      input.placeholder="—";
      input.setAttribute("aria-label",tool.name+" · "+copy[key]);
      cell.append(input,value);
      return {input,value,key};
    });
    return {id:tool.id,row,state,fields};
  });
  const time=el("p"), message=el("p"), actions=el("footer"), save=el("button",copy.save);
  const close=el("button",copy.close), clear=el("button",copy.clear);
  message.setAttribute("role","status");
  close.type=clear.type="button";
  close.className=clear.className="secondary";
  close.onclick=()=>dialog.close();
  clear.onclick=()=>{for(const r of rows) for(const f of r.fields) f.input.value="";message.textContent="";};
  save.type="submit";
  actions.append(clear,close,save);
  const wrap=el("div");
  wrap.append(table);
  form.append(time,wrap,el("p",macTelemetry?copy.macNote+" "+telemetryCopy.macGpu:copy.note),el("p",copy.mcp),message,actions);
  dialog.append(title,el("p",copy.intro),form);
  document.body.append(dialog);
  let rules:Rules={}, latest:BudgetRow[]=[], at=0, busy=false;
  function render(){
    const over=latest.filter(b=>b.recommendation==="defer_parallel_work").length;
    trigger.textContent=over?copy.alerts(over):copy.trigger;
    if(!dialog.open)return;
    time.textContent=at?copy.measured(new Date(at).toLocaleTimeString("en-US")):copy.pending;
    for(const r of rows){
      const current=latest.find(v=>v.toolId===r.id);
      r.state.textContent=current?copy[current.recommendation]:rules[r.id]?copy.pending:copy.unset;
      r.row.classList.toggle("at-limit",current?.recommendation==="defer_parallel_work");
      for(const {key,value} of r.fields){
        const n=current?.usage[key];
        value.textContent=!current?"":n==null?"—":(key==="gpuPercent"&&current.usage.gpuPartial?"≥ ":"")+Number(n.toFixed(2))+(key==="ramGib"?" GiB":"%");
        value.classList.toggle("at-limit",current?.status[key]==="reached");
      }
    }
  }
  function lock(active:boolean){
    busy=active;
    save.disabled=clear.disabled=active;
    for(const r of rows) for(const f of r.fields) f.input.disabled=active;
  }
  dialog.oncancel=event=>{if(close.disabled)event.preventDefault();};
  trigger.onclick=async()=>{
    if(busy)return;
    message.textContent=copy.loading;
    lock(true);
    dialog.showModal();
    try{
      rules=await invoke<Rules>("resource_budgets",{update:null});
      for(const r of rows){
        for(const f of r.fields) f.input.value=String(rules[r.id]?.[f.key]??"");
      }
      const rank=(id:string)=>latest.some(b=>b.toolId===id&&b.recommendation==="defer_parallel_work")?0:rules[id]?1:2;
      for(const r of [...rows].sort((a,b)=>rank(a.id)-rank(b.id)))body.append(r.row);
      wrap.scrollTop=0;
      message.textContent="";
      lock(false);
      render();
    }catch(error){message.textContent=String(error);busy=false;}
  };
  form.oninput=()=>{message.textContent="";};
  form.onsubmit=async e=>{
    e.preventDefault();
    if(busy)return;
    if(!form.reportValidity()){message.textContent=copy.invalid;return;}
    const update:Rules={};
    for(const r of rows){
      const rule:Limits={cpuPercent:null,ramGib:null,gpuPercent:null};
      for(const {key,input} of r.fields) if(input.value)rule[key]=input.valueAsNumber;
      if(keys.some(k=>rule[k]!=null))update[r.id]=rule;
    }
    lock(true);close.disabled=true;
    try{
      rules=await invoke<Rules>("resource_budgets",{update});
      latest=[];at=0;render();
      message.textContent=copy.saved;
    }catch(error){message.textContent=String(error);}
    finally{lock(false);close.disabled=false;}
  };
  return {trigger,sample(list:BudgetRow[]|null|undefined,when:number){
    latest=list??[];
    at=when;
    render();
  }};
}
