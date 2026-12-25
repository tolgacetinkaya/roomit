import {invoke, isTauri} from "@tauri-apps/api/core";
import {open} from "@tauri-apps/plugin-dialog";
import {duplicateCopy as copy} from "./locales/en-duplicates";
import {formatBytes} from "./report";
import {pathKey, pathName} from "./groups";
import {revealActions} from "./reveal";

interface Group {name:string;version:string;bytes:string;projects:string[]}
interface Review {projects:number;skipped:number;shared:number;groups:Group[]}

function el<K extends keyof HTMLElementTagNameMap>(tag:K, label="", cls=""){
  const node=document.createElement(tag);
  node.textContent=label;
  node.className=cls;
  return node;
}

export function duplicatePanel(){
  const panel=el("details","","panel duplicate-review");
  const paths=new Map<string,string>();
  const pick=el("button",copy.choose,"secondary"), compare=el("button",copy.run);
  const list=el("div"), status=el("p","","hint"), results=el("div");
  const actions=el("div","","panel-heading");
  actions.append(pick,compare);
  pick.type=compare.type="button";
  status.setAttribute("role","status");
  panel.append(el("summary",copy.title),el("p",copy.intro,"hint"),list,actions,status,results);
  let busy=false;
  function controls(){
    pick.disabled=busy||!isTauri();
    compare.disabled=busy||paths.size<2;
    for(const b of list.querySelectorAll("button")) b.disabled=busy;
  }
  function refresh(){
    results.replaceChildren();
    status.textContent="";
    list.replaceChildren();
    for(const [key,path] of paths){
      const row=el("div","","panel-heading"), remove=el("button",copy.remove,"secondary");
      remove.type="button";
      remove.setAttribute("aria-label",copy.remove+" "+pathName(path));
      remove.onclick=()=>{paths.delete(key);refresh();};
      row.append(el("span",path,"report-path"),remove);
      list.append(row);
    }
    controls();
  }
  pick.onclick=async()=>{
    busy=true;controls();
    try{
      const selected=await open({directory:true,multiple:true,canCreateDirectories:false,fileAccessMode:"scoped",title:copy.choose});
      if(selected){
        for(const path of Array.isArray(selected)?selected:[selected])paths.set(pathKey(path),path);
        refresh();
      }
    }catch(error){status.textContent=String(error);}
    finally{busy=false;controls();}
  };
  compare.onclick=async()=>{
    busy=true;controls();
    status.textContent=copy.wait;
    results.replaceChildren();
    try{
      const review=await invoke<Review>("duplicate_packages",{projects:[...paths.values()]});
      status.textContent=copy.summary(review.projects,review.groups.length);
      if(review.skipped)results.append(el("p",copy.skipped(review.skipped),"hint"));
      if(review.shared)results.append(el("p",copy.links(review.shared),"hint"));
      if(!review.groups.length){results.append(el("p",copy.empty,"hint"));return;}
      const items=el("div"), more=el("button",copy.more,"secondary");
      more.type="button";
      let shown=0;
      function append(){
        const end=Math.min(shown+12,review.groups.length);
        for(const g of review.groups.slice(shown,end)){
          const row=el("details");
          row.append(el("summary",g.name+"@"+g.version+" · "+copy.count(g.projects.length)+" · "+formatBytes(g.bytes)));
          for(const project of g.projects){
            const line=el("div","","panel-heading");
            line.append(el("span",project,"report-path"),revealActions([project]));
            row.append(line);
          }
          items.append(row);
        }
        shown=end;
        more.hidden=shown===review.groups.length;
      }
      more.onclick=append;
      results.append(el("p",copy.note,"hint"),items,more);
      append();
    }catch(error){status.textContent=String(error);}
    finally{busy=false;controls();}
  };
  controls();
  return panel;
}
