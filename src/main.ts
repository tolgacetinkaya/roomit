import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { formatBytes, formatCount, scanSummary } from "./report";
import type { InspectionReport, ScanProgress } from "./report";
import { groupReport } from "./groups";
import type { GroupedReport, GroupSort } from "./groups";
import { renderResults } from "./results";
import {storageCopy} from "./locales/en-storage";
import {inspectionCopy,workspacePages} from "./locales/en-workspace";
import {slots,reportSlot,selectionSlot,workspaceSlot,type ScanSlot} from "./scan-slots";
import {scopeCopy} from "./locales/en-scan-slots";
import "./scan-slots.css";
import type { ResultView } from "./results";
import { scanTarget, usedPercent } from "./scan";
import type { LocalDisk, ScanMode } from "./scan";
import { icon } from "./icons";
import type { IconName } from "./icons";
import { installRevealShortcut, revealShortcut } from "./reveal";
import {installArchive} from "./archive-candidates";
import {archiveCopy} from "./locales/en-archive";
import "./archive.css";
import { parseMinimumGb } from "./size-filter";
import { disposeSizeBrowser } from "./size-browser";
import { installExclusions } from "./exclusions";
import { installLocations } from "./locations";
import { locationCopy } from "./locales/en-locations";
import { snapshotTitle, snapshotDate, snapshotDuration } from "./snapshot";
import { installFreshness } from "./freshness";
import "./styles.css";
import "./workspace.css";
import { installWorkspace } from "./workspace";
import { installMcp } from "./mcp-panel";
import { installShell } from "./shell";
import "./shell.css";
import {installUpdates} from "./updates";
import "./updates.css";
import {reportMessage} from "./legacy-messages";
import aiCatalog from "./ai-catalog.json";
import "./scan-coverage.css";
import "./workspace-layout.css";
import "./serigrafi.css";
import {pathName,pathKey} from "./groups";
import {revealActions} from "./reveal";
import type {ProjectDiscovery} from "./project-context";
import {dependencyButton, dependencyPanel} from "./dependency-review";
import {duplicatePanel} from "./duplicate-panel";
import {projectCopy} from "./locales/en-projects";
import {worktreePanel} from "./worktree-panel";

function element<T extends HTMLElement>(selector: string): T {
  const result = document.querySelector<T>(selector);
  if (!result) throw new Error(`Missing interface element: ${selector}`);
  return result;
}
const form = element<HTMLFormElement>("#inspect-form");
const scanPanel = element<HTMLElement>(".scan-panel");
const input = element<HTMLInputElement>("#root");
const button = element<HTMLButtonElement>("#inspect-button");
const cancelButton = element<HTMLButtonElement>("#cancel-button");
const status = element<HTMLParagraphElement>("#status");
const results = element<HTMLDivElement>("#results");
const freshness = installFreshness();
installRevealShortcut(results);
const progressBar = element<HTMLProgressElement>("#scan-progress");
const currentPath = element<HTMLParagraphElement>("#current-path");
const chooseFolder = element<HTMLButtonElement>("#choose-folder");
const refreshRoots = element<HTMLButtonElement>("#refresh-roots");
const folderTarget = element<HTMLDivElement>("#folder-target");
const computerTarget = element<HTMLDivElement>("#computer-target");
const diskTarget = element<HTMLDivElement>("#disk-target");
const aiTarget = element<HTMLDivElement>("#ai-target");
const aiToolSelect = element<HTMLSelectElement>("#ai-tool-select");
for (const tool of [...aiCatalog].sort((a,b)=>a.name.localeCompare(b.name,"en"))) aiToolSelect.add(new Option(tool.name,tool.id));
const aiScopeLabel = () => aiToolSelect.value ? `${aiToolSelect.selectedOptions[0]?.textContent || "Selected app"} data locations` : "Known AI data locations";
function restoreAiScope(report: InspectionReport): void {
  const id = report.scope === "ai" ? report.aiToolId || "" : "";
  // Keep an unrecognized saved ID explicit so a rescan cannot silently broaden.
  if (id && ![...aiToolSelect.options].some(option=>option.value===id)) aiToolSelect.add(new Option(`Unavailable tool (${id})`,id));
  aiToolSelect.value = id;
}
const diskSelect = element<HTMLSelectElement>("#disk-select");
const diskInfo = element<HTMLDivElement>("#disk-info");
const toggleScan = element<HTMLButtonElement>("#toggle-scan");
const openMap = element<HTMLButtonElement>("#open-map");
const mcpAccess = installMcp(openMap);
const duplicates = duplicatePanel();
openMap.textContent = storageCopy.explore;
openMap.addEventListener("click", () => navigate("ai"));
const rootsLabel = element<HTMLParagraphElement>("#computer-roots");
const modeInputs = Array.from(document.querySelectorAll<HTMLInputElement>('input[name="scan-mode"]'));
for (const radio of modeInputs) radio.parentElement?.prepend(icon(radio.value as IconName));
const navIcons: Record<string, IconName> = { control: "overview", tools: "ai", activity: "computer", overview: "disk", projects: "project", ai: "ai", largest: "folder", details: "details" };
for (const nav of document.querySelectorAll<HTMLButtonElement>("#result-tabs button")) nav.prepend(icon(navIcons[nav.dataset.view || "overview"]));
chooseFolder.prepend(icon("folder")); button.append(icon("arrow"));
element(".local-badge").prepend(icon("shield"));
let activeScan: string | null = null;
let cancelRequested = false;
let pickingFolder = false;
element("#ai-scope-description").textContent=locationCopy.scope;
element("#ai-target .hint").textContent=locationCopy.hint;
const locations=installLocations(aiToolSelect,busy=>{pickingFolder=busy;updateControls();});
let rootsLoading = false;
let restoring = isTauri();
let preparingRescan = false;
let lastScanError = false;
let scanStartedAt = 0;
let disks: LocalDisk[] = [];
let diskRequest = 0;
let exclusions: ReturnType<typeof installExclusions> | undefined;
let archive:ReturnType<typeof installArchive>|undefined;
let editorBusy=false;
let worktrees:ReturnType<typeof worktreePanel>|undefined;
const updates = installUpdates(() => editorBusy || Boolean(archive?.busy()) || Boolean(activeScan) || restoring || preparingRescan, updateControls);
const scanMode = (): ScanMode => (modeInputs.find((radio) => radio.checked)?.value || "folder") as ScanMode;
const target = () => scanTarget(scanMode(), input.value, diskSelect.value, disks, rootsLoading, aiToolSelect.value);

