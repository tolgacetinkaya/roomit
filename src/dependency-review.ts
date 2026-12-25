import { invoke, isTauri } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import { pathName } from "./groups";
import { dependencyText, groupFindings, type DependencyFinding, type DependencyReport } from "./dependency-text";
import { dependencyCopy as copy } from "./locales/en-dependencies";
import "./dependency-review.css";

function element<K extends keyof HTMLElementTagNameMap>(tag: K, text = "", className = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.textContent = text;
  node.className = className;
  return node;
}

function button(label: string, action: () => void): HTMLButtonElement {
  const node = element("button", label, "secondary");
  node.type = "button";
  node.onclick = action;
  return node;
}

function noticeItem(records: DependencyFinding[]) {
  const first = records[0];
  const item = element("li", "", "dependency-notice");
  item.append(element("strong", first.reason));
  for (const record of records) {
    const metadata = [record.version, record.direct ? copy.direct : copy.indirect];
    if (record.target) metadata.push(copy.target(record.target));
    item.append(element("p", metadata.join(" · "), "hint"));
  }
  const sourceError = element("span", "", "hint");
  sourceError.setAttribute("role", "status");
  const source = button(first.kind === "vulnerability" ? copy.advisoryLink : copy.publisherLink, async () => {
    try {
      await invoke("open_dependency_source", {url: first.source});
      sourceError.textContent = "";
    } catch (error) {
      sourceError.textContent = `${error} · ${first.source}`;
    }
  });
  source.className = "dependency-source";
  source.title = first.source;
  item.append(source, sourceError);
  return item;
}

function packageDisclosure(row: ReturnType<typeof groupFindings>[number]) {
  const details = element("details", "", "dependency-package");
  const summary = element("summary");
  const version = row.versions.size === 1 ? [...row.versions][0] : copy.versions(row.versions.size);
  const statuses: string[] = [];
  if (row.advisories.size) statuses.push(copy.advisories(row.advisories.size));
  if (row.deprecations.size) statuses.push(copy.publisher);
  summary.append(element("strong", row.name), element("span", version, "dependency-version"),
    element("span", statuses.join(" · "), "dependency-status"));
  details.append(summary);
  details.addEventListener("toggle", () => {
    if (!details.open || details.childElementCount > 1) return;
    const list = element("ul", "", "dependency-notices");
    for (const records of row.advisories.values()) list.append(noticeItem(records));
    for (const records of row.deprecations.values()) list.append(noticeItem(records));
    details.append(list);
  });
  return details;
}

function renderReport(project: string, report: DependencyReport): HTMLElement {
  const result = element("div", "", "dependency-result");
  const packages = groupFindings(report.findings);
  const count = packages.length;
  result.append(element("h4", count ? copy.findings(count) : report.checked === 0 ? copy.none : report.partial ? copy.partial : copy.empty));
  result.append(element("p", copy.summary(report.manager, report.checked), "hint"));
  if (report.notes.length) {
    const details = element("details", "", report.partial ? "dependency-coverage partial" : "dependency-coverage");
    const notes = element("ul");
    for (const note of report.notes) notes.append(element("li", note));
    details.append(element("summary", report.partial ? copy.incomplete : copy.coverage), notes);
    result.append(details);
  }
  if (count) {
    const actions = element("div", "", "dependency-actions");
    const feedback = element("p", "", "hint");
    feedback.setAttribute("role", "status");
    const preview = element("textarea", "", "dependency-preview");
    preview.hidden = true;
    preview.readOnly = true;
    preview.rows = 5;
    preview.setAttribute("aria-label", copy.copyLabel);
    async function copyReport(prompt: boolean) {
      preview.value = dependencyText(project, report, prompt);
      preview.hidden = false;
      try {
        await navigator.clipboard.writeText(preview.value);
        feedback.textContent = copy.copied;
      } catch {
        feedback.textContent = copy.copyFailed;
        preview.focus();
        preview.select();
      }
    }
    actions.append(button(copy.steps, () => void copyReport(false)), button(copy.prompt, () => void copyReport(true)));
    const list = element("div", "", "dependency-findings");
    let shown = 0;
    const more = button(copy.more, append);
    function append() {
      const end = Math.min(shown + 12, count);
      for (const row of packages.slice(shown, end)) list.append(packageDisclosure(row));
      shown = end;
      more.hidden = shown >= count;
    }
    append();
    result.append(list, more, actions, feedback, preview);
  }
  return result;
}

const panel = element("section", "", "panel dependency-review");
const intro = element("p", copy.intro, "hint");
const body = element("div");
const status = element("p", "", "hint");
status.setAttribute("role", "status");
type UsageReport = {
  checked: number;
  files: number;
  skipped: number;
  partial: boolean;
  candidates: Array<{name: string, section: "dependencies" | "devDependencies"}>;
};

