import { categoryLabels, formatBytes, formatCount, sizeLabel } from "./report";
import type { Finding, InspectionReport, ProjectGit } from "./report";
import { filterGroups, pathKey, pathName, sortGroups } from "./groups";
import type { GroupSort } from "./groups";
import type { GroupedReport, ResultGroup } from "./groups";
import { icon } from "./icons";
import { revealActions, revealShortcut } from "./reveal";
import { renderSizeBrowser } from "./size-browser";
import {storageCopy} from "./locales/en-storage";
import {sessionPanel} from "./session-panel";
import {spikePanel} from "./spike-panel";
import {coverageCopy} from "./locales/en-coverage";
import {scanNotes} from "./scan-notes";
import { renderStorageMap, storageSummary } from "./storage-map";
import {locationLookup} from "./project-context";
import type {Workspace} from "./project-context";
import {projectReview, reviewCutoff} from "./project-review";
import {projectCopy} from "./locales/en-projects";
import {dependencyButton} from "./dependency-review";
import { modelPanel } from "./model-copies";
import { modelInventory } from "./model-inventory";
import { storageReview } from "./storage-review-panel";
import { toolLogo, toolId } from "./tool-logos";

export type ResultView = "control" | "tools" | "activity" | "overview" | "projects" | "ai" | "largest" | "details";
const node = (tag: string, text = "", className = ""): HTMLElement => {
  const result = document.createElement(tag); result.textContent = text; result.className = className; return result;
};
function paged<T>(items: T[], render: (item: T) => HTMLElement, pageSize = 25): HTMLElement {
  const wrapper = node("div", "", "paged-list");
  const list = node("div", "", "group-list");
  const more = document.createElement("button");
  more.type = "button"; more.className = "secondary load-more";
  let count = 0;
  const append = (): void => {
    const end = Math.min(count + pageSize, items.length);
    const fragment = document.createDocumentFragment();
    for (; count < end; count++) fragment.append(render(items[count]));
    list.append(fragment); more.hidden = count >= items.length;
    more.textContent = `Show more (${formatCount(count)} / ${formatCount(items.length)})`;
  };
  more.addEventListener("click", append); wrapper.append(list, more); append(); return wrapper;
}
function attachReveal(target: HTMLElement, paths: string[], focusable = false, summaryName?: string): void {
  target.dataset.revealOwner = "";
  if (focusable) target.tabIndex = 0;
  target.append(revealActions(paths, summaryName));
}
function expandable(title: string, subtitle: string, size: string, build: () => HTMLElement, paths: string[] = [], summaryName?: string): HTMLElement {
  const details = document.createElement("details"); details.className = "group-card";
  const summary = document.createElement("summary");
  const row = node("span", "", "group-row");
  const label = node("span", "", "group-label");
  label.append(node("strong", title), node("span", subtitle, "group-subtitle"));
  const right = node("span", "", "group-right");
  right.append(node("strong", size), node("span", "Details", "group-subtitle"));
  row.append(label, right); summary.append(row); details.append(summary);
  let built = false;
  details.addEventListener("toggle", () => {
    if (details.open && !built) { details.append(build()); built = true; }
  });
  if (!paths.length) return details;
  const card = node("div", "", "result-card"); card.append(details);
  attachReveal(card, paths, false, summaryName);
  summary.title = `Open details · Reveal location: ${revealShortcut}`;
  return card;
}
function findingRow(item: Finding): HTMLElement {
  const row = node("div", "", "member-row");
  const heading = node("div", "", "member-heading");
  heading.append(node("strong", pathName(item.path)), node("span", sizeLabel(item.logicalBytes, item.sizeComplete)));
  const path = node("p", item.path, "report-path");
  row.append(heading, node("p", `${categoryLabels[item.category]} · ${item.disposition === "protected" ? "Protected" : "Review required"}`, "muted"), path, node("p", item.reason, "hint"));
  attachReveal(row, [item.path], true);
  return row;
}
function projectActivity(git?: ProjectGit): HTMLElement {
  const info = node("dl", "", "project-activity");
  let date = "Rescan to check", changes = date;
  if (git?.state === "repository") {
    date = git.lastCommitTime === null ? "No project commits" : new Date(git.lastCommitTime * 1000).toLocaleDateString("en", {year:"numeric", month:"short", day:"numeric"});
    changes = git.dirty === null ? "Unavailable" : git.dirty ? "Changes present" : "Clean";
  } else if (git) {
    date = changes = git.state === "noRepository" ? "No Git repository" : "Unavailable";
  }
  for (const [label, value] of [["Last local project commit", date], ["Project changes", changes]]) {
    const field = node("div");
    field.append(node("dt", label), node("dd", value)); info.append(field);
  }
  return info;
}
function groupCard(group: ResultGroup, listedBytes?: bigint, projectReview?: {status: string; details: HTMLElement}): HTMLElement {
  const location = group.location ? group.location.replace(/\\/g, "/").split("/").slice(-2).join("/") + " · " : "";
  const context = group.kind === "ai" ? storageCopy.locations(group.items.length) : `${location}${group.tools.join(" · ")} · ${formatCount(group.items.length)} locations`;
  const modules = group.nodeModules;
  const size = projectReview
    ? modules ? sizeLabel(modules.logicalBytes, modules.sizeComplete) : projectCopy.measureAgain
    : sizeLabel(group.logicalBytes, group.sizeComplete);
  const card = expandable(group.title, projectReview?.status ?? context, size, () => {
    const body = node("div", "", "group-content");
    if (group.location) body.append(node("p", group.location, "report-path"));
    if (projectReview) body.append(projectReview.details, node("p", [group.tools.join(", "), `Recognized outputs and dependencies · ${sizeLabel(group.logicalBytes, group.sizeComplete)}`].filter(Boolean).join(" · "), "hint"));
    body.append(paged(group.items, findingRow, 20)); return body;
  }, projectReview ? [] : group.location ? [group.location] : group.items.map((item) => item.path), group.kind === "ai" ? group.title : undefined);
  if (projectReview) {
    card.classList.add("result-card");
    card.dataset.projectRow="measured:"+group.location;
    card.querySelector(".group-right .group-subtitle")!.textContent = "node_modules";
    attachReveal(card, [group.location]);
  }
  card.title = group.location || group.title;
  if (group.kind === "ai") {
    card.classList.add("ai-result");
    if (listedBytes && listedBytes > 0n) {
      const share = Number(BigInt(group.logicalBytes) * 1000n / listedBytes) / 10;
      const meter = document.createElement("meter"); meter.min = 0; meter.max = 100; meter.value = share;
      meter.setAttribute("aria-label", `${group.title}: share of listed AI data: ${share}%`);
      const usage = node("div", "", "tool-usage"); usage.append(meter); card.append(usage);
    }
  }
  card.querySelector(".group-row")?.prepend(group.kind === "ai" && toolId(group.title) ? toolLogo(toolId(group.title)!) : icon(group.kind === "ai" ? "ai" : group.kind === "project" ? "project" : "shield", "ui-icon group-icon"));
  return card;
}
function section(title: string, count: number, action?: () => void, unit = "groups"): HTMLElement {
  const header = node("div", "", "section-header");
  header.append(node("h3", title), node("span", `${formatCount(count)} ${unit}`, "section-count"));
  if (action) {
    const button = document.createElement("button"); button.type = "button"; button.className = "text-button";
    button.textContent = "View all"; button.addEventListener("click", action); header.append(button);
  }
  return header;
}
const empty = (text: string): HTMLElement => node("div", text, "empty-note");

