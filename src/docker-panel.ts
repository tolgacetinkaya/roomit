import {invoke,isTauri} from "@tauri-apps/api/core";
import {dockerCopy as copy} from "./locales/en-docker";
import {dockerBytes,sortedContainers} from "./docker-model";
import type {DiskCategory,DiskItem,DockerSnapshot,DockerSort} from "./docker-model";
import "./docker.css";

function node<T extends keyof HTMLElementTagNameMap>(tag:T,text="",cls="") {
  const n=document.createElement(tag);n.className=cls;n.textContent=text;return n;
}
function action(label:string,fn:()=>void,cls="secondary") {
  const b=node("button",label,cls);b.type="button";b.onclick=fn;return b;
}
function search(label:string) {
  const field=node("input");field.type="search";field.placeholder=label;field.setAttribute("aria-label",label);return field;
}
const errorText=(error:unknown)=>copy.errors[String(error)]??copy.errors.offline;
const time=()=>new Date().toLocaleTimeString("en-US");
const percent=(n:number|null)=>n===null?copy.missing:n.toLocaleString("en-US",{maximumFractionDigits:2})+"%";
function table(headers:string[]) {
  const t=node("table","","docker-table");
  const row=t.createTHead().insertRow();
  for(const name of headers)row.append(node("th",name));
  return {element:t,body:t.createTBody()};
}
function meter(cell:HTMLTableCellElement,value:number|null,label:string) {
  cell.append(node("span",label));
  if(value===null)return;
  const track=node("div","","docker-track"),fill=node("div");
  fill.style.width=Math.min(100,Math.max(0,value))+"%";track.append(fill);cell.append(track);
}
function pager(redraw:()=>void) {
  const bar=node("div","","docker-pages"),range=node("span","","hint");
  let page=0;
  const previous=action(copy.previous,()=>{page--;redraw();},"text-button");
  const next=action(copy.next,()=>{page++;redraw();},"text-button");
  bar.append(range,previous,next);
  return {bar,reset(){page=0;},slice<T>(rows:T[]){
    page=Math.max(0,Math.min(page,Math.ceil(rows.length/10)-1));
    const start=page*10,end=Math.min(start+10,rows.length);
    bar.hidden=rows.length<=10;
    previous.disabled=page===0;next.disabled=end===rows.length;
    range.textContent=(start+1)+"–"+end+" / "+rows.length.toLocaleString("en-US");
    return rows.slice(start,end);
  }};
}

function diskRows(items:DiskItem[],kind:string) {
  const volume=kind==="Local Volumes";
  const name=(r:DiskItem)=>kind==="Images"&&r.Repository&&r.Repository!=="<none>"?
    r.Repository+":"+r.Tag:r.Name||r.Names||r.ID||copy.missing;
  const note=(r:DiskItem)=>kind==="Images"?[r.UniqueSize&&r.UniqueSize+" "+copy.unique,r.SharedSize&&r.SharedSize+" "+copy.shared].filter(Boolean).join(" · "):
    volume?r.Links+" "+copy.links:kind==="Containers"?r.State:
      [r.CacheType,r.InUse==="true"?copy.used:r.InUse==="false"?copy.idle:""].filter(Boolean).join(" · ");
  const section=node("div","","docker-items"),field=search(copy.find),list=table(copy.diskHeaders);
  const empty=node("p",copy.none,"hint"),pages=pager(draw);
  const sorted=items.slice().sort((a,b)=>(dockerBytes(b.Size)??-1)-(dockerBytes(a.Size)??-1));
  function draw(){
    const needle=field.value.toLowerCase().trim();
    const rows=sorted.filter(r=>!needle||(name(r)+" "+r.ID+" "+note(r)).toLowerCase().includes(needle));
    empty.hidden=rows.length>0;
    list.body.replaceChildren();
    for(const item of pages.slice(rows)){
      const line=list.body.insertRow();
      for(const text of [name(item),note(item),item.Size])line.insertCell().textContent=text||copy.missing;
    }
  }
  field.oninput=()=>{pages.reset();draw();};
  section.append(field,list.element,empty,pages.bar);draw();return section;
}

