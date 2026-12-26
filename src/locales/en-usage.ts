import {macTelemetry,telemetryCopy} from "./en-telemetry";
import {historyCopy} from "./en-history";

export const usageCopy = {
  tab:"Usage",
  title:"AI usage",
  grouping:"Group by",
  tools:"AI tools",
  projects:"Projects",
  period:"Usage period",
  ranges:{1:"Today",7:"7 days",30:"30 days"},
  scope:"Time observed running, including idle time. Concurrent tools can overlap.",
  measure:"Resource values",
  average:"Average",
  peak:"Peak",
  sort:"Sort by",
  columns:{time:"Running time",...historyCopy.metric,gpu:macTelemetry?"GPU est.":"GPU"},
  unassigned:"Unassigned",
  unknownHint:"No reliable project link. Shared servers and desktop apps can serve multiple projects.",
  last:"Last seen",
  breakdown:"Daily running time",
  missing:"No reading",
  partial:"Partial",
  loading:"Reading local usage…",
  error:"Usage data could not be loaded.",
  retry:"Retry",
  empty:"Keep live monitoring on to start collecting usage. No storage scan is needed.",
  noTools:"No running AI tools were observed in this period.",
  details:"How usage is measured",
  method:"Time counts only between consecutive observations up to six seconds apart. Pauses and gaps are excluded. Averages and peaks use available samples while each tool or project was present. A dash means no reading.",
  ownership:"Roomit links supported CLI processes to the nearest project marker in their working directory. This is evidence of a working folder, not a record of prompts. Unassigned activity stays in the totals.",
  privacy:"Local usage summaries retain tool IDs, short project names, opaque project IDs and measurements for up to 31 days. Full paths and command lines are not stored here.",
  metrics:"CPU uses device capacity. RAM includes resident memory and may count shared pages more than once. Partial values have incomplete coverage.",
  gpu:macTelemetry?telemetryCopy.macGpu:"GPU tracks the busiest observed engine in the group.",
  network:telemetryCopy.tcpHint,
  summary:(running:string,monitored:string)=>running+" with AI tools running · "+monitored+" monitored",
  days:(n:number)=>n===1?"1 day":n+" days",
  duration(ms:number) {
    if(ms<1000) return ms===0?"0s":"<1s";
    const seconds=Math.floor(ms/1000);
    const minutes=Math.floor(seconds/60);
    return minutes>=60?Math.floor(minutes/60)+"h "+minutes%60+"m":
      minutes>0?minutes+"m "+seconds%60+"s":seconds+"s";
  },
};
