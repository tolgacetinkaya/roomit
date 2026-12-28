import { coverageCopy as copy } from "./locales/en-coverage.ts";
import { formatBytes } from "./report.ts";

export function measuredSize(bytes:string|null|undefined,complete:boolean):string {
  if(bytes==null)return copy.unavailable;
  const value=formatBytes(bytes);
  return complete ? value : copy.lowerBound(value);
}

export function diskLabel(bytes:string|null|undefined,complete:boolean):string {
  return bytes==null ? copy.diskUnavailable : copy.onDisk(measuredSize(bytes,complete));
}

// Keep the logical ranking visible beside the separate disk measurement.
export function showSizes(target:Element,logical:string,allocated:string|null|undefined,complete:boolean) {
  const disk=document.createElement("small");
  disk.textContent=diskLabel(allocated,complete);
  target.classList.add("space-label");
  target.replaceChildren(copy.logical(measuredSize(logical,complete)),disk);
}
