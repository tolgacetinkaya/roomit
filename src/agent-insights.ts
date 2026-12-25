import {invoke, isTauri} from "@tauri-apps/api/core";
import {activityPeriods, estimateCost} from "./agent-history";
import type {ActivityHistory, AgentSample, TokenCounts} from "./agent-history";
import {agentCopy as copy} from "./locales/en-agent-insights";
import {formatMemory} from "./workspace-model";
import {toolLogo} from "./tool-logos";
import catalog from "./ai-catalog.json";
import "./agent-insights.css";

interface TokenSummary {files:number; skipped:number; partial:boolean; usage:TokenCounts}
interface TokenReport {scannedAtMs:number; codex:TokenSummary; claude:TokenSummary}
const tools = new Map(catalog.map(tool => [tool.id, tool.name]));
const count = (n:number) => n.toLocaleString("en-US");
const time = (at:number) => new Date(at).toLocaleTimeString("en-US");
function node<K extends keyof HTMLElementTagNameMap>(tag:K, text="", cls="") {
  const el = document.createElement(tag);
  el.textContent = text;
  el.className = cls;
  return el;
}
function button(label:string) {
  const el = node("button",label,"secondary");
  el.type = "button";
  return el;
}

function costPanel(id:string, data:TokenSummary) {
  const block = node("section","","token-tool");
  const name = node("strong",tools.get(id) ?? id);
  const total = Object.values(data.usage).reduce((sum,n)=>sum+n, 0);
  name.prepend(toolLogo(id,18));
  block.append(name, node("span",count(total)+" "+copy.token+" · "+copy.sessionCount(data.files)));
  const prices = node("details");
  prices.append(node("summary",copy.prices),node("p",copy.pricing,"hint"));
  const result = node("output");
  const rates: Partial<Record<keyof TokenCounts, number>> = {};
  const update = () => {
    const cost = estimateCost(data.usage,rates);
    result.textContent = cost === null ? copy.unavailable : copy.estimated+" · "+
      cost.toLocaleString("en-US",{style:"currency",currency:"USD",maximumFractionDigits:6});
  };
  const stats = node("div","","token-counters");
  for (const key of Object.keys(copy.counts) as (keyof TokenCounts)[]) {
    const amount = data.usage[key];
    if (!amount) continue;
    stats.append(node("span",copy.counts[key]+" · "+count(amount)));
    const label = node("label",copy.counts[key]);
    const price = node("input");
    price.type = "number";
    price.min = "0";
    price.step = "any";
    price.inputMode = "decimal";
    price.oninput = () => {rates[key] = price.valueAsNumber; update();};
    label.append(price);
    prices.append(label);
  }
  update();
  prices.append(result);
  block.append(stats);
  if (total) block.append(prices);
  return block;
}

function tokenPanel() {
  const section = node("details");
  const scan = button(copy.scan);
  const status = node("p","","hint");
  status.setAttribute("role","status");
  const results = node("div","","token-results");
  scan.disabled = !isTauri();
  scan.onclick = async () => {
    scan.disabled = true;
    status.textContent = copy.loading;
    results.replaceChildren();
    try {
      const data = await invoke<TokenReport>("token_usage");
      const messages = [copy.indexed+" · "+new Date(data.scannedAtMs).toLocaleString("en-US")];
      if (data.codex.files) results.append(costPanel("codex",data.codex));
      if (data.claude.files) results.append(costPanel("claude-code",data.claude));
      if (!results.childElementCount) messages.push(copy.none);
      if ([data.codex,data.claude].some(item=>item.partial||item.skipped)) messages.push(copy.skipped);
      status.textContent = messages.join(" · ");
    } catch(error) { status.textContent = String(error); }
    finally {scan.disabled = false;}
  };
  section.append(node("summary",copy.logs),node("p",copy.consent,"hint"),node("p",copy.limits,"hint"),scan,status,results);
  return section;
}

export function installAgentInsights() {
  const panel = node("section","","panel agent-insights");
  const activity = node("details");
  const title = node("summary",copy.timeline);
  const rows = node("div");
  const more = button(copy.earlier);
  let history: ActivityHistory = {at:0,periods:[]};
  let visible = 8;
  function render() {
    if (!activity.open || !panel.isConnected) return;
    rows.replaceChildren();
    if (!history.periods.length) rows.append(node("p",copy.empty,"hint"));
    for (const item of history.periods.slice(0,visible)) {
      const row = node("div","","agent-period");
      const name = node("strong",tools.get(item.tool) ?? item.tool);
      name.prepend(toolLogo(item.tool,18));
      const range = node("span",time(item.first)+" – "+time(item.last));
      range.title = new Date(item.first).toLocaleString("en-US")+" – "+new Date(item.last).toLocaleString("en-US");
      const cpu = item.peakCpu === null ? copy.missing : item.peakCpu.toFixed(1)+"%";
      row.append(name,range,node("span",copy.peak+" "+copy.cpu+" "+cpu),node("span",copy.peak+" "+copy.ram+" "+formatMemory(String(item.peakRam))));
      rows.append(row);
    }
    more.hidden = visible >= history.periods.length;
  }
  more.onclick = () => {visible += 8; render();};
  more.hidden = true;
  activity.ontoggle = render;
  activity.append(title,node("p",copy.info,"hint"),rows,more);
  panel.append(activity,tokenPanel());
  return {panel, sample(snapshot:AgentSample) {
    history = activityPeriods(history,snapshot);
    title.textContent = copy.timeline+" · "+copy.title(history.periods.length);
    render();
  }};
}
