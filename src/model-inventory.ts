import {invoke, isTauri} from "@tauri-apps/api/core";
import {pathName} from "./groups";
import {inventoryCopy as copy} from "./locales/en-model-inventory";
import {modelOwners} from "./model-owners";
import {formatBytes, formatCount, type InspectionReport} from "./report";
import {revealActions} from "./reveal";
import "./model-inventory.css";

interface ModelFile {
  path: string;
  app: string | null;
  format: string;
  bytes: string;
}
interface InventoryPage {
  files: ModelFile[];
  bytes: string;
  count: number;
  matchedCount: number;
  matchedBytes: string;
  pageSize: number;
}

function node<T extends keyof HTMLElementTagNameMap>(tag:T, text="", className="") {
  const el = document.createElement(tag);
  el.className = className;
  el.textContent = text;
  return el;
}

function fileRow(file:ModelFile) {
  const row = node("div", "", "model-file");
  row.tabIndex = 0;
  row.dataset.revealOwner = "";
  const details = node("details");
  const name = node("summary", pathName(file.path));
  name.append(node("small", `${file.format} · ${file.app || copy.unknown}`, "hint"));
  details.append(name, node("p", file.path, "report-path"));
  row.append(details, node("strong", formatBytes(file.bytes)), revealActions([file.path]));
  return row;
}

export function modelInventory(report:InspectionReport, hideEmpty:boolean) {
  const panel = node("section", "", "panel model-inventory");
  panel.hidden = true;
  if (!isTauri() || !report.sizeIndexId) return panel;
  const heading = node("div", "", "panel-heading");
  const total = node("strong");
  heading.append(node("h3", copy.title), total);
  const tools = node("div", "", "model-controls");
  const search = node("input");
  search.type = "search";
  search.placeholder = copy.search;
  search.setAttribute("aria-label", copy.search);
  const previous = node("button", copy.previous, "secondary");
  const next = node("button", copy.next, "secondary");
  previous.type = next.type = "button";
  const status = node("span", "", "hint");
  status.setAttribute("role", "status");
  tools.append(search, status, previous, next);
  const info = node("p", copy.explanation, "hint");
  const list = node("div");
  panel.append(heading, info, tools, list);
  const owners = modelOwners(report);
  let version = 0;
  let timer: number | undefined;

  async function load(offset:number) {
    const request = ++version;
    const query = search.value.trim();
    previous.disabled = next.disabled = true;
    status.textContent = copy.loading;
    try {
      const page = await invoke<InventoryPage>("model_inventory", {indexId:report.sizeIndexId, query, offset, owners});
      if (version !== request || (!page.count && hideEmpty)) return;
      panel.hidden = false;
      total.textContent = copy.files(formatCount(page.count), formatBytes(page.bytes));
      if (!report.totalSizeComplete || report.status !== "completed" || report.skippedModels) {
        total.textContent += " · " + copy.partial;
      }
      tools.hidden = !page.count;
      info.textContent = page.count ? copy.explanation : copy.empty;
      list.replaceChildren(...page.files.map(fileRow));
      const end = offset + page.files.length;
      status.textContent = page.matchedCount
        ? copy.range(formatCount(offset + 1), formatCount(end), formatCount(page.matchedCount))
          + (query ? " · " + formatBytes(page.matchedBytes) : "")
        : copy.noMatches;
      previous.hidden = next.hidden = page.matchedCount <= page.pageSize;
      previous.disabled = offset === 0;
      next.disabled = end >= page.matchedCount;
      previous.onclick = () => void load(Math.max(0, offset - page.pageSize));
      next.onclick = () => void load(end);
    } catch {
      if (version !== request) return;
      panel.hidden = false;
      list.replaceChildren();
      total.textContent = "";
      tools.hidden = true;
      info.textContent = copy.unavailable;
    }
  }
  search.oninput = () => {
    ++version;
    previous.disabled = next.disabled = true;
    status.textContent = copy.loading;
    window.clearTimeout(timer);
    timer = window.setTimeout(() => { if (panel.isConnected) void load(0); }, 220);
  };
  void load(0);
  return panel;
}
