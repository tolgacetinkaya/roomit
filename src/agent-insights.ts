import {limitsCopy} from "./locales/en-limits";
import {activityPeriods} from "./agent-history";
import type {ActivityHistory, AgentSample} from "./agent-history";
import {agentCopy as copy} from "./locales/en-agent-insights";
import {formatMemory} from "./workspace-model";
import {toolLogo} from "./tool-logos";
import catalog from "./ai-catalog.json";
import "./agent-insights.css";

const tools = new Map(catalog.map(tool => [tool.id, tool.name]));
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

export function installAgentInsights(openLimits:()=>void) {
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
      row.append(name,range,node("span",copy.peak+" "+copy.cpu+" "+cpu),node("span",copy.peak+" "+copy.ram+" "+(item.peakRam===null?copy.missing:formatMemory(String(item.peakRam)))));
      rows.append(row);
    }
    more.hidden = visible >= history.periods.length;
  }
  more.onclick = () => {visible += 8; render();};
  more.hidden = true;
  activity.ontoggle = render;
  activity.append(title,node("p",copy.info,"hint"),rows,more);
  const link=button(limitsCopy.open); link.onclick=openLimits; panel.append(activity,link);
  return {panel, sample(snapshot:AgentSample) {
    history = activityPeriods(history,snapshot);
    title.textContent = copy.timeline+" · "+copy.title(history.periods.length);
    render();
  }};
}
