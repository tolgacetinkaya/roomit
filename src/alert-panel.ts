import { invoke, isTauri } from "@tauri-apps/api/core";
import { alertCopy as copy } from "./locales/en-alerts";
import { AlertMonitor, alertSettings, metrics, durations, cooldowns, diskInterval } from "./resource-alerts";
import type { AlertSettings, Metric } from "./resource-alerts";
import type { UsagePoint } from "./resource-history";
import type { LocalDisk } from "./scan";
import { usedPercent } from "./scan";
import "./alerts.css";

const key="roomit-resource-alerts-v1";
const durationText=(n:number)=>n<60?copy.seconds(n):copy.minutes(n/60);
const percent=(n:number|null,partial=false)=>{
  if(n===null)return copy.unavailable;
  const value=n.toLocaleString("en-US",{maximumFractionDigits:1})+"%";
  return partial?copy.partial(value):value;
};
function node<K extends keyof HTMLElementTagNameMap>(tag:K,text="") {
  const el=document.createElement(tag);
  el.textContent=text;
  return el;
}
function action(text:string,click:()=>void) {
  const button=node("button",text);
  button.type="button";
  button.className="secondary";
  button.onclick=click;
  return button;
}
function choice(form:HTMLFormElement,label:string,options:number[],display:(n:number)=>string) {
  const row=node("label",label), select=node("select");
  for(const value of options)select.add(new Option(display(value),String(value)));
  row.append(select);
  form.append(row);
  return select;
}