function updateControls(): void {
  const native = isTauri();
  const scanBusy = editorBusy || Boolean(archive?.busy()) || Boolean(activeScan) || pickingFolder || restoring || preparingRescan || updates.busy();
  exclusions?.update(scanBusy);
  archive?.sync();
  worktrees?.sync();
  const busy = scanBusy || Boolean(exclusions?.busy);
  for(const action of scopeStrip.querySelectorAll("button")) action.disabled=!native||busy||!exclusions?.ready;
  const mode = scanMode();
  folderTarget.hidden = mode !== "folder"; computerTarget.hidden = mode !== "computer";
  diskTarget.hidden = mode !== "disk"; aiTarget.hidden = mode !== "ai";
  refreshRoots.hidden = mode === "folder" || mode === "ai";
  diskInfo.hidden = mode === "folder" || mode === "ai" || rootsLoading || !disks.length;
  diskSelect.disabled = !native || busy || rootsLoading;
  aiToolSelect.disabled = !native || busy;
  locations.update(mode==="ai",busy||!exclusions?.ready);
  for (const action of document.querySelectorAll<HTMLButtonElement>("[data-scan-tool]")) action.disabled = !native || busy || !exclusions?.ready;
  input.disabled = !native || busy;
  chooseFolder.disabled = !native || busy;
  refreshRoots.disabled = !native || busy || rootsLoading;
  for (const radio of modeInputs) radio.disabled = !native || busy;
  button.disabled = !native || busy || !exclusions?.ready || !target();
  element<HTMLButtonElement>("#retry-last-scan").disabled = !native || busy;
  element<HTMLButtonElement>("#rescan-snapshot").disabled = !native || busy || !exclusions?.ready;
  element<HTMLButtonElement>("#quick-ai-scan").disabled = !native || busy || !exclusions?.ready;
  element<HTMLButtonElement>("#sidebar-new-scan").disabled = busy;
  element<HTMLButtonElement>("#menu-new-scan").disabled = busy;
  element("#runtime-note").textContent = !native ? "Browser preview · Scanning is available in the desktop app."
    : mode === "ai" ? locationCopy.runtime
    : mode === "folder" ? "Selecting a folder does not start a scan. Subfolders are included."
    : mode === "disk" ? "Selected disk only · No item or depth limit"
    : "All local disks · Network volumes excluded · No item limit";
}

function renderDisks(): void {
  diskInfo.replaceChildren();
  const visible = scanMode() === "disk" ? disks.filter((disk) => disk.path === diskSelect.value) : disks;
  for (const disk of visible) {
    const row = document.createElement("div"); row.className = "disk-capacity";
    const title = document.createElement("strong"); title.textContent = `${disk.name || "Local disk"} · ${disk.path}`;
    const capacity = document.createElement("span");
    const percentage = usedPercent(disk);
    capacity.textContent = percentage === null ? "Capacity unavailable" : `${formatBytes(disk.availableSpace)} free / ${formatBytes(disk.totalSpace)}`;
    row.append(title, capacity);
    if (percentage !== null) {
      const meter = document.createElement("meter"); meter.min = 0; meter.max = 100; meter.value = percentage;
      meter.setAttribute("aria-label", `${disk.path} used: ${percentage}%`); row.append(meter);
    }
    diskInfo.append(row);
  }
}

async function loadComputerRoots(): Promise<void> {
  const request = ++diskRequest;
  const previous = diskSelect.value;
  rootsLoading = true; disks = [];
  diskSelect.replaceChildren(new Option("Loading disks…", ""));
  rootsLabel.textContent = "Finding local disks…";
  updateControls();
  try {
    const found = await invoke<LocalDisk[]>("local_disks");
    if (request !== diskRequest) return;
    disks = found;
    diskSelect.replaceChildren(new Option(found.length ? "Select a disk to scan…" : "No scannable disks found", ""));
    for (const disk of found) diskSelect.add(new Option(`${disk.path} — ${disk.name || "Local disk"}${disk.removable ? " · Removable" : ""}`, disk.path));
    if (found.some((disk) => disk.path === previous)) diskSelect.value = previous;
    rootsLabel.textContent = found.length ? `${found.length} local disks: ${found.map((disk) => disk.path).join(" · ")}` : "No scannable local disks found.";
    renderDisks();
  } catch (error: unknown) {
    if (request === diskRequest) {
      rootsLabel.textContent = `Could not load disks: ${String(error)}`;
      diskSelect.replaceChildren(new Option("Disks unavailable · Refresh", ""));
      status.className = "warning"; status.textContent = rootsLabel.textContent;
    }
  } finally {
    if (request === diskRequest) { rootsLoading = false; updateControls(); renderScanLayout(); }
  }
}

