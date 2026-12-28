import { icon, type IconName } from "./icons";
import { coverageCopy as copy } from "./locales/en-coverage";
import { storageCopy } from "./locales/en-storage";
import { measuredSize } from "./space-label";
import { formatCount, type InspectionReport } from "./report";
import { scanNotes, scanState } from "./scan-notes";
import type { scanReadout } from "./scan-readout";
import { durationText, snapshotDate } from "./snapshot";

function node<T extends keyof HTMLElementTagNameMap>(tag:T, text="", cls="") {
  const el=document.createElement(tag);
  el.className=cls;
  el.textContent=text;
  return el;
}

function chip(symbol:IconName, text:string, attention=false) {
  const result=node("span","","scan-chip"+(attention?" attention":""));
  result.append(icon(symbol),text);
  return result;
}

export function scanSnapshot(report:InspectionReport, model:ReturnType<typeof scanReadout>, mode:"ai"|"details", query="") {
  const details=mode==="details";
  const bytes=details ? report.stats.totalLogicalBytes : String(model.total);
  const state=scanState(report);
  const partial=state!=="completed" || Boolean(model.missing) || !details && !model.complete;
  const section=node("section","","scan-snapshot");
  const cards=node("dl","","scan-cards");
  function metric(symbol:IconName, key:string, value:string) {
    const cell=node("div"),label=node("dt");
    label.append(icon(symbol),key);
    cell.append(label,node("dd",value));
    cards.append(cell);
  }
  const allocation=details ? report.stats.totalAllocatedBytes ?? report.stats.knownAllocatedBytes : model.allocatedBytes;
  const missingAllocation=report.stats.allocationUnavailable ?? 0;
  metric("disk",details?copy.allocated:copy.aiAllocated,
    model.missing ? copy.unavailable : measuredSize(allocation,!partial && !missingAllocation));
  metric("file",details?copy.measured:copy.aiSize,model.missing ? copy.unavailable : measuredSize(bytes,!partial));
  metric("ai",copy.toolCount,model.missing ? copy.unknown : formatCount(model.toolCount));
  metric("clock",copy.duration,durationText(report.scanDurationMs)||copy.unknown);
  metric(report.scope==="ai"?"ai":report.scope==="recursive"?"folder":report.scope,copy.scope,model.scope);
  section.append(cards);

  const notes=scanNotes(report,query);
  const info=node("div","","scan-facts");
  const when=node("time",snapshotDate(report.scannedAtMs));
  const status=state==="completed" && partial ? "partial" : state;
  const incomplete=partial || missingAllocation>0;
  info.append(chip(incomplete?"warning":"check",status==="completed" && missingAllocation ? copy.logicalComplete : copy.state[status],incomplete),when);
  if(missingAllocation)info.append(chip("warning",copy.missingBlocks(formatCount(missingAllocation)),true));
  if(details) {
    info.append(chip("file",formatCount(report.stats.filesScanned)+" "+copy.files.toLowerCase()),
      chip("folder",formatCount(report.stats.directoriesScanned)+" "+copy.folders.toLowerCase()));
  }
  section.append(info);
  const explain=node("details","","scan-issues");
  const disclosure=node("summary");
  for (const reason of notes.reasons) {
    const symbol=reason.key==="skippedLinks"?"link":reason.key==="errors"?"warning":"folder";
    disclosure.append(chip(symbol,reason.label+" · "+formatCount(reason.count),reason.key==="errors"));
    const line=node("p");
    line.append(node("strong",reason.label+" · "),reason.explanation);
    explain.append(line);
    if(reason.key==="errors") {
      const list=node("ul","","scan-error-counts");
      for(const category of notes.categories) {
        list.append(node("li",category.label+" · "+formatCount(category.count)));
      }
      explain.append(list);
    }
  }
  if(report.stats.errors===0 && partial)disclosure.append(chip("check",copy.noErrors));
  if(report.resultsTruncated)explain.append(node("p",copy.groupLimit));
  if(disclosure.childElementCount || report.resultsTruncated || partial) {
    if(!notes.reasons.length)disclosure.prepend(copy.title+" ");
    explain.prepend(disclosure,node("p",notes.summary));
    info.append(explain);
  }
  const method=node("details","","scan-method");
  method.append(node("summary",copy.method),node("p",copy.sizes),node("p",copy.logicalBasis));
  if(missingAllocation)method.append(node("p",copy.allocationMissing(formatCount(missingAllocation))));
  else if(!model.missing && report.stats.totalAllocatedBytes==null && allocation==null)method.append(node("p",copy.allocationLegacy));
  if(details)method.append(node("p",copy.summaries));
  info.append(method);
  if(details && notes.logCount) {
    const log=node("details","","coverage-log");
    log.append(node("summary",copy.log(formatCount(notes.logCount))));
    if(query.trim()){
      log.open=true;
      log.append(node("p",copy.filtered(formatCount(notes.messages.length),formatCount(report.warnings.length)),"hint"));
    }
    for(const message of notes.messages)log.append(node("p",message,"report-path"));
    if(report.warningsOmitted)log.append(node("p",copy.omitted(formatCount(report.warningsOmitted)),"hint"));
    section.append(log);
  }
  if(model.missing || !details && !model.toolCount){
    section.append(node("p",model.missing ?? (report.aiToolId?storageCopy.emptySize:storageCopy.empty),"hint"));
  }
  return section;
}
