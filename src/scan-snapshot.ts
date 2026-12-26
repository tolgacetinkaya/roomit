import { icon, type IconName } from "./icons";
import { coverageCopy as copy } from "./locales/en-coverage";
import { storageCopy } from "./locales/en-storage";
import { formatBytes, formatCount, type InspectionReport } from "./report";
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
  const measured=formatBytes(bytes);
  metric("disk",details?copy.measured:copy.aiSize,model.missing ? copy.unknown : partial ? copy.lowerBound(measured) : measured);
  metric("ai",copy.toolCount,model.missing ? copy.unknown : formatCount(model.toolCount));
  metric("clock",copy.duration,durationText(report.scanDurationMs)||copy.unknown);
  metric(report.scope==="ai"?"ai":report.scope==="recursive"?"folder":report.scope,copy.scope,model.scope);
  section.append(cards);

  const notes=scanNotes(report,query);
  const info=node("div","","scan-facts");
  const when=node("time",snapshotDate(report.scannedAtMs));
  const status=state==="completed" && partial ? "partial" : state;
  info.append(chip(partial?"warning":"check",copy.state[status],partial),when);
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
  }
  if(report.stats.errors===0 && partial)disclosure.append(chip("check",copy.noErrors));
  if(report.resultsTruncated)explain.append(node("p",copy.groupLimit));
  if(disclosure.childElementCount || report.resultsTruncated || partial) {
    if(!notes.reasons.length)disclosure.prepend(copy.title+" ");
    explain.prepend(disclosure,node("p",notes.summary));
    info.append(explain);
  }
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