let reviewMonths = 5;
let onlyReview = false;
try {
  const saved = Number(localStorage.getItem("roomit-project-review-months"));
  if (Number.isSafeInteger(saved) && saved > 0) reviewMonths = saved;
} catch { /* Preferences are optional in restricted storage. */ }

function projectResults(report: InspectionReport, groups: ResultGroup[], workspaces: Workspace[], query: string): HTMLElement {
  const panel = node("section", "", "project-review");
  const heading = section(projectCopy.scanned, groups.length);
  const controls = node("div", "", "project-review-controls");
  const months = document.createElement("input");
  months.type = "number"; months.min = "1"; months.step = "1"; months.required = true; months.value = String(reviewMonths);
  const label = node("label", projectCopy.months); label.append(months);
  const filter = document.createElement("input");
  filter.type = "checkbox"; filter.checked = onlyReview;
  const toggle = node("label"); toggle.append(filter, projectCopy.onlyReview);
  controls.append(label, toggle);
  const scanDate = report.scannedAtMs ? new Date(report.scannedAtMs).toLocaleDateString("en", {dateStyle:"medium"}) : "";
  const list = node("div");
  const help = document.createElement("details"); help.className = "project-help";
  help.append(node("summary", projectCopy.activityHelp), node("p", projectCopy.summary));
  panel.append(heading);
  if (scanDate) panel.append(node("p", projectCopy.atScan(scanDate), "hint"));
  panel.append(controls, list, help);
  const projects = new Map(report.projects.map(project => [pathKey(project.path), project]));
  const workspaceByPath = new Map(workspaces.map(workspace => [pathKey(workspace.path), workspace]));
  function draw(): void {
    const cutoff = reviewCutoff(report.status === "completed" ? report.scannedAtMs : undefined, reviewMonths);
    const rows = groups.map(group => {
      const key = pathKey(group.location);
      const git = report.projectGit?.[group.location];
      return {group, git, review: projectReview(projects.get(key), git, workspaceByPath.get(key), cutoff)};
    }).filter(({review}) => !onlyReview || review.state === "review");
    const count = heading.querySelector(".section-count")!;
    count.textContent = `${formatCount(rows.length)} ${rows.length === 1 ? "project" : "projects"}`;
    list.replaceChildren(rows.length ? paged(rows, ({group, git, review}) => {
      const reason = review.state === "review" ? projectCopy.age(reviewMonths) : projectCopy.status[review.state];
      const info = node("div", "", "project-history");
      if (review.latest) {
        const date = new Date(review.latest.time * 1000).toLocaleDateString("en", {dateStyle:"medium"});
        info.append(node("p", `${projectCopy.signal[review.latest.kind]} · ${date}`, "hint"));
      }
      if (review.state === "unknown" && (!review.latest || !projects.get(pathKey(group.location))?.fileActivityComplete)) {
        info.append(node("p", projectCopy.rescan, "hint"));
      }
      info.append(projectActivity(git));
      const card = groupCard(group, undefined, {status:reason, details:info});
      if (review.state === "review") card.classList.add("review-candidate");
      const reveal = card.querySelector(".reveal-actions");
      if (projects.get(pathKey(group.location))?.ecosystems.includes("Node.js")) {
        reveal?.append(dependencyButton(group.location));
      }
      return card;
    }) : empty(onlyReview ? projectCopy.noCandidates : query ? "No projects match your search." : "No software projects were found in this scan."));
  }
  months.oninput = () => {
    if (!months.validity.valid || !Number.isSafeInteger(months.valueAsNumber)) return;
    reviewMonths = months.valueAsNumber;
    try { localStorage.setItem("roomit-project-review-months", String(reviewMonths)); } catch { /* Keep the session preference. */ }
    draw();
  };
  months.onblur = () => { months.value = String(reviewMonths); };
  filter.onchange = () => { onlyReview = filter.checked; draw(); };
  draw();
  return panel;
}