chooseFolder.addEventListener("click", async () => {
  if (activeScan || pickingFolder || !isTauri()) return;
  pickingFolder = true; updateControls();
  try {
    const folder = await open({ directory: true, multiple: false, recursive: true,
      title: "Roomit — Select a folder to scan", defaultPath: input.value || undefined,
      canCreateDirectories: false, fileAccessMode: "scoped" });
    if (folder !== null) {
      input.value = folder;
      lastScanError = false;
      status.className = "";
      status.textContent = "Folder selected. Start the scan when you are ready.";
    }
  } catch (error: unknown) {
    lastScanError = true;
    status.className = "warning";
    status.textContent = `Could not open the folder picker: ${String(error)}`;
  } finally { pickingFolder = false; updateControls(); renderScanLayout(); }
});
for (const radio of modeInputs) radio.addEventListener("change", () => {
  diskRequest += 1; rootsLoading = false;
  lastScanError = false; status.className = "";
  status.textContent = "Scope selected. Start the scan when you are ready.";
  updateControls();
  renderScanLayout();
  if (["disk", "computer"].includes(scanMode()) && isTauri()) void loadComputerRoots();
});
refreshRoots.addEventListener("click", () => {
  if (!activeScan && !rootsLoading && isTauri()) void loadComputerRoots();
});
diskSelect.addEventListener("change", () => {
  lastScanError = false; renderDisks(); updateControls(); renderScanLayout(); status.className = "";
  status.textContent = diskSelect.value ? "Disk selected. Start the scan when you are ready." : "Select a disk to scan.";
});