export function installAlerts(onChange:()=>void) {
  let raw=null;
  try { raw=localStorage.getItem(key); } catch { /* Defaults remain off. */ }
  let monitor=new AlertMonitor(alertSettings(raw));
  let paused=false;
  const dialog=node("dialog"), form=node("form");
  dialog.className="resource-alert-settings";
  dialog.setAttribute("aria-label",copy.title);
  const status=node("p"), error=node("p");
  error.className="warning";
  error.setAttribute("role","alert");
  form.append(node("h2",copy.title),status);
  const columns=node("div");
  columns.className="alert-columns";
  columns.append(node("small",copy.resource),node("small",copy.current),node("small",copy.thresholdLabel));
  form.append(columns);
  const fields=new Map<Metric,{toggle:HTMLInputElement;limit:HTMLInputElement;reading:HTMLElement}>();
  for(const metric of metrics) {
    const name=copy.labels[metric], row=node("div"), label=node("label");
    row.className="alert-rule";
    const toggle=node("input"), limit=node("input"), reading=node("small");
    toggle.type="checkbox";
    toggle.setAttribute("aria-label",name);
    limit.type="number"; limit.min="1"; limit.max="100"; limit.step="1"; limit.required=true;
    limit.setAttribute("aria-label",copy.threshold(name));
    toggle.onchange=()=>{limit.disabled=!toggle.checked;};
    const caption=node("span");
    caption.append(node("strong",name),node("small",copy.scope[metric]));
    label.append(toggle,caption);
    row.append(label,reading,limit,node("span","%"));
    form.append(row);
    fields.set(metric,{toggle,limit,reading});
  }
  const duration=choice(form,copy.hold,durations,durationText);
  const cooldown=choice(form,copy.cooldown,cooldowns,n=>n?copy.minutes(n):copy.noCooldown);
  const actions=node("footer"),save=node("button",copy.save);
  save.type="submit";
  actions.append(action(copy.cancel,()=>dialog.close()),save);
  form.append(node("p",copy.repeat),error,actions);
  dialog.append(form);
  const button=action(copy.button,()=>{
    const settings=monitor.settings;
    for(const [metric,{toggle,limit}] of fields) {
      const rule=settings.rules[metric];
      toggle.checked=rule.enabled;
      limit.value=String(rule.percent);
      limit.disabled=!rule.enabled;
    }
    duration.value=String(settings.duration);
    cooldown.value=String(settings.cooldown);
    error.textContent="";
    dialog.showModal();
  });
  button.setAttribute("aria-haspopup","dialog");
  button.hidden=true;
  document.querySelector(".heading-actions")!.prepend(button);
  const stack=node("aside");
  stack.className="resource-notices";
  stack.setAttribute("aria-label",copy.title);
  stack.setAttribute("aria-live","polite");
  document.body.append(dialog,stack);

  const displayed=new Map<string,HTMLElement>();
  function renderNotices() {
    for(const [id,item] of displayed) {
      if(!monitor.notices.has(id)){ item.remove(); displayed.delete(id); }
    }
    for(const [id,notice] of monitor.notices) {
      if(displayed.has(id))continue;
      const item=node("section"), body=node("div");
      const name=notice.disk?copy.disk(notice.disk):copy.labels[notice.metric];
      const time=new Date(notice.at).toLocaleTimeString("en-US");
      const limit=monitor.settings.rules[notice.metric].percent;
      body.append(node("strong",name+" · "+percent(notice.percent,notice.partial)),
        node("small",copy.detail(limit,durationText(monitor.settings.duration),time)));
      const dismiss=action(copy.dismiss,()=>{monitor.notices.delete(id);renderNotices();});
      dismiss.setAttribute("aria-label",copy.dismiss+" · "+name);
      item.append(body,dismiss);
      stack.append(item);
      displayed.set(id,item);
    }
  }

  // Capacity reads are independent of process sampling and never walk files.
  let timer:ReturnType<typeof setTimeout>|undefined;
  let diskActive=false, diskGeneration=0;
  const diskReading=fields.get("disk")!.reading;
  async function pollDisks(generation:number) {
    try {
      const disks=await invoke<LocalDisk[]>("local_disks");
      if(generation!==diskGeneration)return;
      monitor.disks(Date.now(),disks);
      const values=disks.map(disk=>({path:disk.path,usage:usedPercent(disk)}))
        .sort((a,b)=>(b.usage??-1)-(a.usage??-1));
      const highest=values[0]?.usage??null;
      diskReading.textContent=percent(highest);
      diskReading.title=highest===null?copy.diskError:
        [copy.highestDisk,...values.map(d=>d.path+" · "+percent(d.usage))].join("\n");
    } catch {
      if(generation!==diskGeneration)return;
      monitor.reset(true);
      diskReading.textContent=copy.unavailable;
      diskReading.title=copy.diskError;
    }
    renderNotices();
    timer=setTimeout(()=>void pollDisks(generation),diskInterval);
  }
  function clearResources() {
    monitor.reset(false);
    for(const [metric,field] of fields)if(metric!=="disk")field.reading.textContent="";
    renderNotices();
  }
  function sync(isPaused:boolean) {
    paused=isPaused;
    const active=!paused&&!document.hidden&&isTauri();
    const count=metrics.filter(m=>monitor.settings.rules[m].enabled).length;
    button.textContent=count?copy.active(count):copy.button;
    status.textContent=paused?copy.paused:copy.intro;
    if(!active)clearResources();
    const watchDisk=active&&monitor.settings.rules.disk.enabled;
    if(watchDisk===diskActive)return;
    diskActive=watchDisk;
    diskGeneration++;
    clearTimeout(timer);
    monitor.reset(true);
    diskReading.textContent="";
    diskReading.title="";
    renderNotices();
    if(watchDisk)void pollDisks(diskGeneration);
  }
  form.onsubmit=event=>{
    event.preventDefault();
    const next:AlertSettings=alertSettings(null);
    next.duration=Number(duration.value);
    next.cooldown=Number(cooldown.value);
    for(const [metric,{toggle,limit}] of fields) {
      next.rules[metric]={enabled:toggle.checked,percent:toggle.checked?limit.valueAsNumber:monitor.settings.rules[metric].percent};
    }
    const serialized=JSON.stringify(next);
    if(serialized!==JSON.stringify(monitor.settings)) {
      try { localStorage.setItem(key,serialized); }
      catch { error.textContent=copy.saveError; return; }
      monitor=new AlertMonitor(next);
      renderNotices();
      sync(paused);
      onChange();
    }
    dialog.close();
  };
  return {
    sync,button,clearResources,
    get needsResources(){return monitor.needsResources;},
    get rules(){return monitor.settings.rules;},
    sample(point:UsagePoint) {
      monitor.resources(point);
      for(const metric of ["cpu","ram","gpu"] as const) {
        fields.get(metric)!.reading.textContent=percent(point[metric],metric==="gpu"&&point.gpuPartial);
      }
      renderNotices();
    }
  };
}