function storagePanel(){
  const section=node("section","","panel docker-disk"),head=node("div","","panel-heading");
  const refresh=action(copy.refresh,()=>void read());
  const status=node("span","","hint");status.setAttribute("role","status");
  head.append(node("h2",copy.storage),status,refresh);
  const tiles=node("div","","docker-tiles"),details=node("div");
  section.append(head,tiles,node("p",copy.diskNote,"hint"),details);
  let items:Record<string,DiskItem[]>|null=null;
  let selected="",pending=false,requested=false;
  let liveSource="",diskSource="";
  function invalidate(){
    diskSource="";items=null;selected="";
    tiles.replaceChildren();details.replaceChildren();status.textContent=copy.changed;
  }
  function show(){
    for(const tile of tiles.querySelectorAll("button"))tile.setAttribute("aria-pressed",String(tile.dataset.kind===selected));
    details.replaceChildren();
    if(!selected)return;
    const rows=items?.[selected==="Local Volumes"?"Volumes":selected.replace(" ","")];
    if(rows)details.append(diskRows(rows,selected));
    else details.append(node("p",copy.details,"hint"));
  }
  async function select(kind:string){
    selected=selected===kind?"":kind;
    show();
    if(!selected||items||pending)return;
    pending=true;refresh.disabled=true;
    try{
      const result=await invoke<{source:string;data:Record<string,DiskItem[]>}>("docker_inventory");
      if(result.source!==diskSource){invalidate();return;}
      items=result.data;show();
    }
    catch(e){if(selected)details.replaceChildren(node("p",errorText(e),"warning"));}
    finally{pending=false;refresh.disabled=false;}
  }
  async function read(){
    if(pending||!isTauri())return;
    requested=true;pending=true;refresh.disabled=true;
    diskSource="";items=null;selected="";tiles.replaceChildren();show();status.textContent=copy.checking;
    try{
      const result=await invoke<{source:string;data:DiskCategory[]}>("docker_storage");
      diskSource=result.source;
      if(liveSource&&liveSource!==diskSource){invalidate();return;}
      for(const row of result.data){
        const tile=action("",()=>void select(row.Type),"docker-tile");
        tile.dataset.kind=row.Type;tile.setAttribute("aria-pressed","false");
        tile.title=copy.categoryInfo[row.Type]||row.Type;
        const label=node("span",copy.categories[row.Type]??row.Type);
        label.append(node("small",row.TotalCount));
        tile.append(label,node("strong",row.Size||copy.missing),
          node("small",row.Active+" "+copy.active+" · "+row.Reclaimable+" "+copy.reclaimable));
        tiles.append(tile);
      }
      status.textContent=copy.measured+" "+time();
    }catch(e){requested=false;status.textContent=errorText(e);}
    finally{pending=false;refresh.disabled=false;}
  }
  return {section,ensure(){if(!requested)void read();},observe(source:string){
    liveSource=source;
    if(diskSource&&diskSource!==source)invalidate();
  }};
}

export function dockerPanel(){
  const element=node("div","","docker-panel");
  const storage=storagePanel();
  const panel=node("section","","panel"),head=node("div","","panel-heading");
  const title=node("h2",copy.stats),status=node("span","","hint");
  const retry=action(copy.retry,()=>void sample());retry.hidden=true;
  const field=search(copy.search),sort=node("select"),filters=node("div","","docker-filters");
  sort.setAttribute("aria-label",copy.sort);
  for(const [key,label] of [["ram",copy.ram],["cpu",copy.cpu],["gpu",copy.gpu],["name",copy.name]])sort.add(new Option(label,key));
  const gpu=node("input");gpu.type="checkbox";
  const enable=node("label");enable.append(gpu,document.createTextNode(copy.gpuOption));
  const gpuStatus=node("p","","hint"),empty=node("p","","hint");
  const list=table(copy.headers),pages=pager(draw);
  const about=node("details","","catalog-note");
  about.append(node("summary",copy.about),node("p",copy.scope,"hint"),node("p",copy.gpuInfo,"hint"));
  head.append(title,status,retry);filters.append(field,sort,enable);
  panel.append(head,filters,gpuStatus,list.element,empty,pages.bar,about);
  element.append(storage.section,panel);
  let latest:DockerSnapshot|null=null,active=false,busy=false,revision=0;
  let timer:ReturnType<typeof setTimeout>|undefined;
  function draw(){
    const rows=sortedContainers(latest?.rows??[],field.value,sort.value as DockerSort);
    title.textContent=copy.stats+(latest?" · "+latest.rows.length:"");
    empty.hidden=!latest||rows.length>0;empty.textContent=latest?.rows.length?copy.none:copy.empty;
    gpuStatus.hidden=!gpu.checked||latest?.gpuOnline!==false;
    gpuStatus.textContent=copy.noExporter;
    list.body.replaceChildren();
    for(const row of pages.slice(rows)){
      const line=list.body.insertRow();
      const identity=line.insertCell();
      identity.append(node("strong",row.name),node("small",row.id.slice(0,12)));
      meter(line.insertCell(),row.cpu,percent(row.cpu));
      meter(line.insertCell(),row.memoryPercent,row.memory?(row.memory+(row.limit?" / "+row.limit:"")):copy.missing);
      const device=line.insertCell();
      meter(device,row.gpu,percent(row.gpu));
      if(row.gpuRequested)device.append(node("small",copy.requested));
    }
  }
  field.oninput=sort.onchange=()=>{pages.reset();draw();};
  gpu.onchange=()=>{revision++;latest=null;draw();status.textContent=copy.sample;void sample();};
  async function sample(){
    clearTimeout(timer);
    if(!active||busy||!isTauri())return;
    busy=true;retry.hidden=true;
    const token=revision,started=Date.now();
    try{
      const data=await invoke<DockerSnapshot>("docker_stats",{gpuEnabled:gpu.checked});
      if(token!==revision)return;
      storage.observe(data.source);latest=data;status.textContent=copy.sampled+" "+time();draw();
    }catch(e){
      if(token!==revision)return;
      latest=null;status.textContent=errorText(e);retry.hidden=false;draw();
    }finally{
      busy=false;
      if(active)timer=setTimeout(()=>void sample(),token!==revision?0:latest?Math.max(500,3000-(Date.now()-started)):15000);
    }
  }
  draw();
  return {element,update(visible:boolean,paused:boolean){
    const run=visible&&!paused;
    if(visible)storage.ensure();
    gpu.disabled=paused;
    if(visible&&paused)status.textContent=copy.paused;
    if(active===run)return;
    active=run;revision++;clearTimeout(timer);
    if(run){status.textContent=copy.sample;latest=null;draw();void sample();}
  }};
}