const search = element<HTMLInputElement>("#result-search");
const viewQueries = new Map<ResultView,string>();
const caption = element<HTMLParagraphElement>("#result-caption");
const sizeForm = element<HTMLFormElement>("#size-filter-form");
const sortSelect = element<HTMLSelectElement>("#result-sort");
const resultsHeader = element(".results-header");
let groupSort: GroupSort = "size";
function refreshFilteredList():void {
  renderCurrent(results.querySelector<HTMLElement>(".map-locations")?.dataset.selectedTool);
}
sortSelect.addEventListener("change", () => { groupSort = sortSelect.value as GroupSort; refreshFilteredList(); });
const minimumInput = element<HTMLInputElement>("#minimum-gb");
const sizeError = element<HTMLParagraphElement>("#size-filter-error");
let minimumBytes = 0n;
sizeForm.addEventListener("submit", (event) => {
  event.preventDefault();
  const parsed = parseMinimumGb(minimumInput.value);
  sizeError.hidden = parsed.error === null; sizeError.textContent = parsed.error || "";
  minimumInput.setAttribute("aria-invalid", String(parsed.error !== null));
  if (parsed.bytes === null) return;
  minimumBytes = parsed.bytes; renderCurrent();
});
element("#clear-size-filter").addEventListener("click", () => {
  minimumInput.value = ""; minimumBytes = 0n; minimumInput.removeAttribute("aria-invalid");
  sizeError.hidden = true; sizeError.textContent = ""; renderCurrent(); minimumInput.focus();
});
const viewButtons = Array.from(document.querySelectorAll<HTMLButtonElement>("#result-tabs button"));
let lastReport: InspectionReport | null = null;
let grouped: GroupedReport | null = null;
const reports=new Map<ScanSlot,{report:InspectionReport;groups:GroupedReport;restored:boolean}>();
let selectedSlot:ScanSlot="ai";
let monitoredId:string|null=null;
const scopeStrip=document.createElement("div");
scopeStrip.className="scan-slots";
const scopeOptions=document.createElement("div");
scopeOptions.className="view-switch";
scopeOptions.setAttribute("role","group");
scopeOptions.setAttribute("aria-label",scopeCopy.group);
const scopeAction=document.createElement("button");
scopeAction.type="button";
scopeAction.className="secondary";
scopeAction.onclick=()=>{
  if(selectedSlot==="ai")startAiScan();
  else {
    for(const radio of modeInputs)radio.checked=radio.value==="folder";
    diskRequest++;rootsLoading=false;
    input.value=reports.get("folder")?.report.root??"";
    openScanSetup();
    chooseFolder.click();
  }
};
const rescan=element<HTMLButtonElement>("#rescan-snapshot");
scopeStrip.append(scopeOptions,scopeAction,rescan);
element("#snapshot-banner").before(scopeStrip);
for(const slot of slots){
  const tab=document.createElement("button");
  tab.type="button";tab.className="secondary";tab.dataset.scope=slot;
  tab.textContent=scopeCopy[slot];
  tab.onclick=()=>{
    selectedSlot=slot;
    search.value="";viewQueries.clear();
    lastScanError=false;
    renderCurrent();
  };
  scopeOptions.append(tab);
}
function updateScopeStrip(){
  const inspect=isInspectionView()&&!inArchive()&&(reports.size>0||currentView==="largest"||currentView==="details");
  const visible=currentView==="ai"||inspect||currentView==="control"&&!!lastReport;
  scopeStrip.hidden=!visible||settingsExpanded||!!activeScan||restoring;
  scopeOptions.hidden=currentView==="control";
  for(const tab of scopeOptions.querySelectorAll("button")){
    const slot=tab.dataset.scope as ScanSlot;
    tab.hidden=(slot==="device"||slot==="tool")&&!reports.has(slot);
    tab.setAttribute("aria-pressed",String(selectedSlot===slot));
    if(slot==="device")tab.textContent=reports.get(slot)?.report.scope==="computer"?scopeCopy.deviceAll:scopeCopy.singleDisk;
  }
  scopeAction.hidden=selectedSlot!=="folder"&&(selectedSlot!=="ai"||!!lastReport);
  scopeAction.textContent=selectedSlot==="folder"?(lastReport?scopeCopy.change:scopeCopy.select):scopeCopy.start;
  rescan.hidden=!lastReport;
  if(currentView==="control")scopeAction.hidden=true;
}
function activateReport(){
  const key=workspaceSlot(currentView,selectedSlot,reports.has("ai"));
  const value=activeScan?undefined:reports.get(key);
  lastReport=value?.report??null;
  grouped=value?.groups??null;
  restoredReport=value?.restored??false;
}
let discovery:ProjectDiscovery={projects:[],warnings:[]};
let discovering=false;
let projectError="";
async function refreshProjects():Promise<void>{
  if(discovering||!isTauri())return;
  discovering=true;projectError="";
  const includeSessionFiles=currentView==="largest";
  try{discovery=await invoke<ProjectDiscovery>("discover_projects",{includeSessionFiles});}
  catch(error){projectError=String(error);discovery={projects:[],warnings:[]};}
  finally{
    discovering=false;
    if(currentView==="largest" && !includeSessionFiles) void refreshProjects();
    else if(currentView==="projects"||currentView==="largest") renderCurrent();
  }
}
let currentView: ResultView = "control";
let largeMode:"all"|"archive"="all";
const inArchive=()=>currentView==="largest" && largeMode==="archive";
const archiveBlocked=()=>editorBusy||Boolean(activeScan)||pickingFolder||restoring||preparingRescan||updates.busy()||Boolean(exclusions?.busy)||!exclusions?.ready;
archive=installArchive(archiveBlocked,updateControls);
worktrees=worktreePanel(()=>archiveBlocked()||Boolean(archive?.busy()),busy=>{editorBusy=busy;updateControls();});
const largeNav=document.createElement("div");largeNav.className="view-switch archive-nav";
largeNav.setAttribute("role","group");largeNav.setAttribute("aria-label",archiveCopy.tabs);
for(const [value,label] of [["all",archiveCopy.all],["archive",archiveCopy.candidates]] as const){
  const tab=document.createElement("button");tab.type="button";tab.textContent=label;tab.dataset.largeMode=value;
  tab.className="secondary";tab.onclick=()=>{largeMode=value;renderCurrent();};largeNav.append(tab);
}
resultsHeader.before(largeNav);sizeForm.after(archive.panel);
const workspace = installWorkspace(element("#workspace-panel"), navigate, startAiScan,
  () => !isTauri() || Boolean(archive?.busy()) || archiveBlocked(),
  busy=>{editorBusy=busy;updateControls();},toolId=>{
    if(archiveBlocked()||archive?.busy())return;
    aiToolSelect.value=toolId;
    for(const radio of modeInputs)radio.checked=radio.value==="ai";
    openScanSetup();
    locations.show();
  });