function scanCoverage(report: InspectionReport, query:string): HTMLElement {
  const {stats,roots}=report;
  const layout=node("div","","scan-coverage");
  const summary=node("section","","panel coverage-summary");
  const state=report.status==="completed"?(report.totalSizeComplete?"Completed":"Partial sizes"):report.status==="cancelled"?"Cancelled":"Limited";
  const head=node("div","","panel-heading");
  head.append(node("h3",coverageCopy.measured),node("span",state,state==="Completed"?"scan-chip":"scan-chip attention"));
  const scope=node("p",pathName(report.root),"hint");scope.title=report.root;
  summary.append(head,node("strong",sizeLabel(stats.totalLogicalBytes,report.totalSizeComplete&&report.status==="completed"),"coverage-size"),scope);
  const counts=node("div","","coverage-counts");
  for(const [label,count,symbol] of [[coverageCopy.files,stats.filesScanned,"file"],[coverageCopy.folders,stats.directoriesScanned,"folder"]] as const){
    const item=node("div");item.append(icon(symbol),node("strong",formatCount(count)),node("span",label));counts.append(item);
  }
  summary.append(counts);
  const notes = scanNotes(report, query);
  const issues=node("section","","panel scan-diagnostics");
  issues.append(node("h3",coverageCopy.title), node("p",notes.summary));
  const counters=node("div","","diagnostic-counts");
  for (const {label,explanation,count} of notes.reasons) {
    const row = document.createElement("details");
    const reason = node("summary",label);
    reason.append(node("strong",formatCount(count)));
    row.append(reason,node("p",explanation,"hint"));
    counters.append(row);
  }
  if (notes.reasons.length) issues.append(counters);
  if (notes.logCount) {
    const log = document.createElement("details");
    log.className = "coverage-log";
    log.append(node("summary",coverageCopy.log(formatCount(notes.logCount))));
    if (query.trim()) {
      log.open = true;
      log.append(node("p",coverageCopy.filtered(formatCount(notes.messages.length),formatCount(report.warnings.length)),"hint"));
    }
    for (const message of notes.messages) log.append(node("p",message,"report-path"));
    if (report.warningsOmitted) log.append(node("p",coverageCopy.omitted(formatCount(report.warningsOmitted)),"hint"));
    issues.append(log);
  }
  layout.append(summary,issues);
  const locations=node("section","","panel coverage-locations");
  locations.append(node("h3",`Scanned locations (${formatCount(roots.length)})`));
  const measured=(root:InspectionReport["roots"][number])=>root.status==="completed"||root.status==="limited"||root.status==="cancelled";
  const total=roots.reduce((sum,r)=>measured(r)?sum+BigInt(r.logicalBytes):sum,0n);
  if(total>0n)locations.append(node("p","Share of measured bytes by location","hint"));
  const labels={completed:"Completed",limited:"Limited",cancelled:"Cancelled",failed:"Inaccessible",notScanned:"Not scanned",excluded:"Excluded"};
  const rootRow=(root:InspectionReport["roots"][number])=>{
    const row=document.createElement("details");row.className="coverage-root";
    const heading=node("summary"),line=node("span","","coverage-line");
    const rootLabel = root.status === "completed" && !root.sizeComplete ? "Partial sizes" : labels[root.status];
    const name=[report.aiRootOwners?.[root.path],pathName(root.path)].filter(Boolean).join(" · ");
    line.append(icon("folder"),node("strong",name,"coverage-path"),node("span",rootLabel,"scan-chip"+(root.status==="excluded"||root.status==="completed"&&root.sizeComplete?"":" attention")));
    row.open=Boolean(query.trim())&&!name.toLowerCase().includes(query.trim().toLowerCase());
    heading.append(line);heading.title=root.path;row.append(heading,node("p",root.path,"report-path"));
    if(measured(root)){
      const size=sizeLabel(root.logicalBytes,root.sizeComplete&&root.status==="completed");
      line.append(node("strong",size,"coverage-bytes"));
      if(total>0n){
        const bar=document.createElement("progress");bar.max=1;bar.value=Number(BigInt(root.logicalBytes))/Number(total);
        bar.setAttribute("aria-label",`${root.path} share of measured bytes`);heading.append(bar);
      }
    }
    if(root.error)row.append(node("p",root.error,"warning"));
    attachReveal(row,[root.path]);return row;
  };
  const matching=roots.filter(root=>root.path.toLowerCase().includes(query.trim().toLowerCase()));
  locations.append(matching.length?paged(matching,rootRow):empty(query?"No matching location.":"No location details in this report."));layout.append(locations);
  const method = document.createElement("details");
  method.className = "panel coverage-notes";
  method.append(node("summary",coverageCopy.method),node("p",coverageCopy.sizes,"hint"),node("p",coverageCopy.summaries,"hint"));
  layout.append(method);return layout;
}

