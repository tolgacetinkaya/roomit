import { pathName } from "./groups";
import { icon } from "./icons";
import { revealActions } from "./reveal";
import "./file-result.css";

export function fileResult(path: string, kind: "file" | "folder", size: string, context: string) {
  const row = document.createElement("details");
  row.className = "result-card file-result";
  row.dataset.revealOwner = "";
  const summary = document.createElement("summary");
  const name = document.createElement("strong");
  name.textContent = pathName(path);
  const amount = document.createElement("span");
  amount.className = "file-result-size";
  amount.textContent = size;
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