const shell = installShell(navigate, openScanSetup);
let settingsExpanded = false;
let restoredReport = false;
let navigationRevision = 0;
toggleScan.addEventListener("click", () => {
  settingsExpanded = !settingsExpanded; renderScanLayout();
  if (!settingsExpanded) element<HTMLButtonElement>("#sidebar-new-scan").focus({ preventScroll: true });
});
function openScanSetup(): void {
  if (activeScan || restoring || preparingRescan || pickingFolder) return;
  settingsExpanded = true; renderScanLayout(); updateControls();
  scanPanel.scrollIntoView({ block: "start" });
  modeInputs.find(radio => radio.checked)?.focus({ preventScroll: true });
}
const isInspectionView=()=>currentView==="overview"||currentView==="projects"||currentView==="largest"||currentView==="details";
element("#quick-ai-scan").addEventListener("click", () => {
  if(isInspectionView())openScanSetup();
  else startAiScan();
});
function renderScanLayout(): void {
  const running = Boolean(activeScan);
  const needsExclusionSetup = Boolean(isTauri() && exclusions && !exclusions.busy && !exclusions.ready);
  const expanded = settingsExpanded || needsExclusionSetup;
  const aiView=currentView==="ai" || currentView==="control";
  openMap.hidden = currentView !== "control" || !lastReport;
  mcpAccess.hidden = currentView !== "control" || !isTauri();
  element("#quick-ai-scan").textContent = isInspectionView()?inspectionCopy.chooseScope:currentView==="ai"?"Scan all AI tools":"Scan AI data";

  element("#quick-ai-scan").hidden = inArchive() || currentView==="ai" || expanded || running || (aiView && !!lastReport);
  updateScopeStrip();
  element("#snapshot-banner").hidden=expanded||running||inArchive()||!lastReport||["tools","activity"].includes(currentView)
    || (["ai","details","control"].includes(currentView)&&!lastReport?.persistenceError);
  element("#main").classList.toggle("choosing-scope",expanded);
  scanPanel.hidden = !expanded && !running && !lastScanError;
  form.hidden = !expanded || running;
  scanPanel.classList.toggle("scan-running", running);
  element(".scan-state").hidden = !running && !lastScanError;
  element(".scan-scope-note").hidden = !expanded || running;
  toggleScan.hidden = !expanded || running || needsExclusionSetup;
  toggleScan.textContent = "Close";
  toggleScan.setAttribute("aria-expanded", String(!form.hidden));
  element("#inspect-title").textContent = running ? (scanMode() === "ai" ? `Scanning ${aiScopeLabel()}` : "Scan in progress") : "Choose a scan scope";
  element("#scan-caption").textContent = scanMode() === "ai" ? `${aiScopeLabel()} · ${locationCopy.caption}`
    : scanMode() === "computer" ? "All connected local disks" : scanMode() === "disk" ? `One disk · ${pathName(diskSelect.value) || "Select disk"}` : pathName(input.value) || "Select a folder to inspect, including its subfolders.";
  element("#scan-elapsed").hidden = !running;
  element(".report-panel").hidden = ["control", "tools", "activity"].includes(currentView) || expanded || running;
}
function navigate(view: ResultView, tool?: string): void {
  const changed = view !== currentView;
  const main=element("#main");
  const fromContent=main.contains(document.activeElement);
  if(changed){
    if(!activeScan&&!lastScanError)settingsExpanded=false;
    viewQueries.set(currentView,search.value);
    search.value=viewQueries.get(view)??"";
  }
  if(view==="ai" && changed && !activeScan){
    if(currentView==="control"||currentView==="tools"){
      selectedSlot=lastReport?.aiToolId && (tool || !reports.has("ai"))?"tool":"ai";
    }else if(!tool)selectedSlot="ai";
  }
  navigationRevision++; currentView = view;
  if(changed&&(view==="projects"||view==="largest"))void refreshProjects();
  if(tool)search.value="";
  renderCurrent(tool);
  if (changed) {
    main.scrollTop=0;
    if(fromContent)main.focus({preventScroll:true});
  }
}
function renderCurrent(tool?: string): void {
  clearTimeout(searchTimer);
  disposeSizeBrowser();
  activateReport();
  renderScanLayout();
  workspace.show(currentView, lastReport, grouped);
  const historic=lastReport?.sizeIndexId!==monitoredId;
  freshness.set(historic?null:monitoredId, historic||currentView==="largest"||currentView==="details"||currentView==="ai");
  if (lastReport) {
    element("#rescan-snapshot").textContent=lastReport.scope==="ai"?(lastReport.aiToolId?"Rescan "+(aiCatalog.find(t=>t.id===lastReport!.aiToolId)?.name??lastReport.aiToolId):"Rescan all AI tools"):"Rescan this scope";
    const label=lastReport.scope==="computer"?scopeCopy.deviceAll:pathName(lastReport.root);
    element("#snapshot-title").textContent = currentView==="largest"
      ? [label,snapshotDate(lastReport.scannedAtMs),snapshotDuration(lastReport.scanDurationMs)||scopeCopy.missing].join(" · ")
      : ["ai","control","details"].includes(currentView)?scopeCopy.details:snapshotTitle(lastReport, restoredReport);
    element("#snapshot-date").textContent = snapshotDate(lastReport.scannedAtMs);
    element("#snapshot-offline").hidden = !restoredReport&&!historic;
    element("#snapshot-offline").textContent = scopeCopy.saved;
    element("#snapshot-freshness").hidden=historic;
    element("#snapshot-save-error").hidden = !lastReport.persistenceError;
    element("#snapshot-save-status").hidden = !lastReport.persistenceError;
    element("#snapshot-save-status").textContent = lastReport.persistenceError ? storageCopy.saveFailed : "";
    element("#snapshot-save-error").textContent = lastReport.persistenceError
      ? `This scan could not be saved and is only available while Roomit is open. Your previous saved scan was preserved. ${lastReport.persistenceError}` : "";
  }
  const showArchive=inArchive();
  sizeForm.hidden=currentView!=="largest"||showArchive||!lastReport;
  largeNav.hidden=currentView!=="largest";
  for(const tab of largeNav.querySelectorAll("button"))tab.setAttribute("aria-pressed",String(tab.dataset.largeMode===largeMode));
  archive!.panel.hidden=!showArchive;
  results.hidden=showArchive;
  resultsHeader.hidden=showArchive || (currentView==="ai" && !grouped?.ai.length) || (isInspectionView() && currentView!=="projects" && !lastReport);
  if(showArchive)archive!.open();
  for (const tab of viewButtons) tab.setAttribute("aria-pressed", String(tab.dataset.view === currentView));
  search.disabled = !lastReport && currentView!=="projects";
  search.placeholder=currentView==="projects"?projectCopy.search:currentView==="overview"||currentView==="largest"||currentView==="details"?inspectionCopy.search[currentView]:"Search tools or folders…";
  search.labels![0].textContent=search.placeholder;
  element("#reveal-hint").hidden = showArchive || !lastReport || currentView==="ai";
  element("#reveal-hint").textContent = `Focus an item and press ${revealShortcut} to reveal its location.`;
  const page = workspacePages[currentView];
  element("#page-title").textContent = page.title;
  shell.setTitle(page.title);
  const description = element("#page-description");
  description.textContent = showArchive ? archiveCopy.intro : page.description;
  description.hidden = !description.textContent;
  const resultsTitle = element("#results-title");
  resultsTitle.textContent = currentView === "overview" ? "Scan summary" : currentView === "ai" ? "Your AI storage" : currentView === "details" ? "Scan coverage" : page.title;
  resultsTitle.hidden = currentView === "ai" || resultsTitle.textContent === page.title;
  element("#result-sort-label").hidden = currentView !== "ai" && currentView !== "projects";
  const sessionProjects=lastReport?.growth?.sessions?.groups.flatMap(g=>
    g.owner.kind==="project" ? [pathKey(g.owner.project)] : []) ?? [];
  const projectCount=new Set([...discovery.projects.map(p=>pathKey(p.path)),...(grouped?.projects??[]).map(p=>pathKey(p.location)),...sessionProjects]).size;
  element("#project-count").textContent = grouped||projectCount ? formatCount(projectCount) : "—";
  element("#ai-count").textContent = reports.has("ai") ? formatCount(reports.get("ai")!.groups.ai.length) : "—";
  if(showArchive){
    results.replaceChildren();caption.textContent=archiveCopy.intro;return;
  }
  const expandedProjects=new Set(Array.from(results.querySelectorAll<HTMLDetailsElement>("details[data-project-row][open]"),row=>row.dataset.projectRow));
  const focusedProject=document.activeElement?.matches("details[data-project-row] > summary")
    ? document.activeElement.parentElement?.dataset.projectRow : undefined;
  if (lastReport && grouped) {
    results.replaceChildren(renderResults(lastReport, grouped, currentView, search.value, navigate, minimumBytes, groupSort, discovery.projects, tool));
    caption.textContent = "";
  } else if(currentView==="projects"){
    results.replaceChildren();caption.textContent="";
  } else if(currentView==="ai" || selectedSlot==="folder") {
    const empty=document.createElement("div");
    empty.className="scope-empty panel";
    empty.append(icon(selectedSlot==="folder"?"folder":"ai"));
    const text=document.createElement("p");
    text.textContent=restoring?scopeCopy.loading:selectedSlot==="folder"?scopeCopy.folderHint:scopeCopy.empty;
    empty.append(text);
    results.replaceChildren(empty);
    caption.textContent="";
  } else {
    const empty = document.createElement("div"); empty.className = "empty-state";
    const intro = document.createElement("div"); intro.className = "empty-intro";
    const title = document.createElement("h3"); title.textContent = activeScan ? "Preparing results…" : "No scans yet";
    const message = document.createElement("p"); message.textContent = activeScan
      ? "Measuring file sizes and grouping projects and tools. Follow progress above and cancel at any time."
      : currentView==="details"||currentView==="largest"?inspectionCopy.empty[currentView]:inspectionCopy.empty.overview;
    intro.append(title, message); empty.append(intro);
    results.replaceChildren(empty);
    caption.textContent = "";
  }
  if(currentView==="ai"){
    const info=document.createElement("details");
    info.className="map-explorer";
    const title=document.createElement("summary");title.textContent=storageCopy.coverage;
    const sizeNote = document.createElement("p");
    sizeNote.className = "hint";
    sizeNote.textContent = storageCopy.mapSizeNote;
    info.append(title,sizeNote,workspace.coverage());
    (results.querySelector(".ai-report-details")??results).append(info);
  }
  if(currentView==="projects"){
    const panel=document.createElement("section");panel.className="panel workspace-projects";
    const header=document.createElement("div");header.className="panel-heading";
    const title=document.createElement("h2");title.textContent=projectCopy.workspaces;
    const reload=document.createElement("button");reload.type="button";reload.className="secondary";reload.textContent=discovering?projectCopy.checking:projectCopy.refresh;reload.disabled=discovering||!isTauri();
    reload.onclick=()=>{void refreshProjects();renderCurrent();};header.append(title,reload);panel.append(header);
    const query=search.value.trim().toLowerCase();
    const visible=discovery.projects.filter(p=>[p.path,...p.running,...p.recent].some(s=>s.toLowerCase().includes(query)));
    if(!discovering&&!projectError&&visible.length){
      const counts=document.createElement("p");counts.className="hint";
      counts.textContent=projectCopy.workspaceCounts(visible.length,visible.filter(project=>project.running.length>0).length);
      panel.append(counts);
    }
    for(const p of visible){
      const row=document.createElement("article");row.className="workspace-project";
      const details=document.createElement("details");details.dataset.revealOwner="";details.dataset.projectRow="workspace:"+p.path;
      const summary=document.createElement("summary");
      const title=document.createElement("strong");title.textContent=pathName(p.path);
      const info=document.createElement("span");info.className="workspace-state";
      info.textContent=p.running.length?projectCopy.openIn(p.running):projectCopy.recentIn(p.recent);
      const path=document.createElement("small");path.textContent=p.path;path.className="report-path";
      summary.append(title,info);details.append(summary,path);
      if(p.lastUsed){const last=document.createElement("small");last.textContent=projectCopy.lastSession(new Date(p.lastUsed*1000).toLocaleString());details.append(last);}
      const actions = revealActions([p.path]);
      actions.append(dependencyButton(p.path));
      details.append(actions);row.append(details);panel.append(row);
    }
    const message=[projectError,...discovery.warnings,!discovering&&!visible.length?projectCopy.noWorkspaces:""].filter(Boolean).join(" ");
    if(message){const hint=document.createElement("p");hint.className="hint";hint.textContent=message;panel.append(hint);}
    const help=document.createElement("details");help.className="project-help";
    const helpTitle=document.createElement("summary");helpTitle.textContent=projectCopy.workspaceHelp;
    const evidence=document.createElement("p");evidence.textContent=projectCopy.workspaceEvidence;
    help.append(helpTitle,evidence);panel.append(help);
    results.prepend(worktrees!.show(query),panel);results.append(dependencyPanel,duplicates);
    for(const row of results.querySelectorAll<HTMLDetailsElement>("details[data-project-row]")){
      row.open=expandedProjects.has(row.dataset.projectRow);
      if(focusedProject===row.dataset.projectRow)row.querySelector("summary")?.focus({preventScroll:true});
    }
  }
}
setInterval(() => {
  if (!activeScan || !scanStartedAt) return;
  const seconds = Math.floor((performance.now() - scanStartedAt) / 1000);
  element("#scan-elapsed").textContent = `${Math.floor(seconds / 60).toString().padStart(2, "0")}:${(seconds % 60).toString().padStart(2, "0")}`;
}, 1000);
function clearReport(): void {
  lastReport = null; grouped = null; viewQueries.clear(); search.value = ""; renderCurrent();
}
function rememberReport(report: InspectionReport, restored = false): void {
  report = {...report,
    root: report.scope === "ai" && report.root === "Bilinen AI veri konumları" ? "Known AI data locations" : report.scope === "computer" && report.root === "Bütün bilgisayar" ? "Whole computer" : report.root,
    findings: report.findings.map(item => ({...item, reason: reportMessage(item.reason), tool: reportMessage(item.tool)})),
    warnings: report.warnings.map(reportMessage),
    roots: report.roots.map(root => ({...root, error: root.error ? reportMessage(root.error) : null})),
    persistenceError: report.persistenceError ? reportMessage(report.persistenceError) : report.persistenceError,
  };
  reports.set(reportSlot(report),{report,groups:groupReport(report),restored});
}
async function loadLastScan(): Promise<void> {
  if (!isTauri() || activeScan || pickingFolder) return;
  restoring = true; updateControls();
  const requestedAt = navigationRevision;
  let failed=false;
  try {
    const latest=await invoke<InspectionReport|null>("load_last_scan");
    if(latest){
      monitoredId=latest.sizeIndexId;
      rememberReport(latest,true);
      if(requestedAt===navigationRevision){
        selectedSlot=reportSlot(latest);
        const mode=latest.scope==="recursive"?"folder":latest.scope;
        restoreAiScope(latest);
        for(const radio of modeInputs)radio.checked=radio.value===mode;
        if(mode==="folder")input.value=latest.root;
        if(mode==="disk"||mode==="computer"){
          await loadComputerRoots();
          if(mode==="disk"){diskSelect.value=disks.some(disk=>disk.path===latest.root)?latest.root:"";renderDisks();}
        }
      }
    }
  } catch {failed=true;}
  // Keep each immutable report paired with its own native size index.
  for(const slot of slots){
    if(reports.has(slot))continue;
    try{
      const report=await invoke<InspectionReport|null>("load_last_scan",{slot});
      if(report&&reportSlot(report)===slot)rememberReport(report,true);
    }catch{failed=true;}
  }
  element("#restore-state").hidden=!failed;
  if(failed)element("#restore-message").textContent=scopeCopy.unavailable;
  restoring=false;renderCurrent();updateControls();
}
element("#retry-last-scan").addEventListener("click", () => void loadLastScan());
element("#rescan-snapshot").addEventListener("click", async () => {
  if (!lastReport || activeScan || restoring || preparingRescan || pickingFolder || !exclusions?.ready) return;
  preparingRescan = true;
  const report = lastReport;
  const mode = report.scope === "recursive" ? "folder" : report.scope;
  restoreAiScope(report);
  settingsExpanded = true; renderCurrent();
  for (const radio of modeInputs) radio.checked = radio.value === mode;
  if (mode === "folder") input.value = report.root;
  else if (mode === "disk" || mode === "computer") {
    await loadComputerRoots();
    if (mode === "disk") { diskSelect.value = disks.some(disk => disk.path === report.root) ? report.root : ""; renderDisks(); }
  }
  preparingRescan = false; updateControls();
  if (target()) form.requestSubmit();
  else { status.className = "warning"; status.textContent = "The previous scan disk is unavailable. Choose a scan scope."; }
});
for (const tab of viewButtons) tab.addEventListener("click", () => navigate(tab.dataset.view as ResultView));
function startAiScan(toolId = ""): void {
  if (!isTauri() || editorBusy || archive?.busy() || activeScan || restoring || preparingRescan || pickingFolder || updates.busy() || exclusions?.busy || !exclusions?.ready) return;
  if (toolId && !aiCatalog.some(tool=>tool.id===toolId)) return;
  aiToolSelect.value = toolId;
  diskRequest++; rootsLoading = false;
  for (const radio of modeInputs) radio.checked = radio.value === "ai";
  settingsExpanded = true; renderCurrent(); updateControls(); form.requestSubmit();
  scanPanel.scrollIntoView({block:"start"});
}
aiToolSelect.addEventListener("change", () => { updateControls(); renderScanLayout(); });
let searchTimer: ReturnType<typeof setTimeout> | undefined;
search.addEventListener("input", () => { clearTimeout(searchTimer); searchTimer = setTimeout(refreshFilteredList, 120); });

