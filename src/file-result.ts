import { showSizes } from "./space-label";
import type { SizedEntry } from "./report";
import { pathName } from "./groups";
import { icon } from "./icons";
import { revealActions } from "./reveal";
import "./file-result.css";

export function fileResult(path: string, kind: "file" | "folder", size: string | SizedEntry, context: string) {
  const row = document.createElement("details");
  row.className = "result-card file-result";
  row.dataset.revealOwner = "";
  const summary = document.createElement("summary");
  const name = document.createElement("strong");
  name.textContent = pathName(path);
  const amount = document.createElement("span");
  amount.className = "file-result-size";
  if(typeof size==="string")amount.textContent=size;
  else showSizes(amount,size.logicalBytes,size.allocatedBytes,size.sizeComplete);
  summary.append(icon(kind), name, amount);
  if (context) {
    const note = document.createElement("small");
    note.textContent = context;
    summary.append(note);
  }
  const location = document.createElement("p");
  location.className = "report-path";
  location.textContent = path;
  row.append(summary, location, revealActions([path]));
  return {row, summary};
}
