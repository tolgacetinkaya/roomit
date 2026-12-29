import { invoke, isTauri } from "@tauri-apps/api/core";
import catalog from "./ai-catalog.json";
import { formatBytes, sizeLabel } from "./report";
import type { InspectionReport } from "./report";
import type { GroupedReport } from "./groups";
import { storageSummary } from "./storage-map";
import { toolLogo, toolId } from "./tool-logos";
import { controlCopy } from "./locales/en-control";
import { storageCopy } from "./locales/en-storage";
import { snapshotDate } from "./snapshot";
import { storageOwners } from "./tool-storage";
import { formatMemory, toolUsage, gpuText, selectNetworkName } from "./workspace-model";
import {activityState,prioritizeTools,runningToolIds} from "./tool-activity";
import {CPU_CEILING, OBSERVATION_MINUTES, RAM_FLOOR, observeToolMemory} from "./tool-memory";
import type {ToolMemoryObservation} from "./tool-memory";
import {toolMemoryCard} from "./tool-memory-card";
import type { ProcessRow, GpuReading, ProcessSort, NetworkRow } from "./workspace-model";
import {memoryMode,memoryBreakdown,recordUsage,validPercent} from "./resource-history";
import type {MemoryMode,UsagePoint} from "./resource-history";
import {renderResourceCards,memoryText} from "./resource-cards";
import {installAlerts} from "./alert-panel";
import {installBudgets, type BudgetRow} from "./budget-panel";
import {installAgentInsights} from "./agent-insights";
import {historyPanel} from "./history-panel";
import {historyCopy} from "./locales/en-history";
import {usagePanel} from "./usage-panel";
import {usageCopy} from "./locales/en-usage";
import {limitsPanel} from "./limits-panel";
import {codexDiscovery} from "./limits-model";
import {limitsCopy} from "./locales/en-limits";
import {macTelemetry,telemetryCopy} from "./locales/en-telemetry";
import "./resources.css";
import { revealActions } from "./reveal";
import { categoryPanel } from "./storage-insights";
import {groupProcesses,processScope} from "./process-groups";
import {createProcessTable} from "./process-table";
import {dockerPanel} from "./docker-panel";
import {idePanel} from "./ide-panel";
import {devicePanel} from "./device-panel";
import {deviceCopy} from "./locales/en-devices";
import type {DeviceSample} from "./device-model";
import {ideCopy} from "./locales/en-ide";
import {locationCopy} from "./locales/en-locations";
import {icon} from "./icons";
import {dockerCopy} from "./locales/en-docker";
import type {ProcessTableState} from "./process-table";
export type WorkspaceView="control"|"tools"|"activity";
interface InstalledTool {id:string;name:string;kind:string;installations:string[];dataPaths:string[];evidence:string[];desktopDetected?:boolean;sharesCodexStorage?:boolean}
interface Inventory {codexCli?:string|null;tools:InstalledTool[];supportedCount:number;warnings:string[]}
interface Snapshot {sampledAtMs:number;cpuPercent:number|null;memoryUsed:string;memoryTotal:string;memoryAvailable?:string;memoryInstalled?:string|null;processes:ProcessRow[];appGpu?:{appId:string;reading:GpuReading}[];networks:NetworkRow[];gpuStatus:string;gpuAi?:GpuReading;gpuTools?:{toolId:string;reading:GpuReading}[];appNetworkStatus:string;gpuSharedBytes?:string|null}
const el=(tag:string,text="",cls=""):HTMLElement=>{const n=document.createElement(tag);n.textContent=text;n.className=cls;return n;};
const percent=(n:number|null)=>n===null?"Measuring…":`${n.toLocaleString("en-US",{maximumFractionDigits:1})}%`;
const rate=(n:number|null)=>n===null?"Measuring…":`${formatBytes(Math.max(0,Math.round(n)).toString())}/s`;
export function installWorkspace(container:HTMLElement,navigate:(view:"ai"|"tools"|"activity",tool?:string)=>void,scanTool?:(id:string)=>void,scanBlocked:()=>boolean=()=>false,setEditorBusy:(busy:boolean)=>void=()=>{},manageLocations?:(id:string)=>void):{show:(view:string,report:InspectionReport|null,groups:GroupedReport|null)=>void;coverage:()=>HTMLElement}{
  let current:string="",report:InspectionReport|null=null,groups:GroupedReport|null=null;
  let inventory:Inventory|null=null,snapshot:Snapshot|null=null,inventoryError="",monitorError="",inventoryBusy=false,monitorBusy=false,paused=false;
  let networkName="",processQuery="",processSort:ProcessSort="memory",timer:ReturnType<typeof setTimeout>|undefined;
  let scope=processScope(null);
  try{scope=processScope(localStorage.getItem("roomit-process-scope"));}catch{}
  let coveragePanel:HTMLElement|null=null;
  function updateCoverage(){
    if(!coveragePanel?.isConnected && current!=="ai")return;
    if(!coveragePanel)return;
    coveragePanel.replaceChildren(el("h3","AI storage coverage"));
    const measured=new Set(groups?.ai.map(group=>toolId(group.title))??[]);
    if(!inventory){
      coveragePanel.append(el("p",inventoryError||"Checking known tool locations…","hint"));return;
    }
    for(const tool of inventory.tools){
      const row=el("div","","coverage-tool");
      const state=measured.has(tool.id)?"Measured":tool.sharesCodexStorage && measured.has("codex")?storageCopy.sharedMeasured:tool.sharesCodexStorage?storageCopy.sharedCodex:tool.dataPaths.length?"Outside measured results":"No known data folder found";
      row.append(toolLogo(tool.id,18),el("span",tool.name),el("small",state));
      coveragePanel.append(row);
    }
    if(!inventory.tools.length)coveragePanel.append(el("p","No supported tools detected on this device.","hint"));
  }
  function coverage():HTMLElement{
    coveragePanel=el("section","","panel tool-coverage");updateCoverage();
    if(!inventory&&!inventoryBusy&&isTauri())void discover();
    return coveragePanel;
  }
  let renderedToolState="";
  const processState:ProcessTableState={expanded:new Set(),memberPages:new Map(),page:0};
  const toolNames=new Map(catalog.map(t=>[t.id,t.name]));
  let processTable:ReturnType<typeof createProcessTable>|null=null;
  let processGpuNote:HTMLElement|null=null,networkSelect:HTMLSelectElement|null=null,networkReading:HTMLElement|null=null,networkStatus:HTMLElement|null=null;
  let history:UsagePoint[]=[],pendingBreak=false,displayMode:MemoryMode="both";
  const observations = new Map<string, ToolMemoryObservation>();
  const memoryCards = new Map<string, ReturnType<typeof toolMemoryCard>>();
  let samplingGeneration = 0;
  function interruptSampling() {
    observations.clear();
    alerts.clearResources();
    pendingBreak = true;
    samplingGeneration++;
  }
  try{displayMode=memoryMode(localStorage.getItem("roomit-ram-display"));}catch{}
  let metrics:HTMLElement|null=null,toolsList:HTMLElement|null=null,processes:HTMLElement|null=null,sampleLabel:HTMLElement|null=null;
  const docker=dockerPanel();
  const editors=idePanel(scanBlocked,setEditorBusy);
  const devices=devicePanel(scanBlocked,setEditorBusy);
  const trends=historyPanel(toolNames);
  const usage=usagePanel(toolNames);
  const limits=limitsPanel(container);
  let resourceView:"apps"|"docker"|"editors"|"devices"|"history"|"usage"|"limits"="apps";
  const showingDevices=()=>current==="activity"&&resourceView==="devices";
  const showingDocker=()=>current==="activity"&&resourceView==="docker";
  const syncDocker=()=>docker.update(showingDocker()&&!document.hidden,paused);
  const visible=()=>["control","tools","activity"].includes(current)&&!document.hidden&&!showingDocker();
  const alerts=installAlerts(()=>{redrawCharts();void poll();});
  const budgets=installBudgets();
  const agents=installAgentInsights(()=>{
    resourceView="limits";
    render();
    limits.element.scrollIntoView({block:"nearest"});
    limits.read.focus();
  });
  const shouldSample=()=>!paused&&!document.hidden&&(visible()||alerts.needsResources);
  async function discover():Promise<void>{
    if(inventoryBusy)return;inventoryBusy=true;inventoryError="";renderTools();
    try{inventory=await invoke<Inventory>("discover_ai_tools");document.querySelector("#installed-count")!.textContent=String(inventory.tools.length);}
    catch(e){inventoryError=String(e);}finally{inventoryBusy=false;renderTools();updateCoverage();}
  }
  async function poll():Promise<void>{
    clearTimeout(timer);if(!shouldSample()||monitorBusy||!isTauri())return;monitorBusy=true;
    const generation = samplingGeneration;
    try{const next=await invoke<Snapshot & DeviceSample & {budgets?:BudgetRow[]}>("resource_snapshot",{
        includeDevices:showingDevices(),previousSampleMs:pendingBreak?null:snapshot?.sampledAtMs??null
      });if(!shouldSample()||generation!==samplingGeneration)return;snapshot=next;monitorError="";
      budgets.sample(next.budgets,next.sampledAtMs);
      agents.sample(next);
      const ram=memoryBreakdown(snapshot.memoryTotal,snapshot.memoryUsed,snapshot.memoryAvailable,macTelemetry?"used":"available"),gpu=snapshot.gpuAi;
      const at=snapshot.sampledAtMs;
      observeToolMemory(observations, at, snapshot.processes);
      if(at>(history[history.length-1]?.at||0)){
        const point={at,cpu:validPercent(snapshot.cpuPercent),ram:ram?.usedPercent??null,gpu:gpu&&(gpu.status==="measured"||gpu.status==="partial")?validPercent(gpu.percent):null,gpuPartial:gpu?.status==="partial",breakBefore:pendingBreak};
        history=recordUsage(history,point);
        if(current==="activity"&&resourceView==="history")trends.sample();
        if(current==="activity"&&resourceView==="usage")usage.sample();
        alerts.sample(point);
        pendingBreak=false;
      }
      updateLive();}
    catch(e){if(shouldSample()&&generation===samplingGeneration){interruptSampling();monitorError=String(e);history=recordUsage(history,{at:Date.now(),cpu:null,ram:null,gpu:null,gpuPartial:false,breakBefore:true});updateLive();}}finally{monitorBusy=false;if(shouldSample())timer=setTimeout(()=>void poll(),2000);}
  }
  function syncMonitoring() {
    syncDocker();
    alerts.sync(paused);
    clearTimeout(timer);
    if(!shouldSample())interruptSampling();
    else void poll();
  }
  document.addEventListener("visibilitychange",()=>{syncMonitoring();updateLive();});
  let resizeFrame=0;window.addEventListener("resize",()=>{cancelAnimationFrame(resizeFrame);resizeFrame=requestAnimationFrame(()=>updateLive());});
  function redrawCharts():void {
    if (!metrics) return;
    const running = new Set(snapshot?.processes.map(p => p.toolId).filter(Boolean)).size;
    metrics.replaceChildren(renderResourceCards(snapshot,history,displayMode,monitorError,running,false,alerts.rules));
  }
  window.addEventListener("roomit-theme-change", redrawCharts);
  function updateLive():void{
    if(!visible())return;
    if(toolsList&&renderedToolState!==toolStateKey()){renderTools();return;}
    for (const [id, card] of memoryCards) card.update(observations.get(id));
    redrawCharts();
    updateNetwork();
    const state=toolState();
    const shared=container.querySelector<HTMLElement>(".gpu-shared-memory");
    if(shared)shared.textContent=telemetryCopy.shared(state==="live"&&snapshot?.gpuSharedBytes?formatMemory(snapshot.gpuSharedBytes):telemetryCopy.unknown);
    if(current==="activity"&&resourceView==="editors")editors.update(snapshot,displayMode,monitorError,paused,pendingBreak);
    const restoreDevicePosition=showingDevices()?devices.update(snapshot,displayMode,monitorError,paused,pendingBreak):undefined;
    if(sampleLabel)sampleLabel.textContent=state==="live"&&snapshot?`Latest sample ${new Date(snapshot.sampledAtMs).toLocaleTimeString("en-US")} · Every 2 seconds`:state==="unavailable"?`Measurement unavailable: ${monitorError}`:state==="paused"?"Live monitoring paused.":"Collecting first sample…";
    restoreDevicePosition?.();
    for(const card of container.querySelectorAll<HTMLElement>("[data-tool-usage]")){
      const id=card.dataset.toolUsage!, usage=toolUsage(snapshot?.processes||[],id);
      card.textContent=state!=="live"?controlCopy.activity[state]:snapshot&&usage.processes?`${controlCopy.processes(usage.processes)} · CPU ${percent(usage.cpu)} · RAM ${memoryText(usage.memory,snapshot.memoryTotal,displayMode)}`:"No running processes detected";
    }
    for(const card of container.querySelectorAll<HTMLElement>("[data-tool-gpu]")){
      const id=card.dataset.toolGpu!, usage=toolUsage(snapshot?.processes||[],id);
      const gpu=monitorError?undefined:snapshot?.gpuTools?.find(t=>t.toolId===id)?.reading;
      card.hidden=state!=="live"||!usage.processes;
      card.textContent=`GPU · ${gpuText(gpu)}`;
      card.title=monitorError?`Live measurement unavailable: ${monitorError}`:gpu?.reason||(snapshot&&!usage.processes?"No running processes detected for this tool.":"GPU usage is unavailable for this tool. This does not mean zero usage.");
    }
    if(processes)renderProcesses();
  }
  const toolState=()=>activityState(Boolean(snapshot),paused,Boolean(monitorError),pendingBreak);
  const toolStateKey=()=>JSON.stringify([toolState(),[...runningToolIds(snapshot?.processes||[])].sort()]);
  function renderTools():void{
    if(!toolsList)return;
    renderedToolState=toolStateKey();
    const active=document.activeElement instanceof HTMLElement&&toolsList.contains(document.activeElement)?document.activeElement:null;
    const focusedCard=active?.closest<HTMLElement>("article[data-tool-id]");
    const focusIndex=focusedCard&&active?[...focusedCard.querySelectorAll<HTMLElement>("button,summary,a,input,select")].indexOf(active):-1;
    const openGraphs = new Set([...memoryCards].filter(([, card]) => card.element.open).map(([id]) => id));
    const expanded = new Set([...toolsList.querySelectorAll<HTMLDetailsElement>(".tool-disclosure[open]")].map(row=>row.parentElement?.dataset.toolId));
    memoryCards.clear();
    const opened=new Set(Array.from(toolsList.querySelectorAll<HTMLElement>("article[data-tool-id]")).filter(card=>card.querySelector<HTMLDetailsElement>("details.tool-evidence")?.open).map(card=>card.dataset.toolId));
    toolsList.replaceChildren();toolsList.setAttribute("aria-busy",String(inventoryBusy));
    const detected=new Map((inventory?.tools||[]).map(t=>[t.id,t]));
    for(const id of new Set(snapshot?.processes.filter(p=>p.toolId).map(p=>p.toolId!)||[])){
      if(!detected.has(id)){const tool=catalog.find(t=>t.id===id);if(tool)detected.set(id,{id,name:tool.name,kind:tool.kind,installations:[],dataPaths:[],evidence:["Running processes"]});}
    }
    const state=toolState(),running=runningToolIds(snapshot?.processes||[]);
    const tools=prioritizeTools([...detected.values()],running,state);
    if(inventory)document.querySelector("#installed-count")!.textContent=String(tools.length);
    const runningCount=state==="live"?tools.filter(t=>running.has(t.id)).length:0;
    const dataOnly=tools.filter(tool=>!tool.evidence.length&&!tool.installations.length&&!running.has(tool.id)).length;
    const summary=el("p","","tool-activity-summary");
    summary.append(el("strong",inventory?controlCopy.discovered(tools.length):inventoryError?controlCopy.discoveryFailed:controlCopy.pendingDiscovery));
    if(state==="live")summary.append(" · ",controlCopy.running(runningCount));
    if(dataOnly)summary.append(" · ",controlCopy.dataOnly(dataOnly));
    toolsList.append(summary);
    if(inventoryError)toolsList.append(el("p",`Tool discovery failed: ${inventoryError}`,"warning"));
    if(!inventory&&!snapshot&&!isTauri())toolsList.append(el("p","Tool discovery is available in the desktop app.","hint"));
    if(inventory&&!tools.length&&current==="tools")toolsList.append(el("p","No installations or data folders matched the supported catalog.","hint"));
    for(const tool of tools){
      const isRunning=state==="live"&&running.has(tool.id);
      if(current==="control"&&!isRunning)continue;
      const card=el("article","","installed-tool");card.dataset.toolId=tool.id;
      card.classList.toggle("is-running",isRunning);
      const disclosure=document.createElement("details");disclosure.className="tool-disclosure";disclosure.open=expanded.has(tool.id);
      const heading=el("summary","","installed-tool-heading");
      const kind=tool.id==="codex"?codexDiscovery(inventory?.codexCli,!!tool.desktopDetected):tool.kind;
      const copy=el("span","","tool-identity");copy.append(el("strong",tool.name),el("small",kind));
      const badge=el("span",isRunning?"Running now":state==="paused"?"Paused":state==="unavailable"?"Status unavailable":state==="waiting"?"Checking status":tool.evidence.length||tool.installations.length?"Detected":"Data only",isRunning?"tool-state running-state":"tool-state data-only");
      badge.title=isRunning?"A process is running on this device. This does not necessarily mean an AI request is being processed.":"Installation evidence and live running status are separate.";heading.append(toolLogo(tool.id),copy,badge);
      const usage=el("p","","tool-live");usage.dataset.toolUsage=tool.id;
      const gpu=el("p","GPU · Waiting for measurement","tool-gpu");gpu.dataset.toolGpu=tool.id;
      const body=el("div","","tool-detail-body");
      disclosure.append(heading,body);card.append(disclosure);toolsList.append(card);
      body.append(el("h3",controlCopy.live),usage,gpu);
      if(current==="control")continue;
      const details=document.createElement("details");details.className="tool-evidence";details.open=opened.has(tool.id);const summary=document.createElement("summary");summary.textContent="Discovery evidence and locations";details.append(summary);
      if(tool.id==="codex")details.append(el("p",inventory?.codexCli?limitsCopy.cliEvidence:limitsCopy.cliScope,"hint"));
      for(const evidence of tool.evidence)details.append(el("p",evidence,"hint"));
      if(!tool.evidence.length&&!tool.installations.length)details.append(el("p","A data folder is not proof of installation. It may remain from a previous installation.","hint"));
      const paths=[...new Set([...tool.installations,...tool.dataPaths])];
      for(const path of paths)details.append(el("p",path,"report-path"));
      details.append(revealActions(paths));
      const memory = toolMemoryCard(tool.name, openGraphs.has(tool.id));
      memoryCards.set(tool.id, memory);
      body.append(memory.element,el("h3",controlCopy.lastScan));
      const groupFor = (id:string) => groups?.ai.find(group => toolId(group.title) === id);
      const scopedTo = (id:string) => report?.scope === "ai" && report.aiToolId === id;
      const owners=storageOwners(tool, Boolean(groupFor(tool.id)) || scopedTo(tool.id));
      if(report&&owners.some(owner=>groupFor(owner)||scopedTo(owner)))body.append(el("p",snapshotDate(report.scannedAtMs),"hint"));
      for (const owner of owners) {
        const shared = owner !== tool.id;
        const group = groupFor(owner);
        const size = scopedTo(owner) && report ? sizeLabel(report.stats.totalLogicalBytes, report.totalSizeComplete && report.status === "completed")
          : group ? sizeLabel(group.logicalBytes, Boolean(report?.totalSizeComplete) && group.sizeComplete) : storageCopy.unmeasured;
        const label = shared ? storageCopy.sharedCodex : tool.sharesCodexStorage ? storageCopy.chatgptOnly : controlCopy.dataOnDisk;
        const bytes = el("div","","tool-storage");
        bytes.append(el("span",label),el("strong",size));
        body.append(bytes);
        const data=report?.breakdown?.[owner];
        if(data && Object.keys(data.categories).length)body.append(categoryPanel(data));
        const actions=el("div","","tool-scan-actions");
        if(scanTool){
          const scan=document.createElement("button");scan.type="button";scan.className="secondary";
          scan.textContent=shared?storageCopy.scanShared:"Scan app data";scan.dataset.scanTool=owner;
          scan.setAttribute("aria-label",shared?storageCopy.scanShared:`Scan ${tool.name} app data`);scan.disabled=scanBlocked();
          scan.title=locationCopy.scanHint;
          scan.onclick=()=>scanTool(owner);actions.append(scan);
        }
        if(scopedTo(owner)||group){
          const view=document.createElement("button");view.type="button";view.className="text-button";
          view.textContent=shared?storageCopy.viewShared:"View scanned data";view.onclick=()=>navigate("ai",group?.id);actions.append(view);
        }
        body.append(actions);
      }
      if(manageLocations){
        const manage=document.createElement("button");
        manage.type="button";manage.className="text-button";manage.textContent=locationCopy.title;
        manage.dataset.scanTool=tool.id;manage.disabled=scanBlocked();
        manage.onclick=()=>manageLocations(tool.id);
        body.append(manage);
      }
      body.append(details);
    }
    if(focusedCard&&focusIndex>=0){const restored=[...toolsList.querySelectorAll<HTMLElement>("article[data-tool-id]")].find(card=>card.dataset.toolId===focusedCard.dataset.toolId);restored?.querySelectorAll<HTMLElement>("button,summary,a,input,select")[focusIndex]?.focus({preventScroll:true});}
    updateLive();
  }
  function renderProcesses():void{
    if(!processes)return;
    if(!snapshot){processes.replaceChildren(el("p",monitorError||"Waiting for process measurements…","hint"));return;}
    if(!processTable){
      processes.replaceChildren();
      processGpuNote=el("p","","gpu-status-note");
      processTable=createProcessTable(processState);
      const notes=document.createElement("details");
      notes.className="catalog-note";
      notes.append(el("summary","About these measurements"),processGpuNote,el("p","Group totals include all processes. CPU is a share of device capacity. RAM can include pages shared by multiple processes.","hint"));
      notes.append(el("p",telemetryCopy.vramHint,"hint"),el("p",telemetryCopy.tcpHint,"hint"));
      processes.append(processTable.element,notes);
    }
    processGpuNote!.textContent=macTelemetry?telemetryCopy.macGpu:gpuNote()+" Groups show their busiest GPU engine; child GPU percentages may not add up to the group value.";
    const gpuReadings=new Map((snapshot.appGpu||[]).map(g=>[g.appId,g.reading]));
    for(const gpu of snapshot.gpuTools||[])if(!gpuReadings.has(`tool:${gpu.toolId}`))gpuReadings.set(`tool:${gpu.toolId}`,gpu.reading);
    processTable.update({groups:groupProcesses(snapshot.processes,gpuReadings,toolNames),query:processQuery,scope,sort:processSort,totalMemory:snapshot.memoryTotal,mode:displayMode,error:monitorError});
  }
  function updateNetwork():void{
    if(!networkSelect || !networkReading || !networkStatus)return;
    const adapters=snapshot?.networks ?? [];
    networkName=selectNetworkName(adapters,networkName);
    const names=adapters.map(n=>n.name);
    if(JSON.stringify([...networkSelect.options].map(o=>o.value))!==JSON.stringify(names))networkSelect.replaceChildren(...names.map(name=>new Option(name,name)));
    // Before any traffic is measured, preview the first adapter without pinning it.
    const displayedName=networkName || names[0] || "";
    networkSelect.value=displayedName;
    networkSelect.disabled=!names.length;
    const network=adapters.find(n=>n.name===displayedName);
    networkReading.replaceChildren();
    for(const [label,value] of [["Download",network?.receivedPerSecond],["Upload",network?.sentPerSecond]] as const){
      const tile=el("div");tile.append(el("span",label),el("strong",monitorError||!network?"Unavailable":rate(value??null)));
      networkReading.append(tile);
    }
    networkStatus.textContent=snapshot?.appNetworkStatus ?? "";
  }
  function gpuNote():string{
    return monitorError?`GPU unavailable: no live measurement. ${monitorError}`:`GPU · ${(snapshot?.gpuStatus||"Waiting for measurement").replace(/\.+$/,"")}. GPU usage is measured on this device, not on cloud model servers. Missing values do not mean zero. Partial percentages are measured lower bounds.`;
  }
  function render():void{
    syncDocker();
    limits.show(current==="activity"&&resourceView==="limits");
    memoryCards.clear();
    container.replaceChildren();metrics=null;toolsList=null;processes=null;sampleLabel=null;processTable=null;processGpuNote=null;networkSelect=null;networkReading=null;networkStatus=null;
    container.classList.toggle("control-workspace",current==="control");
    if(!["control","tools","activity"].includes(current))return;
    if (current === "control") {
      const layout = el("div", "", "control-layout");
      const running = el("section", "", "panel control-running");
      toolsList = el("div", "", "running-tool-list");
      sampleLabel=el("p","","hint");
      running.append(el("h2", controlCopy.live), sampleLabel,toolsList);
      const links = el("div", "", "control-running-links");
      for (const [view, text] of [["tools", controlCopy.allTools], ["activity", controlCopy.resources]] as const) {
        const button = document.createElement("button");
        button.type = "button";
        button.className = "text-button";
        button.textContent = text;
        button.onclick = () => navigate(view);
        links.append(button);
      }
      running.append(links);
      const storage=storageSummary(groups, report, tool => navigate("ai", tool));
      storage.prepend(el("h2",controlCopy.lastScan));
      layout.append(running,storage);
      container.append(layout);
      renderTools();
      return;
    }
    const liveHeader=el("div","","workspace-live-heading");sampleLabel=el("span","","hint");liveHeader.append(sampleLabel);
    const controls=el("div","","resource-controls"),label=document.createElement("label"),mode=document.createElement("select");label.textContent="RAM display ";mode.setAttribute("aria-label","RAM display");
    for(const [value,text]of [["capacity","GiB / MiB"],["percent","Percent"],["both","Capacity + percent"]])mode.add(new Option(text,value));mode.value=displayMode;
    mode.title="RAM display for cards, tools, and processes. Percentages use the system total. Your preference is saved on this device.";
    mode.onchange=()=>{displayMode=memoryMode(mode.value);try{localStorage.setItem("roomit-ram-display",displayMode);}catch{}updateLive();};label.append(mode);controls.append(label);
    const pause=document.createElement("button");pause.type="button";pause.className="text-button";pause.textContent=paused?"Resume monitoring":"Pause monitoring";pause.disabled=!isTauri();
    pause.onclick=()=>{
      paused=!paused;
      syncMonitoring();
      pause.textContent=paused?"Resume monitoring":"Pause monitoring";
      updateLive();
    };
    controls.append(pause);liveHeader.append(controls);
    if(current==="activity"){
      const views=el("div","","view-switch docker-switch");
      views.setAttribute("role","group");views.setAttribute("aria-label",dockerCopy.views);
      for(const [view,text] of [["apps",dockerCopy.apps],["history",historyCopy.tab],["usage",usageCopy.tab],["limits",limitsCopy.tab],["docker",dockerCopy.docker],["editors",ideCopy.tab],["devices",deviceCopy.tab]] as const){
        const tab=document.createElement("button");tab.type="button";tab.className="secondary";
        tab.setAttribute("aria-pressed",String(resourceView===view));
        const symbols={history:"history",usage:"usage",limits:"limits",apps:"overview",devices:"computer",editors:"project"} as const;
        tab.append(view==="docker"?toolLogo("docker",16):icon(symbols[view]));
        tab.append(text);
        tab.onclick=()=>{
          if(resourceView===view)return;
          if(!alerts.needsResources&&(resourceView==="docker"||view==="docker"))interruptSampling();
          resourceView=view;clearTimeout(timer);render();
          container.querySelector<HTMLButtonElement>('.docker-switch [aria-pressed="true"]')?.focus();
          if(shouldSample())void poll();
        };
        views.append(tab);
      }
      liveHeader.prepend(views);
      if(resourceView==="limits"){
        liveHeader.classList.add("token-heading");
        label.remove();
        container.append(liveHeader,limits.element);updateLive();return;
      }
      if(resourceView==="history"||resourceView==="usage"){
        const panel=resourceView==="usage"?usage:trends;
        label.remove();
        container.append(liveHeader,panel.element);
        panel.open();updateLive();return;
      }
      if(showingDevices()){
        container.append(liveHeader,devices.element);updateLive();return;
      }
      if(resourceView==="editors"){
        container.append(liveHeader,editors.element);updateLive();return;
      }
      if(showingDocker()){
        label.remove();sampleLabel.remove();sampleLabel=null;
        container.append(liveHeader,docker.element);return;
      }
    }
    container.append(liveHeader);
    if(current!=="tools"){metrics=el("div","","resource-grid");container.append(metrics);}
    if(current==="activity"){
      container.append(el("p","Last 2 minutes · Samples every 2 seconds","history-note hint"));
    }
    if(current!=="activity"){
      const panel=el("section","","tool-inventory panel"),heading=el("div","","panel-heading"),title=el("div");title.append(el("h2",controlCopy.live));
      const refresh=document.createElement("button");refresh.type="button";refresh.className="secondary";refresh.textContent="Refresh discovery";refresh.disabled=!isTauri();refresh.onclick=()=>void discover();heading.append(title,refresh);panel.append(heading,liveHeader);
      const disclosure=document.createElement("details");disclosure.className="catalog-note";const summary=document.createElement("summary");summary.textContent=`Discovery scope · ${inventory?.supportedCount||catalog.length} tools`;disclosure.append(summary,el("p",`${catalog.map(t=>t.name).join(" · ")}. Checks PATH, known app locations, and installation records. Custom installations, plugins, WSL, container internals, and AI websites are not automatically discovered.`,"hint"));
      toolsList=el("div","","installed-tools");panel.append(toolsList);
      disclosure.append(el("p",`A tool card shows its CPU and RAM history after ${OBSERVATION_MINUTES} observed minutes at or below ${CPU_CEILING}% of device CPU with at least ${formatMemory(String(RAM_FLOOR))} resident RAM. Monitoring gaps restart the timer. Tools can still be serving requests.`,"hint"));
      if(inventory?.warnings.length)panel.append(el("p",inventory.warnings.join(" "),"warning"));container.append(panel);container.append(disclosure);renderTools();
    } else {
      const panel=el("section","","activity-panel panel"),heading=el("div","","panel-heading");const title=el("h2",scope==="all"?"Running apps and processes":scope==="ai"?"Running AI apps":"Running AI & development apps");heading.append(title);
      const filters=el("div","","activity-filters");const search=document.createElement("input");search.type="search";search.placeholder="Search Chrome, Docker, tool, or PID…";search.setAttribute("aria-label","Search processes");search.value=processQuery;search.oninput=()=>{processQuery=search.value;processState.page=0;renderProcesses();};
      const sort=document.createElement("select");sort.setAttribute("aria-label","Process sort order");sort.add(new Option("RAM: high to low","memory"));sort.add(new Option("CPU: high to low","cpu"));sort.add(new Option("GPU: high to low","gpu"));
      if(!macTelemetry)sort.add(new Option(telemetryCopy.byVram,"vram"));
      else heading.append(el("small","","hint gpu-shared-memory"));
      sort.add(new Option(telemetryCopy.byTcp,"tcp"));
      sort.value=processSort;sort.onchange=()=>{processSort=sort.value as ProcessSort;processState.page=0;renderProcesses();};
      const filter=document.createElement("select");filter.setAttribute("aria-label","Process scope");filter.add(new Option("AI & development","workspace"));filter.add(new Option("AI only","ai"));filter.add(new Option("All processes","all"));filter.value=scope;filter.onchange=()=>{scope=processScope(filter.value);title.textContent=scope==="all"?"Running apps and processes":scope==="ai"?"Running AI apps":"Running AI & development apps";try{localStorage.setItem("roomit-process-scope",scope);}catch{}processState.page=0;renderProcesses();};filters.append(search,sort,filter);
      processes=el("div");panel.append(heading,filters,processes);
      const networks=el("section","","network-list"),label=document.createElement("label");
      const networkHeading=el("h2","Device network traffic");
      networkHeading.id="device-network-heading";
      networks.setAttribute("aria-labelledby",networkHeading.id);
      label.textContent="Network adapter ";
      networkSelect=document.createElement("select");networkSelect.setAttribute("aria-label","Network adapter");
      networkSelect.onchange=()=>{networkName=networkSelect!.value;updateNetwork();};label.append(networkSelect);
      networkReading=el("div","","network-rates");networkStatus=el("p","","hint");
      networks.append(networkHeading,label,networkReading,networkStatus);
      container.append(panel,agents.panel,networks);
    }
    updateLive();
  }
  return {coverage,show(view,nextReport,nextGroups){
    const changed=current!==view||report!==nextReport||groups!==nextGroups;
    current=view;
    alerts.button.hidden=view!=="activity";
    budgets.trigger.hidden=view!=="activity";
    alerts.sync(paused);
    if(!shouldSample())interruptSampling();
    report=nextReport;groups=nextGroups;
    container.hidden=!["control","tools","activity"].includes(view);
    if(changed)render();
    clearTimeout(timer);
    if(visible()&&isTauri()&&!inventory&&!inventoryBusy)void discover();
    if(shouldSample())void poll();
  }};
}
