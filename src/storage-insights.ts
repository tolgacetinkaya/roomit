import {storageCopy} from "./locales/en-storage";
import {sizeLabel} from "./report";
import {revealActions} from "./reveal";

export interface Bucket { bytes:string; locations:string[]; rules?:Record<string,number> }
export interface ToolStorage { complete:boolean; categories:Record<string,Bucket>; projects:Record<string,Bucket> }

export function categoryPanel(data:ToolStorage):HTMLElement {
  const section=document.createElement("section");
  section.className="storage-categories";
  const complete=data.complete;
  const rows=Object.entries(storageCopy.categories)
    .filter(([key])=>data.categories[key])
    .sort(([a],[b])=>Number(BigInt(data.categories[b].bytes)-BigInt(data.categories[a].bytes)));
  const heading=document.createElement("h4");
  heading.textContent=storageCopy.dataByType; section.append(heading);
  for(const [key,label] of rows){
    const bucket=data.categories[key];
    const row=document.createElement("details"); row.className="storage-type"; row.dataset.revealOwner="";
    const summary=document.createElement("summary");
    const size=document.createElement("strong"); size.textContent=sizeLabel(bucket.bytes,complete);
    summary.append(label,size); row.append(summary);
    const rules=Object.entries(bucket.rules??{});
    for(const [rule,count] of rules){
      const reason=document.createElement("p"); reason.className="hint";
      reason.textContent=`${storageCopy.ruleCount(count)} · ${storageCopy.ruleLabels[rule]??storageCopy.legacyRules}`;
      row.append(reason);
    }
    const note=document.createElement("p"); note.className="hint";
    note.textContent=!rules.length?storageCopy.legacyRules:key==="cache"?storageCopy.cacheNote:storageCopy.classificationNote;
    row.append(note);
    if(bucket.locations?.length) row.append(revealActions(bucket.locations));
    section.append(row);
  }
  const projects=Object.entries(data.projects).sort((a,b)=>BigInt(a[1].bytes)>BigInt(b[1].bytes)?-1:BigInt(a[1].bytes)<BigInt(b[1].bytes)?1:0);
  if(projects.length){
    const details=document.createElement("details"), summary=document.createElement("summary");
    summary.textContent=storageCopy.chatProjects(projects.length); details.append(summary);
    details.addEventListener("toggle",()=>{
      if(!details.open||details.childElementCount>1)return;
      for(const [path,bucket] of projects){
        const row=document.createElement("div"); row.className="storage-category";
        const name=document.createElement("span"); name.textContent=path.split(/[\\/]/).pop()||path; name.title=path;
        const size=document.createElement("strong"); size.textContent=sizeLabel(bucket.bytes,complete);
        row.append(name,size,revealActions([path])); details.append(row);
      }
    });
    section.append(details);
  }
  return section;
}
