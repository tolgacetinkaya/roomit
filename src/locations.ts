import {invoke,isTauri} from "@tauri-apps/api/core";
import {open} from "@tauri-apps/plugin-dialog";
import catalog from "./ai-catalog.json";
import {locationCopy as copy} from "./locales/en-locations";

interface Location {
  toolId:string;
  path:string;
  status:"ready"|"excluded"|"unavailable"|"unsafe";
}

function node<T extends keyof HTMLElementTagNameMap>(tag:T,text="",className=""){
  const element=document.createElement(tag);
  element.className=className;
  element.textContent=text;
  return element;
}
function button(label:string,className="text-button"){
  const element=node("button",label,className);
  element.type="button";
  return element;
}

export function installLocations(scope:HTMLSelectElement, setBusy:(value:boolean)=>void){
  const panel=node("details","","exclusion-settings ai-locations");
  const summary=node("summary",copy.title),body=node("div","","exclusion-body");
  const heading=node("div","","exclusion-heading");
  const target=node("select");
  target.setAttribute("aria-label",copy.tool);
  const tools=new Map([...catalog].sort((a,b)=>a.name.localeCompare(b.name,"en")).map(t=>[t.id,t.name]));
  target.add(new Option(copy.choose,""));
  for(const [id,name] of tools)target.add(new Option(name,id));
  const selector=node("label",copy.tool),selected=node("strong"),actions=node("div","","location-actions");
  selector.append(target);
  const add=button(copy.add,"secondary"),reload=button(copy.reload);
  const list=node("ul","","exclusion-list"),message=node("p","","hint");
  message.setAttribute("role","status");
  list.setAttribute("aria-label",copy.title);
  actions.append(reload,add);
  heading.append(selector,selected,actions);
  body.append(node("p",copy.intro,"hint"),heading,list,message,node("p",copy.rule,"hint"));
  panel.append(summary,body);
  document.querySelector("#exclusion-settings")!.before(panel);

  let entries:Location[]=[],loaded=false,pending=false,disabled=false,previous="";
  const owner=()=>scope.value||target.value;
  const allowed=()=>isTauri()&&!pending&&!disabled;
  function controls(){
    target.disabled=reload.disabled=!allowed();
    add.disabled=!allowed()||!loaded||!tools.has(owner());
    for(const item of list.querySelectorAll("button"))item.disabled=!allowed();
  }
  function render(){
    const scoped=entries.filter(item=>!scope.value||item.toolId===scope.value);
    summary.textContent=copy.title+(loaded?" · "+scoped.length:"");
    selector.hidden=Boolean(scope.value);
    selected.hidden=!scope.value;
    selected.textContent=tools.get(scope.value)??"";
    list.replaceChildren();
    for(const item of scoped){
      const row=node("li"),label=node("span");
      const state={ready:copy.available,excluded:copy.excluded,unavailable:copy.unavailable,unsafe:copy.blocked}[item.status];
      label.append(node("strong",tools.get(item.toolId)),node("span"," · "+state,item.status==="ready"?"hint":"warning"),
        node("span",item.path,"report-path"));
      const unlink=button(copy.unlink);
      unlink.setAttribute("aria-label",copy.unlink+" "+item.path);
      unlink.onclick=()=>void change(item.toolId,item.path);
      row.append(label,unlink);
      list.append(row);
    }
    if(loaded&&!scoped.length)list.append(node("li",copy.empty,"hint"));
    controls();
  }
  async function change(toolId:string|null=null,remove:string|null=null,focusPanel=false){
    if(!allowed())return;
    pending=true;
    if(toolId)setBusy(true);
    controls();
    message.className="hint";
    message.textContent=toolId?"":copy.loading;
    try{
      let paths:string[]=[];
      if(toolId&&!remove){
        const choice=await open({directory:true,multiple:true,recursive:true,canCreateDirectories:false,
          title:copy.picker(tools.get(toolId)!),fileAccessMode:"scoped"});
        if(!choice?.length)return;
        paths=choice;
      }
      if(toolId)message.textContent=copy.saving;
      entries=await invoke<Location[]>("ai_locations",{toolId,add:paths,remove});
      loaded=true;
      message.textContent=toolId?copy.saved:"";
      render();
    }catch(error){
      message.className="warning";
      message.textContent=copy.error+" "+String(error);
    }finally{
      pending=false;
      if(toolId)setBusy(false);
      controls();
      if((toolId||focusPanel)&&panel.open&&!panel.hidden)panel.scrollIntoView({block:"nearest",behavior:"instant"});
    }
  }
  target.onchange=controls;
  reload.onclick=()=>void change();
  add.onclick=()=>void change(owner());
  panel.ontoggle=()=>{
    if(panel.open&&isTauri())void change(null,null,true);
    if(!isTauri())message.textContent=copy.desktop;
  };
  return {
    update(show:boolean,busy:boolean){
      panel.hidden=!show;
      disabled=busy;
      if(previous!==scope.value){previous=scope.value;render();}
      controls();
    },
    show(){
      if(panel.open)void change(null,null,true);
      panel.open=true;
      summary.focus();
      panel.scrollIntoView({block:"nearest"});
    },
    refresh(){if(panel.open&&!panel.hidden)void change();},
  };
}