function growthPanel(report:InspectionReport):HTMLElement {
  const panel=node("section","","panel growth-panel");
  panel.append(node("h3",storageCopy.changesHeading));
  const growth=report.growth;
  if(!growth){panel.append(node("p","Rescan to start tracking size changes.","hint"));return panel;}
  if(growth.previousMs) panel.append(node("p",storageCopy.compared(new Date(growth.previousMs).toLocaleString()),"hint"));
  if(growth.netBytes != null) {
    const net = BigInt(growth.netBytes);
    const sign = net > 0n ? "+" : net < 0n ? "−" : "";
    panel.append(node("p",storageCopy.netChange(sign + formatBytes(String(net < 0n ? -net : net)))));
  }
  if(growth.note)panel.append(node("p",growth.note,"hint"));
  if(growth.changes.length)panel.append(paged(growth.changes, change=>{
    const row=node("div","","member-row");
    const difference=BigInt(change.delta);
    row.append(node("strong",`${difference>0n?"+":"−"}${formatBytes(String(difference<0n?-difference:difference))} · ${change.label}`),
      node("p",change.location,"report-path"));
    return row;
  },10));
  else if(growth.previousMs)panel.append(node("p","No size changes among comparable items.","hint"));
  return panel;
}

export function renderResults(report: InspectionReport, grouped: GroupedReport, view: ResultView, query: string,
  navigate: (view: ResultView) => void, minimumBytes = 0n, sort: GroupSort = "size", workspaces:Workspace[]=[], initialTool?: string): HTMLElement {
  const container = node("div", "", "report-view");
  const aiBytes = grouped.ai.reduce((sum, group) => sum + BigInt(group.logicalBytes), 0n);
  if (view === "ai") {
    const scoped = report.scope === "ai" && Boolean(report.aiToolId);
    const overview = node("div", "", "ai-map-overview");
    overview.append(storageSummary(grouped, report, undefined, true));
    container.append(overview);
    if (report.scope==="ai") container.append(spikePanel(report));
    if (grouped.ai.length) {
      const visible = sortGroups(filterGroups(grouped.ai, query), sort);
      const locations = node("section", "", "panel map-locations");
      const map = renderStorageMap(visible, locations, report.sizeIndexId, initialTool);
      if (visible.length && visible.length < grouped.ai.length) {
        map.querySelector(".hint")?.prepend(storageCopy.filteredTools(visible.length, grouped.ai.length) + " ");
      }
      if (scoped && aiBytes !== BigInt(report.stats.totalLogicalBytes)) {
        map.prepend(node("p", storageCopy.mapCoverage+" · "+formatBytes(String(aiBytes)), "hint"));
      }
      overview.append(map);
      container.append(locations);
    }
  }
  if (view === "ai") container.append(storageReview(report,()=>navigate("details")),modelInventory(report, false));
  const sessions = report.growth?.sessions;
  if (sessions && (sessions.incomplete || sessions.opencodeUnavailable || sessions.groups.length) && (view==="ai" || view==="projects")) {
    container.append(sessionPanel(sessions, query, view==="projects",report.sizeIndexId));
  }
  if(view==="overview"){
    const panel=node("section","","panel overview-profile");
    const total=node("div","","overview-total");
    const complete=report.totalSizeComplete&&report.status==="completed";
    total.append(node("h3",coverageCopy.measured),node("strong",sizeLabel(report.stats.totalLogicalBytes,complete),"coverage-size"),
      node("p",`${coverageCopy.files} · ${formatCount(report.stats.filesScanned)}`,"hint"));
    if(report.stats.recognizedLogicalBytes!==report.stats.totalLogicalBytes)total.append(node("p",`${coverageCopy.recognized} · ${sizeLabel(report.stats.recognizedLogicalBytes,complete)}`,"hint"));
    const chart=node("div","","storage-profile");chart.append(node("h3",coverageCopy.categories));
    const labels=coverageCopy.category;
    const ranked=[[labels.ai,grouped.ai],[labels.projects,grouped.projects],[labels.protected,grouped.protected]] as const;
    const measured=BigInt(report.stats.totalLogicalBytes);
    const rows:{name:string;bytes:bigint}[]=ranked.map(([name,items])=>({name,bytes:items.reduce((sum,g)=>sum+BigInt(g.logicalBytes),0n)}));
    const identified=rows.reduce((sum,r)=>sum+r.bytes,0n);
    if(measured>identified)rows.push({name:labels.other,bytes:measured-identified});
    rows.sort((a,b)=>a.bytes>b.bytes?-1:a.bytes<b.bytes?1:0);
    if(!measured)chart.append(node("p",coverageCopy.noBytes,"hint"));
    for(const row of rows.filter(row=>row.bytes>0n)){
      const line=node("div","","profile-row");line.append(node("span",row.name),node("strong",formatBytes(String(row.bytes))));
      const bar=node("div","","size-track"), fill=node("span");
      fill.style.width=String(measured?Number(row.bytes*1000n/measured)/10:0)+"%";bar.append(fill);line.append(bar);chart.append(line);
    }
    panel.append(total,chart);container.append(panel,storageReview(report,()=>navigate("details")));
  }
  const groupSummaryTruncated = report.resultsTruncated && view !== "largest";
  if (groupSummaryTruncated || (view !== "details" && (!report.totalSizeComplete || report.status !== "completed"))) {
    const notice = node("div", "", "result-notice");
    notice.append(node("span", groupSummaryTruncated ? "Group summaries are limited. All measured files and folders are available in Large items." : coverageCopy.partialNotice));
    const details = document.createElement("button"); details.type = "button"; details.className = "text-button"; details.textContent = "View details";
    details.addEventListener("click", () => navigate("details")); if(view!=="details")notice.append(details); container.append(notice);
  }
  const projects = sortGroups(filterGroups(grouped.projects, query), sort, view === "projects");
  const protectedGroups = filterGroups(grouped.protected, query);
  if (view === "projects" && (grouped.projects.length || !sessions?.groups.length)) {
    container.append(projectResults(report, projects, workspaces, query));
  }
  if (view === "overview") {
    container.append(modelInventory(report, true));
    if(projects.length){
      container.append(section("Software projects", projects.length, projects.length > 6 ? () => navigate("projects") : undefined),
        paged(projects.slice(0, 6), group => groupCard(group)));
    }
    const ai = sortGroups(filterGroups(grouped.ai, query), sort);
    if(ai.length)container.append(section("AI tools", ai.length,undefined,ai.length===1?"tool":"tools"),paged(ai, group => groupCard(group, aiBytes)));
    if(!ai.length&&!projects.length&&!protectedGroups.length)container.append(empty(query?coverageCopy.noMatches:coverageCopy.noGroups));
    const reviews=document.createElement("details");reviews.className="additional-details overview-reviews";
    const heading=node("summary",coverageCopy.changesAndModels);
    const counts=[];
    if(report.growth?.previousMs)counts.push(coverageCopy.changeCount(formatCount(report.growth.changes.length)));
    if(report.modelGroups)counts.push(coverageCopy.modelCount(formatCount(report.modelGroups.length)));
    if(counts.length)heading.append(node("small",counts.join(" · "),"hint"));
    reviews.append(heading,growthPanel(report),modelPanel(report));container.append(reviews);
  }
  if (view === "ai") {
    const diagnostics = node("div", "", "ai-report-details");
    if (report.growth?.changes.length || report.growth?.note) {
      const changes = document.createElement("details");
      changes.className = "additional-details";
      changes.append(node("summary", storageCopy.scanChanges + (report.growth.changes.length ? ` · ${formatCount(report.growth.changes.length)}` : "")), growthPanel(report));
      diagnostics.append(changes);
    }
    if (report.modelGroups?.length || report.skippedModels) diagnostics.append(modelPanel(report));
    container.append(diagnostics);
  }
  if (view === "overview" && protectedGroups.length) {
    const details = document.createElement("details"); details.className = "additional-details";
    details.append(node("summary", `Other protected data · ${formatCount(protectedGroups.length)} groups`));
    let built = false;
    details.addEventListener("toggle", () => { if (details.open && !built) { details.append(paged(protectedGroups, group => groupCard(group))); built = true; } });
    container.append(details);
  }
  if (view === "largest") container.append(renderSizeBrowser(report.sizeIndexId, minimumBytes, query,locationLookup(report,grouped,workspaces)));
  if (view === "details") {
    container.append(scanCoverage(report,query));
    if (protectedGroups.length) container.append(section("Protected data", protectedGroups.length), paged(protectedGroups, group => groupCard(group)));
  }
  return container;
}