function usageReview(path: string) {
  const section = element("div", "", "dependency-check");
  const status = element("p", "", "hint");
  status.setAttribute("role", "status");
  const result = element("div");
  const scan = button(copy.local, async () => {
    scan.disabled = true;
    status.textContent = copy.analyzing;
    result.replaceChildren();
    try {
      const data = await invoke<UsageReport>("unused_dependencies", { path });
      const count = data.candidates.length;
      status.textContent = count ? copy.possible(count) : !data.checked ? copy.noEligible
        : data.partial && !data.files ? copy.noSource : copy.noCandidates;
      result.append(element("p", copy.usageSummary(data.checked, data.files), "hint"));
      if (data.skipped) result.append(element("p", copy.skipped, "dependency-partial"));
      if (!count) return;
      result.append(element("p", copy.caution, "hint"));
      const list = element("ul", "", "dependency-findings dependency-unused");
      let shown = 0;
      const more = button(copy.more, append);
      function append() {
        const end = Math.min(shown + 12, count);
        for (const item of data.candidates.slice(shown, end)) {
          const row = element("li");
          row.append(element("strong", item.name),
            element("span", item.section === "dependencies" ? copy.runtime : copy.development, "dependency-status"));
          list.append(row);
        }
        shown = end;
        more.hidden = shown >= count;
      }
      append();
      result.append(list, more);
    } catch (error) {
      status.textContent = String(error);
    } finally {
      scan.disabled = false;
    }
  });
  section.append(element("p", copy.offline, "hint"), scan, status, result);
  return section;
}

function showProject(target: HTMLElement, path: string, locked: boolean) {
  const projectName = element("h4", pathName(path));
  const report = element("div");
  const folder = element("details", "", "dependency-folder");
  folder.append(element("summary", copy.folder), element("p", path, "report-path"));
  const controls = element("div", "", "dependency-check");
  const recheck = element("details", "", "dependency-recheck");
  recheck.hidden = true;
  recheck.append(element("summary", copy.again));
  const message = element("p", "", "hint");
  message.setAttribute("role", "status");
  const check = button(copy.online, async () => {
    check.disabled = true;
    message.textContent = copy.working;
    try {
      const data = await invoke<DependencyReport>("check_project_dependencies", { path });
      projectName.textContent = data.projectName || pathName(path);
      report.replaceChildren(renderReport(pathName(path), data));
      const hadFocus = document.activeElement === check;
      recheck.append(controls);
      recheck.hidden = false;
      recheck.open = false;
      if (hadFocus) recheck.querySelector("summary")?.focus({preventScroll:true});
      message.textContent = "";
    } catch (error) {
      report.replaceChildren();
      message.textContent = String(error);
    } finally {
      check.disabled = false;
    }
  });
  controls.append(element("p", copy.disclosure, "hint"), check);
  const heading = element("div", "", "dependency-project-heading");
  heading.append(projectName, folder);
  target.replaceChildren(heading, usageReview(path));
  if (locked) target.append(controls, message, report, recheck);
  else target.append(element("p", copy.noLock, "hint"));
}

async function selectProject(path: string) {
  const selection = element("div");
  body.replaceChildren(selection);
  status.textContent = copy.finding;
  panel.focus({preventScroll: true});
  panel.scrollIntoView({block: "start"});
  try {
    const { paths, notes, unlocked } = await invoke<{paths: string[], notes: string[], unlocked: string[]}>("find_dependency_projects", {path});
    if (!body.contains(selection)) return;
    status.textContent = "";
    intro.hidden = paths.length > 0;
    for (const note of notes) selection.append(element("p", note, "hint"));
    if (!paths.length) {
      if (!notes.length) status.textContent = copy.missing;
      selection.append(button(copy.retry, () => void selectProject(path)));
      return;
    }
    const review = element("div");
    const show = (project: string) => showProject(review, project, !unlocked.includes(project));
    if (paths.length === 1) {
      show(paths[0]);
    } else {
      const label = element("label", copy.pick);
      const options = element("select");
      const placeholder = element("option", copy.pickPlaceholder);
      placeholder.value = "";
      options.append(placeholder);
      for (const candidate of paths) options.append(new Option(candidate, candidate));
      options.onchange = () => {
        if (options.value) show(options.value);
        else review.replaceChildren();
      };
      label.append(options);
      selection.append(label);
    }
    selection.append(review);
    if (document.activeElement === panel) selection.querySelector<HTMLElement>("select,button")?.focus({preventScroll: true});
  } catch (error) {
    if (!body.contains(selection)) return;
    status.textContent = String(error);
    selection.append(button(copy.retry, () => void selectProject(path)));
  }
}

export function dependencyButton(path: string): HTMLButtonElement {
  const select = button(copy.select, () => selectProject(path));
  select.disabled = !isTauri();
  select.setAttribute("aria-label", copy.selectLabel(pathName(path)));
  return select;
}

const choose = button(copy.choose, async () => {
  choose.disabled = true;
  try {
    const path = await open({ directory: true, multiple: false, title: copy.choose, canCreateDirectories: false, fileAccessMode: "scoped" });
    if (typeof path === "string") selectProject(path);
  } catch (error) {
    status.textContent = String(error);
  } finally {
    choose.disabled = false;
  }
});
choose.disabled = !isTauri();
const header = element("div", "", "panel-heading");
header.append(element("h3", copy.title), choose);
panel.tabIndex = -1;
panel.append(header, intro, status, body);
export { panel as dependencyPanel };