if (isTauri()) {
  element("#runtime-note").textContent = "Selecting a folder does not start a scan.";
} else {
  button.disabled = true; input.disabled = true;
  status.textContent = "Browser preview: open Roomit on your desktop to scan.";
}
exclusions = installExclusions(() => {
  updateControls();
  if (exclusions && !exclusions.busy && !exclusions.ready) { settingsExpanded = true; renderCurrent(); }
}, () => {
  queueMicrotask(()=>locations.refresh());
  status.className = "";
  status.textContent = lastReport ? "Exclusions saved. Current results belong to the previous scan. Rescan to apply your changes." : "Exclusions saved.";
});
void exclusions.load();
void loadLastScan();
updateControls();
renderCurrent();
cancelButton.addEventListener("click", async () => {
  const scanId = activeScan;
  if (!scanId || cancelRequested) return;
  cancelRequested = true; cancelButton.disabled = true;
  status.textContent = "Requesting cancellation. Measured results will be preserved…";
  try {
    const accepted = await invoke<boolean>("cancel_scan", { scanId });
    if (activeScan === scanId && !accepted) {
      cancelRequested = false; cancelButton.disabled = false;
      status.textContent = "Finishing the scan. Retry cancellation if needed.";
    }
  } catch (error: unknown) {
    if (activeScan === scanId) {
      cancelRequested = false; cancelButton.disabled = false;
      status.textContent = `Could not request cancellation: ${String(error)}`;
    }
  }
});
form.addEventListener("submit", async (event) => {
  event.preventDefault();
  const selection = target();
  if (!selection || !isTauri() || editorBusy || archive?.busy() || activeScan || pickingFolder || restoring || preparingRescan || updates.busy() || !exclusions?.ready) return;
  const { root, mode, aiToolId } = selection;
  const scanId = crypto.randomUUID();
  selectedSlot=selectionSlot(mode,aiToolId);
  activeScan = scanId; cancelRequested = false; lastScanError = false; scanStartedAt = performance.now();
  element("#scan-elapsed").textContent = "00:00";
  updateControls();
  button.disabled = true; input.disabled = true;
  cancelButton.hidden = false; cancelButton.disabled = true;
  progressBar.hidden = false;
  clearReport(); results.setAttribute("aria-busy", "true");
  status.className = ""; status.textContent = "Starting scan…";
  currentPath.textContent = mode === "computer" ? "Preparing local disks…" : pathName(root);
  const onProgress = new Channel<ScanProgress>();
  let focusCancel = true;
  onProgress.onmessage = (progress) => {
    if (activeScan !== scanId) return;
    cancelButton.disabled = progress.finished || cancelRequested;
    if (focusCancel && !cancelButton.disabled) {
      focusCancel = false;
      if (document.activeElement === document.body) cancelButton.focus({ preventScroll: true });
    }
    currentPath.textContent = mode==="ai" && !progress.finished && !progress.currentPath
      ? storageCopy.analyzing : pathName(progress.currentPath);
    const disk = mode === "computer" ? ` · Disk ${progress.rootIndex}/${progress.rootCount}` : "";
    if (!cancelRequested) status.textContent = `${progress.finished ? "Preparing results" : "Scanning"}${disk} · ${formatCount(progress.stats.filesScanned)} files · ${formatCount(progress.stats.directoriesScanned)} folders · ${formatBytes(progress.stats.totalLogicalBytes)}`;
  };
  try {
    const report = await invoke<InspectionReport>("inspect_workspace", { root, mode, aiToolId: aiToolId || null, scanId, onProgress });
    rememberReport(report);
    selectedSlot=reportSlot(report);
    monitoredId=report.sizeIndexId;
    settingsExpanded=false;
    if(currentView==="activity" || (currentView==="control" && selectedSlot!=="ai")
      || (currentView==="tools" && selectedSlot!=="tool"))currentView="ai";
    element("#restore-state").hidden = true;
    status.textContent = scanSummary(report);
    status.className = report.totalSizeComplete && report.status === "completed" ? "" : "warning";
  } catch (error: unknown) {
    settingsExpanded=true;
    lastScanError = true;
    status.className = "warning";
    status.textContent = `Scan could not be completed: ${String(error)}`;
  } finally {
    activeScan = null;
    renderCurrent();
    results.setAttribute("aria-busy", "false");
    progressBar.hidden = true; cancelButton.hidden = true;
    currentPath.textContent = "";
    button.disabled = false; input.disabled = false;
    updateControls();
    renderScanLayout();
  }
});
