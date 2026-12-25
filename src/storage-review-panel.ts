import {reviewCopy as copy} from "./locales/en-storage-review";
import {deltaText, historyWindow, shareSummary, suggestions} from "./storage-review";
import {formatBytes, formatCount, type InspectionReport} from "./report";
import {revealActions} from "./reveal";
import catalog from "./ai-catalog.json";
import "./storage-review.css";

function node<K extends keyof HTMLElementTagNameMap>(tag:K, value="", css="") {
  const result = document.createElement(tag);
  result.textContent = value;
  result.className = css;
  return result;
}

function button(title:string, run:()=>void) {
  const el = node("button",title,"secondary");
  el.type = "button";
  el.onclick = run;
  return el;
}

function date(at:number) {
  return new Date(at).toLocaleString("en-US",{month:"short",day:"numeric",hour:"numeric",minute:"2-digit"});
}

function trendChart(samples:{atMs:number;value:bigint}[]) {
  const svg = document.createElementNS("http://www.w3.org/2000/svg","svg");
  svg.setAttribute("viewBox","0 0 520 72");
  svg.setAttribute("role","img");
  svg.setAttribute("aria-label",copy.chart);
  const first = samples[0].atMs, duration = samples[samples.length-1].atMs - first || 1;
  const max = samples.reduce((high,item)=>item.value>high?item.value:high,1n);
  const line = document.createElementNS(svg.namespaceURI,"polyline");
  svg.append(line);
  const points = samples.map(sample => {
    const x = 5 + 510 * (sample.atMs-first)/duration;
    const y = 66 - Number(sample.value * 600n / max) / 10;
    const dot = document.createElementNS(svg.namespaceURI,"circle");
    const label = document.createElementNS(svg.namespaceURI,"title");
    label.textContent = date(sample.atMs)+" · "+formatBytes(String(sample.value));
    dot.setAttribute("cx", String(x));
    dot.setAttribute("cy", String(y));
    dot.setAttribute("r", "3");
    dot.append(label);
    svg.append(dot);
    return x+","+y;
  });
  line.setAttribute("points",points.join(" "));
  return svg;
}

function timeline(container:HTMLElement, report:InspectionReport) {
  const points = report.growth?.timeline ?? [];
  if (!points.length) {
    container.append(node("p",copy.empty,"hint"));
    return;
  }
  const toolbar = node("div","","review-options"), range = node("select"), metric = node("select");
  range.setAttribute("aria-label",copy.range);
  metric.setAttribute("aria-label",copy.metric);
  for (const d of [7,30,90]) range.add(new Option(copy.days(d),String(d)));
  range.value = "30";
  metric.add(new Option(copy.total,""));
  for (const tool of catalog) {
    if (points.some(point => point.tools[tool.id]!=null)) metric.add(new Option(tool.name,tool.id));
  }
  metric.hidden = metric.options.length===1;
  toolbar.append(metric,range);
  const content = node("div","","timeline-chart");
  content.setAttribute("aria-live","polite");
  function render() {
    const {samples,delta} = historyWindow(points,report.scannedAtMs ?? points[points.length-1].atMs,Number(range.value),metric.value);
    content.replaceChildren();
    if (!samples.length) {
      content.append(node("p",copy.unavailable,"hint"));
      return;
    }
    const first = samples[0], last = samples[samples.length-1];
    const itemText = (point:typeof first)=>date(point.atMs)+" · "+formatBytes(String(point.value));
    const labels = node("div","","review-options");
    labels.append(node("span",itemText(first)));
    if (delta !== null) {
      labels.append(node("strong",deltaText(delta)),node("span",itemText(last)));
      content.append(trendChart(samples));
    } else labels.append(node("span",copy.single,"hint"));
    content.append(labels);
    const list = node("details");
    list.append(node("summary",copy.samples(formatCount(samples.length))));
    const dates = node("ol");
    for (const sample of samples.slice().reverse()) dates.append(node("li",itemText(sample)));
    list.append(dates);
    content.append(list);
  }
  range.onchange = metric.onchange = render;
  container.append(toolbar,content,node("p",copy.coverage+" "+copy.missing,"hint"));
  render();
}

function share(container:HTMLElement, report:InspectionReport) {
  const text = shareSummary(report);
  const preview = node("textarea"), status = node("span","","hint");
  preview.readOnly = true;
  preview.value = text;
  preview.setAttribute("aria-label",copy.preview);
  preview.rows = text.split("\n").length+1;
  status.setAttribute("role","status");
  const actions = node("div","","review-options");
  actions.append(button(copy.copy,async()=>{
    try {
      await navigator.clipboard.writeText(text);
      status.textContent = copy.copied;
    } catch {
      preview.focus();
      preview.select();
      status.textContent = copy.manual;
    }
  }),button(copy.download,()=>{
    const url = URL.createObjectURL(new Blob([text], {type:"text/plain;charset=utf-8"}));
    const link = node("a");
    link.href = url;
    link.download = "Roomit-storage-report.txt";
    link.click();
    window.setTimeout(()=>URL.revokeObjectURL(url),30000);
  }), status);
  container.append(node("p",copy.privacy,"hint"),preview,actions);
}

export function storageReview(report:InspectionReport, coverage:()=>void) {
  const section = node("section","","panel storage-review");
  const controls = node("div","","review-options");
  const content = node("div");
  content.hidden = true;
  function jump(selector:string) {
    const target = section.closest(".report-view")?.querySelector<HTMLElement>(selector);
    if (!target) return;
    const details = target.closest("details");
    if (details) details.open = true;
    target.tabIndex = -1;
    target.focus({preventScroll:true});
    target.scrollIntoView({block:"start"});
  }
  const recommendations = suggestions(report);
  function advise() {
    if (!recommendations.length) content.append(node("p",copy.noSignals,"hint"));
    for (const item of recommendations) {
      const row = node("div","","review-suggestion");
      row.append(node("span",item.reason));
      switch (item.target) {
        case "details": row.append(button(copy.coverageLink,coverage)); break;
        case "models": row.append(button(copy.copyLink,()=>jump(".model-copies"))); break;
        case "changes": row.append(button(copy.increaseLink,()=>jump(".growth-panel"))); break;
        case "folder": row.append(revealActions([item.path])); break;
      }
      content.append(row);
    }
    content.append(node("p",copy.caution,"hint"));
  }
  const pages = [
    [copy.history,()=>timeline(content,report)],
    [copy.advise+(recommendations.length ? " · "+recommendations.length : ""),advise],
    [copy.preview,()=>share(content,report)],
  ] as const;
  for (const [title,render] of pages) {
    const trigger = button(title,()=>{
      const expanded = trigger.getAttribute("aria-expanded")==="true";
      for (const other of controls.querySelectorAll("button")) other.setAttribute("aria-expanded","false");
      content.replaceChildren();
      content.hidden = expanded;
      if (!expanded) {
        trigger.setAttribute("aria-expanded","true");
        render();
      }
    });
    trigger.setAttribute("aria-expanded","false");
    controls.append(trigger);
  }
  section.append(controls,content);
  return section;
}
