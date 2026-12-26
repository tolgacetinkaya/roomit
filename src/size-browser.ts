import { invoke } from "@tauri-apps/api/core";
import { formatBytes, sizeLabel } from "./report";
import type { SizedEntry } from "./report";
import { pathName } from "./groups";
import { fileResult } from "./file-result";
import { largeItemCopy as copy } from "./locales/en-large-items";

import type {LocationContext} from "./project-context";

type EntryKind = "directory"|"file";
let selectedKind:EntryKind="directory";
let grid=true;
try { grid=localStorage.getItem("roomit-size-layout")!=="list"; } catch {}

interface Cursor { sortKey: string; path: string }
interface SizePage {
  folderBytes:string|null; folderComplete:boolean;
  entries: SizedEntry[]; total: string | null; first: Cursor | null; last: Cursor | null;
  hasPrevious: boolean; hasNext: boolean;
}
let activeCleanup: (() => void) | null = null;
export function disposeSizeBrowser(): void { activeCleanup?.(); activeCleanup = null; }
const node = (tag: string, text = "", className = ""): HTMLElement => {
  const element = document.createElement(tag); element.textContent = text; element.className = className; return element;
};
function entryCard(entry: SizedEntry, context:LocationContext, maximum:bigint): HTMLElement {
  const linked=context.linkedProjects??[];
  const project=context.project?copy.project(pathName(context.project)):linked.length?copy.session(pathName(linked[0]),linked.length-1):"";
  const contextLabel=[project,...context.tools].filter(Boolean).join(" · ");
  const {row,summary}=fileResult(entry.path,entry.kind==="file"?"file":"folder",sizeLabel(entry.logicalBytes,entry.sizeComplete),contextLabel);
  const bar=node("span","","size-track");
  const fill=node("span");fill.style.width=String(maximum?Number(BigInt(entry.logicalBytes)*1000n/maximum)/10:0)+"%";
  bar.append(fill);bar.setAttribute("aria-hidden","true");
  summary.append(bar);
  if(context.project)summary.after(node("p",copy.project(context.project),"item-context"));
  if(linked.length){
    const links=node("ul","","item-context");
    for(const path of linked)links.append(node("li",path,"report-path"));
    const sessions=document.createElement("details");sessions.className="project-help";
    sessions.append(node("summary",copy.sessions(linked.length)),links);
    row.lastElementChild?.before(sessions);
  }
  return row;
}

