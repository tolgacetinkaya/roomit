import {invoke,isTauri} from "@tauri-apps/api/core";
import {node} from "./usage-panel";
import {limitsCopy as copy} from "./locales/en-limits";
import {countdown,limitState,refreshMs,type Limits} from "./limits-model";
import "./limits-panel.css";

const preference="roomit.codex.lowAllowance.v1";
const date=(ms:number)=>new Date(ms).toLocaleString("en-US",{year:"numeric",month:"short",day:"numeric",hour:"numeric",minute:"2-digit",second:"2-digit",timeZoneName:"short"});
const percent=(value:number)=>value.toLocaleString("en-US",{maximumFractionDigits:2})+"%";
const title=(id:string,index:number)=>id==="codex"?copy.codex:id==="code_review"?copy.review:id==="codex_spark"?copy.spark:
  id==="other"?copy.other+" "+(index+1):id;
const windowName=(mins:number|null,slot:"primary"|"secondary")=>mins===10080?copy.weekly:mins===1440?copy.day:mins?copy.duration(mins):copy[slot];

export function limitsPanel(host:HTMLElement) {
  const element=node("section","","panel limits-panel");
  const header=node("div","","history-heading");
  const read=node("button",copy.refresh,"secondary");
  read.type="button";
  header.append(node("h2",copy.title),read);
  const status=node("p","","hint");
  status.setAttribute("role","status");
  const last=node("p","","hint");
  const cards=node("div","","limits-windows");
  const label=node("label","","limits-toggle");
  const toggle=node("input");
  toggle.type="checkbox";toggle.setAttribute("role","switch");
  try{toggle.checked=localStorage.getItem(preference)==="true";}catch{/* Off until enabled. */}
  label.append(toggle,copy.enabled);
  const saved=node("p","","hint");
  const notes=node("details","","history-notes");
  notes.append(node("summary",copy.details),node("p",copy.scope),node("p",copy.frequency));
  element.append(header,node("p",copy.source,"hint"),last,status,cards,label,node("p",copy.hint,"hint"),saved,notes);
  const notice=node("div","","limits-notice");
  notice.hidden=true;notice.setAttribute("role","alert");
  host.before(notice);

  let active=false,busy=false,error="",attempt=0;
  let data:Limits|null=null;
  function draw() {
    const now=Date.now();
    const {rows,stale}=limitState(data,now,!!error);
    const alerts:string[]=[];
    read.disabled=busy||!isTauri();
    read.textContent=busy?copy.reading:copy.refresh;
    last.textContent=data?copy.update+" · "+date(data.sampledAtMs):"";
    status.textContent=[stale?copy.stale:"",error,busy?copy.reading:!rows.length&&!error?copy.none:""].filter(Boolean).join(" · ");
    cards.replaceChildren();
    for(const w of rows) {
      const name=title(w.id,w.index)+" · "+windowName(w.minutes,w.slot);
      const card=node("div","","limits-window");
      card.classList.toggle("outdated",stale||w.expired);
      const value=w.remaining===null||w.expired?copy.missing:percent(w.remaining)+" "+copy.remaining;
      card.append(node("span",name),node("strong",value));
      if(w.remaining!==null&&!w.expired) {
        const meter=node("progress");
        meter.max=100;meter.value=w.remaining;
        meter.setAttribute("aria-label",name+" · "+copy.remaining);
        card.append(meter);
      }
      const time=w.reset?countdown(w.reset-now):null;
      card.append(node("span",w.expired?copy.elapsed:time?copy.resets(copy.countdown(time.days,time.hours,time.minutes)):copy.reset));
      if(w.reset)card.append(node("small",date(w.reset),"hint"));
      if(w.low&&toggle.checked)alerts.push(name+" · "+value);
      cards.append(card);
    }
    const message=alerts.length?copy.low+" · "+alerts.join(" / "):"";
    if(notice.textContent!==message)notice.textContent=message;
    notice.hidden=!message;
  }
  async function refresh() {
    if(busy||!isTauri())return;
    busy=true;attempt=Date.now();draw();
    try {
      const result=await invoke<Limits>("codex_limits");
      if(!result.buckets.length)throw "no_windows";
      data=result;error="";
    }catch(reason) {
      error=reason==="missing_cli"||reason==="timeout"||reason==="no_windows"?copy[reason]:copy.unavailable;
    }finally{busy=false;draw();}
  }
  function tick() {
    if(document.hidden||(!active&&!toggle.checked))return;
    const now=Date.now();
    const expired=data?.buckets.some(b=>[b.primary,b.secondary].some(w=>w?.resetsAt&&w.resetsAt*1000>attempt&&w.resetsAt*1000<=now));
    if(!attempt||now<attempt||now-attempt>=refreshMs||expired)void refresh();
    else draw();
  }
  toggle.onchange=()=>{
    try{localStorage.setItem(preference,String(toggle.checked));saved.textContent="";}catch{saved.textContent=copy.session;}
    draw();tick();
  };
  read.onclick=()=>void refresh();
  document.addEventListener("visibilitychange",tick);
  window.setInterval(tick,15000);
  draw();tick();
  return {element,read,show(visible:boolean){active=visible;tick();}};
}
