import {macTelemetry,telemetryCopy} from "./en-telemetry.ts";

export const historyCopy = {
  tab:"History",
  title:"AI resource history",
  tools:"AI tool",
  all:"All AI tools",
  period:"History range",
  range:{hour:"1 hour",day:"24 hours",week:"7 days"},
  step:{hour:"By minute",day:"By hour",week:"By day"},
  metric:{cpu:"CPU",ram:"RAM",gpu:macTelemetry?"GPU estimate":"GPU",download:"Download",upload:"Upload"},
  unavailable:"Unavailable",
  average:"Average",
  peak:"Peak",
  choose:"Inspect an interval",
  whole:"Full range",
  partial:(count:number,total:number)=>count<total?"Partial · "+count+"/"+total:"Partial",
  loading:"Reading local history…",
  failed:"Could not read resource history. Live monitoring is still available.",
  retry:"Retry",
  empty:"No samples in this range. History starts when Roomit observes activity.",
  explain:"How measurements work",
  method:"Roomit keeps eight days of local minute summaries. It records only while the live sampler runs. The current interval is still in progress. Averages use measured samples only.",
  coverage:"CPU uses device capacity. RAM sums resident memory and can include shared pages. "+
    (macTelemetry?"GPU · "+telemetryCopy.macGpu:"GPU tracks measured AI activity.")+
    " "+telemetryCopy.tcpHint,
  partialNote:"Partial readings cover only some processes, counters or samples. The fraction shows how many samples had a reading.",
  legend:"Select a bar to inspect an interval. Solid bars show averages, lighter tips show peaks. Gaps mean no reading.",
  readings:(n:number)=>n.toLocaleString("en-US")+(n===1?" sample":" samples"),
  observed:(count:number,total:number)=>count.toLocaleString("en-US")+" of "+total.toLocaleString("en-US")+" samples",
};