export function renderSizeBrowser(indexId: string, minimum: bigint, search: string, lookup:(path:string)=>LocationContext): HTMLElement {
  const root = node("div", "", "size-browser");
  const explanation=node("p","","hint");
  root.append(node("p", `${minimum > 0n ? formatBytes(minimum.toString()) + " and above" : "No minimum size"} · Measured files and subfolders`, "size-filter-summary"),explanation);
  const toolbar=node("div","","size-toolbar");
  const kinds=node("div","","view-switch"),layouts=node("div","","view-switch");
  const content=node("div");toolbar.append(kinds,layouts);root.append(toolbar,content);
  let cleanup=()=>{};
  activeCleanup=()=>cleanup();
  function choice(label:string,host:HTMLElement,action:()=>void){
    const button=document.createElement("button");button.type="button";button.className="secondary";button.textContent=label;
    button.onclick=action;host.append(button);return button;
  }
  const folders=choice("Folders",kinds,()=>show("directory")),files=choice("Files",kinds,()=>show("file"));
  const gridButton=choice("Grid",layouts,()=>layout(true)),listButton=choice("List",layouts,()=>layout(false));
  function layout(useGrid:boolean){
    grid=useGrid;root.classList.toggle("size-grid",grid);
    gridButton.setAttribute("aria-pressed",String(grid));listButton.setAttribute("aria-pressed",String(!grid));
    try{localStorage.setItem("roomit-size-layout",grid?"grid":"list");}catch{}
  }
  function show(kind:EntryKind,trail:string[]=[]){
    cleanup();selectedKind=kind;content.replaceChildren();
    explanation.textContent=kind==="directory"?copy.hierarchy:copy.fileHint;
    const parent=trail[trail.length-1]??null;
    if(parent) {
      const crumbs=node("nav","","size-crumbs");
      crumbs.setAttribute("aria-label",copy.browse);
      choice(copy.roots,crumbs,()=>show("directory"));
      trail.forEach((path,i)=>{
        crumbs.append(node("span","›"));
        const part=choice(pathName(path),crumbs,()=>show("directory",trail.slice(0,i+1)));
        part.title=path;
        if(i===trail.length-1)part.setAttribute("aria-current","location");
      });
      content.append(crumbs);
    }
    folders.setAttribute("aria-pressed",String(kind==="directory"));files.setAttribute("aria-pressed",String(kind==="file"));
    const panel = node("section", "", "size-page-panel");
    const heading = node("div", "", "section-header");
    const name = kind === "file" ? "Files" : "Folders";
    const count = node("span", "Loading…", "section-count");
    heading.append(node("h3", name), count);
    const status = node("p", "", "hint"); status.setAttribute("role", "status"); status.setAttribute("aria-live", "polite");
    const progress = document.createElement("progress"); progress.setAttribute("aria-label", `${name} loading`);
    const list = node("div", "", "group-list size-page-list");
    const controls = node("div", "", "size-page-controls");
    const button = (text: string): HTMLButtonElement => {
      const element = document.createElement("button"); element.type = "button"; element.className = "secondary"; element.textContent = text; return element;
    };
    const previous = button("Previous"), next = button("Next"), cancel = button("Cancel loading"), retry = button("Try again");
    const previousTop = button("Previous"), nextTop = button("Next");
    previous.setAttribute("aria-label", `Previous ${kind === "file" ? "file" : "folder"} page`);
    next.setAttribute("aria-label", `Next ${kind === "file" ? "file" : "folder"} page`);
    previousTop.setAttribute("aria-label", previous.getAttribute("aria-label")!); nextTop.setAttribute("aria-label", next.getAttribute("aria-label")!);
    const topControls = node("div", "", "size-page-top-controls"); topControls.append(previousTop, nextTop); heading.append(topControls);
    cancel.setAttribute("aria-label", `${name}: cancel loading`);
    retry.hidden = true; controls.append(previous, next, cancel, retry);
    const subtotal=node("p","","size-filter-summary");
    subtotal.hidden=true;
    panel.append(heading, subtotal, status, progress, list, controls); content.append(panel);
    let disposed = false, currentRequest: string | null = null, total: string | null = null;
    let page: SizePage | null = null, pageNumber = 1;
    let lastAttempt: { cursor: Cursor | null; direction: "next" | "previous"; target: number } = { cursor: null, direction: "next", target: 1 };
    const cancelRequest = (id: string): void => { void invoke("cancel_size_query", { requestId: id }).catch(() => {}); };
    const update = (): void => {
      const busy = currentRequest !== null;
      panel.setAttribute("aria-busy", String(busy)); progress.hidden = !busy; cancel.hidden = !busy;
      previous.disabled = busy || !page?.hasPrevious; next.disabled = busy || !page?.hasNext;
      previousTop.disabled = previous.disabled; nextTop.disabled = next.disabled;
      count.textContent = total !== null ? copy.pageCount(BigInt(total),kind,pageNumber) : busy ? "Loading…" : "—";
      topControls.hidden = !page?.hasPrevious && !page?.hasNext;
      previous.hidden = next.hidden = topControls.hidden;
    };
    const load = async (cursor: Cursor | null, direction: "next" | "previous", target: number): Promise<void> => {
      if (disposed) return;
      if (currentRequest) cancelRequest(currentRequest);
      const requestId = crypto.randomUUID(); currentRequest = requestId;
      lastAttempt = { cursor, direction, target }; status.className = "hint"; status.textContent = "Loading results…";
      retry.hidden = true; cancel.disabled = false; update();
      try {
        const response = await invoke<SizePage>("query_size_entries", { request: {
          indexId, requestId, kind, parent, minimumBytes: minimum.toString(), query: search,
          cursor, direction, includeTotal: total === null,
        } });
        if (disposed || currentRequest !== requestId) return;
        page = response; pageNumber = target; total = response.total ?? total;
        const maximum=BigInt(response.entries[0]?.logicalBytes??"0");
        if(response.folderBytes!=null) {
          subtotal.hidden=!response.entries.length;
          subtotal.textContent=copy.folderTotal(sizeLabel(response.folderBytes,response.folderComplete));
          subtotal.title=BigInt(response.folderBytes).toLocaleString("en-US")+" B";
        }
        list.replaceChildren(...response.entries.map(entry=>{
          const card=entryCard(entry,lookup(entry.path),maximum);
          if(kind==="directory") {
            const browse=button(copy.browse);
            browse.onclick=()=>{
              show("directory",[...trail,entry.path]);
              toolbar.scrollIntoView({block:"nearest"});
              content.querySelector<HTMLButtonElement>('[aria-current="location"]')?.focus({preventScroll:true});
            };
            card.append(browse);
          }
          return card;
        }));
        if (!response.entries.length) list.append(node("div",parent?copy.noChildren:"No items match this size and search.", "empty-note"));
        status.className = "sr-only";
        status.textContent = copy.shown(response.entries.length);
        if (cursor) { panel.scrollIntoView({ block: "start" }); heading.tabIndex = -1; heading.focus({ preventScroll: true }); }
      } catch (error: unknown) {
        if (disposed || currentRequest !== requestId) return;
        status.className = "warning"; status.textContent = String(error); retry.hidden = false;
      } finally {
        if (!disposed && currentRequest === requestId) { currentRequest = null; update(); }
      }
    };
    for (const element of [previous, previousTop]) element.addEventListener("click", () => { if (page?.first) void load(page.first, "previous", Math.max(1, pageNumber - 1)); });
    for (const element of [next, nextTop]) element.addEventListener("click", () => { if (page?.last) void load(page.last, "next", pageNumber + 1); });
    retry.addEventListener("click", () => { void load(lastAttempt.cursor, lastAttempt.direction, lastAttempt.target); });
    cancel.addEventListener("click", () => {
      if (!currentRequest) return;
      const requestId = currentRequest; currentRequest = null; cancelRequest(requestId);
      status.className = "hint"; status.textContent = "Result loading cancelled. You can try again.";
      retry.hidden = false; update();
    });
    cleanup=() => { disposed = true; if (currentRequest) cancelRequest(currentRequest); currentRequest = null; };
    void load(null, "next", 1);
  }
  layout(grid);show(selectedKind);return root;
}
