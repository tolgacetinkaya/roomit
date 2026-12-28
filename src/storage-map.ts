import { invoke, isTauri } from "@tauri-apps/api/core";
import type {InspectionReport} from "./report";
import {diskLabel,showSizes} from "./space-label";
import {scanSnapshot} from "./scan-snapshot";
import {coverageCopy} from "./locales/en-coverage";
import {scanReadout} from "./scan-readout";
import {toolId} from "./tool-logos";
import {snapshotDate,snapshotDuration} from "./snapshot";
import {storageCopy as copy} from "./locales/en-storage";
import { formatBytes, formatCount, sizeLabel } from "./report";
import type { SizedEntry } from "./report";
import { pathName } from "./groups";
import { aiMapTree, mapTiles, storageSeries, withRemainder } from "./map-model";
import type { MapNode } from "./map-model";
import type { GroupedReport, ResultGroup } from "./groups";
import { revealActions } from "./reveal";
import "./kesit-storage.css";

const seriesColor = (series: number) => `var(--storage-series-${series})`;
export function storageSummary(groups:GroupedReport|null, report:InspectionReport|null, open?:(tool?: string)=>void, compact=false):HTMLElement {
  const panel=document.createElement("section");panel.className="panel storage-summary scan-readout";
  if(!open && !compact){
    const header=document.createElement("div");header.className="panel-heading";
    const title=document.createElement("h2");title.textContent=copy.heading;header.append(title);
    panel.append(header);
  }
  if(!groups||!report){
    const note=document.createElement("p");note.className="hint";note.textContent=copy.unmeasured+" · "+copy.start;panel.append(note);return panel;
  }
  const model=scanReadout(report,groups,groups.ai.length===1?toolId(groups.ai[0].title):undefined);
  const hero=document.createElement("div");hero.className="storage-hero";
  if(compact){
    panel.append(scanSnapshot(report,model,"ai"));
    if(!model.rows.length || model.label!==copy.byType)return panel;
    panel.append(hero);
  }else{
    const scope=document.createElement("p");scope.className="readout-scope";
    scope.textContent=[copy.scan+" · "+model.scope,snapshotDate(report.scannedAtMs),snapshotDuration(report.scanDurationMs)].filter(Boolean).join("  ·  ");
    const size=document.createElement("strong");size.className="storage-total";
    if(model.missing || !model.complete) {
      size.textContent=model.missing??sizeLabel(String(model.total),false);
      size.classList.add("qualified-total");
    } else {
      const [amount,unit]=formatBytes(String(model.total)).split(" ");
      const suffix=document.createElement("small");suffix.textContent=unit;
      size.append(amount," ",suffix);
    }
    const counts=document.createElement("span");counts.className="hint";
    counts.textContent=formatCount(model.files)+" "+(model.files===1?copy.oneFile:copy.files);
    if(!(report.scope==="ai" && report.aiToolId))counts.textContent+=" · "+formatCount(model.toolCount)+" "+(model.toolCount===1?copy.tool:copy.tools);
    const headline=document.createElement("div");headline.className="readout-total";const disk=document.createElement("span");
    disk.textContent=model.missing ? coverageCopy.diskUnavailable : diskLabel(model.allocatedBytes,model.complete);
    headline.append(coverageCopy.aiSize,size,disk,counts);hero.append(headline);panel.append(scope,hero);
    if(model.largestTool && !model.missing){
      const leader=document.createElement("p");leader.className="readout-leader";
      const name=document.createElement("strong");name.textContent=model.largestTool.title;
      const value=document.createElement("span");value.textContent=sizeLabel(model.largestTool.logicalBytes,model.largestTool.sizeComplete);
      leader.append(copy.largestTool+" · ",name," · ",value);
      headline.append(leader);
    }
    if(!model.rows.length){
      if(!model.missing && !model.total && model.complete){const note=document.createElement("p");note.className="hint";note.textContent=report.aiToolId?copy.emptySize:copy.empty;panel.append(note);}
      return panel;
    }
  }
  const plot=document.createElement("div");plot.className="storage-plot";
  const label=document.createElement("h3");label.className="readout-label";label.textContent=model.label+" · "+coverageCopy.measured;
  const bar=document.createElement("div");bar.className="storage-share";bar.title=copy.rulerScale;
  const list=document.createElement("ul");list.className="storage-legend";
  for(const [index,row] of model.rows.entries()){
    const tool=model.label===copy.byTool?groups.ai.find(group=>group.title===row.label):undefined;
    const swatch=document.createElement("i");
    const size=sizeLabel(String(row.bytes),row.complete);
    const li=document.createElement("li"),name=document.createElement("span"),value=document.createElement("strong");
    name.textContent=row.label;value.textContent=size;
    let segment:HTMLElement;
    if(open && tool){
      const button=document.createElement("button");button.type="button";
      button.setAttribute("aria-label",copy.exploreTool(row.label,size));button.title=copy.exploreTool(row.label,size);
      button.onclick=()=>open(tool.id);segment=button;
      const link=document.createElement("button");link.type="button";link.className="storage-key";
      link.setAttribute("aria-label",button.title);link.onclick=button.onclick;
      link.append(swatch,name,value);li.append(link);
    }else{
      segment=document.createElement("span");li.append(swatch,name,value);
    }
    const color=seriesColor(model.label===copy.byTool?storageSeries(row.label):index+1);
    segment.style.flexBasis=Number(row.bytes)/Number(model.total)*100+"%";
    segment.style.background=swatch.style.background=color;bar.append(segment);
    list.append(li);
  }
  plot.append(label,bar,list);hero.append(plot);return panel;
}

export function renderStorageMap(tools: ResultGroup[] | null, locations?: HTMLElement, indexId?: string, initialTool?: string): HTMLElement {
  const panel = document.createElement("section");
  panel.className = "storage-map panel";
  panel.setAttribute("aria-label", copy.mapLabel);
  const title = document.createElement("h2");
  title.textContent = copy.mapHeading;
  const hint = document.createElement("p");
  hint.className = "hint";
  panel.append(title, hint);
  if (!tools?.length || !locations) {
    hint.textContent = tools ? copy.noToolMatch : copy.mapEmpty;
    if (locations) locations.hidden = true;
    return panel;
  }
  const detail = locations;
  detail.id = "map-locations";
  detail.setAttribute("aria-labelledby", "map-location-heading");
  const tree = aiMapTree({ai:tools});
  const nodes = tree.children ?? [];
  const displayed = BigInt(tree.bytes);
  hint.textContent = copy.mapHint;
  const body = document.createElement("div");
  body.className = "map-body";
  const visual = document.createElement("div");
  visual.className = "storage-tiles";
  const legend = document.createElement("div");
  legend.className = "map-list";
  body.append(visual, legend);
  panel.append(body);
  const tiles = new Map<MapNode, HTMLButtonElement>();
  for (const {node, x, y, width, height} of mapTiles(nodes)) {
    const tile = document.createElement("button");
    tile.type = "button";
    tile.className = "storage-tile";
    tile.title = copy.exploreTool(node.name, sizeLabel(node.bytes, node.complete));
    tile.setAttribute("aria-label", tile.title);
    const label = document.createElement("span");
    label.className = "map-tile-label";
    label.textContent = node.name;
    tile.append(label);
    Object.assign(tile.style, {left:x+"%", top:y+"%", width:width+"%", height:height+"%", backgroundColor:seriesColor(storageSeries(node.name))});
    tiles.set(node, tile);
    visual.append(tile);
  }
  visual.hidden = !tiles.size;
  let stack: MapNode[] = [];
  let revision = 0;
  function drawLocations(): void {
    const current = stack[stack.length - 1];
    const header = document.createElement("div");
    header.className = "panel-heading";
    const heading = document.createElement("h3");
    heading.id = "map-location-heading";
    heading.textContent = stack.length === 1 ? copy.toolLocations(current.name) : stack.map(node => node.name).join(" / ");
    header.append(heading);
    if (stack.length > 1) {
      const back = document.createElement("button");
      back.type = "button";
      back.className = "secondary map-back";
      back.textContent = copy.mapLevelUp;
      back.onclick = () => {
        revision++;
        stack.pop();
        drawLocations();
        Array.from(detail.querySelectorAll<HTMLButtonElement>(".map-folder")).find(button => button.dataset.location === current.path)?.focus();
      };
      header.append(back);
    }
    const status = document.createElement("p");
    status.className = "hint map-note";
    status.setAttribute("role", "status");
    if (!current.children?.length) status.textContent = copy.mapEmptyLevel;
    detail.replaceChildren(header, status);
    for (const child of current.children ?? []) {
      const row = document.createElement("div");
      row.className = "map-location";
      const name = document.createElement(child.directory && indexId && isTauri() ? "button" : "span");
      name.textContent = child.name;
      name.title = child.name;
      if (name instanceof HTMLButtonElement) {
        name.type = "button";
        name.className = "text-button map-folder";
        if(child.path)name.dataset.location=child.path;
        name.onclick = async () => {
          const request = ++revision;
          if (!child.children) {
            status.textContent = copy.loadingFolders;
            try {
              const entries = await invoke<SizedEntry[]>("map_children", {indexId, path:child.path});
              if (request !== revision || !detail.isConnected) return;
              child.children = withRemainder(entries.map(e => ({id:e.path, name:pathName(e.path), bytes:e.logicalBytes, allocatedBytes:e.allocatedBytes, complete:e.sizeComplete, path:e.path, directory:e.kind==="directory"})), child);
            } catch (error) {
              if (request === revision) status.textContent = String(error);
              return;
            }
          }
          stack.push(child);
          drawLocations();
          detail.querySelector<HTMLButtonElement>(".map-back")?.focus();
        };
      }
      const bytes = document.createElement("strong");
      showSizes(bytes, child.bytes, child.allocatedBytes, child.complete);
      row.append(name, bytes);
      if (child.path) {
        row.dataset.revealOwner = "";
        row.append(revealActions([child.path]));
        const path=document.createElement("details");
        path.className="map-path";
        const label=document.createElement("summary");
        label.textContent=coverageCopy.path;
        const full=document.createElement("p");
        full.className="report-path";
        full.textContent=child.path;
        path.append(label,full);
        row.append(path);
      }
      detail.append(row);
    }
  }
  function select(node: MapNode): void {
    revision++;
    stack = [node];
    detail.dataset.selectedTool = node.id;
    for (const button of panel.querySelectorAll<HTMLButtonElement>("[data-tool]")) {
      button.setAttribute("aria-pressed", String(button.dataset.tool === node.id));
    }
    drawLocations();
  }
  detail.onkeydown = event => {
    if (event.key === "Escape" && stack.length > 1) {
      event.preventDefault();
      detail.querySelector<HTMLButtonElement>(".map-back")?.click();
    }
  };
  for (const node of nodes) {
    const row = document.createElement("button");
    row.type = "button";
    row.className = "map-item secondary";
    const swatch = document.createElement("span");
    swatch.className = "map-swatch";
    swatch.style.backgroundColor = seriesColor(storageSeries(node.name));
    const label = document.createElement("span");
    label.textContent = node.name;
    const size = document.createElement("strong");
    showSizes(size, node.bytes, node.allocatedBytes, node.complete);
    row.append(swatch,label);
    if(displayed>0n){
      const part=BigInt(node.bytes);
      const percent=Number((part*1000n+displayed/2n)/displayed)/10;
      const share=document.createElement("small");
      share.textContent=part>0n && !percent?"<0.1%":percent+"%";
      share.title=coverageCopy.measuredOnly;
      row.append(share);
    }
    row.append(size);
    legend.append(row);
    row.dataset.tool = node.id;
    row.setAttribute("aria-controls", detail.id);
    row.onclick = () => select(node);
    const tile = tiles.get(node);
    if (tile) {
      tile.dataset.tool = node.id;
      tile.setAttribute("aria-controls", detail.id);
      tile.onclick = row.onclick;
      row.onpointerenter = row.onfocus = () => tile.classList.add("legend-highlight");
      row.onpointerleave = row.onblur = () => tile.classList.remove("legend-highlight");
    }
  }
  select(nodes.find(node => node.id === initialTool) ?? nodes[0]);
  return panel;
}
