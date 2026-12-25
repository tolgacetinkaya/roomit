import {invoke, isTauri} from "@tauri-apps/api/core";
import {open} from "@tauri-apps/plugin-dialog";
import {mcpCopy as copy} from "./locales/en-mcp";
import "./mcp.css";

type Grants = {resources: boolean; models: boolean; budgets: boolean; project: string | null};
type Settings = {grants: Grants; config: {mcpServers: {roomit: {command: string; args: string[]}}}};

function node<K extends keyof HTMLElementTagNameMap>(tag: K, text = "") {
  const el = document.createElement(tag);
  el.textContent = text;
  return el;
}

function button(label: string) {
  const el = node("button", label);
  el.type = "button";
  el.className = "secondary";
  return el;
}

function permission(title: string, hint: string) {
  const label = node("label"), check = node("input"), text = node("span", title);
  check.type = "checkbox";
  text.append(node("small", hint));
  label.append(check, text);
  return {label, check};
}

export function installMcp(before: HTMLElement) {
  const trigger = button(copy.trigger);
  trigger.id = "mcp-access";
  trigger.setAttribute("aria-haspopup", "dialog");
  before.before(trigger);
  const panel = node("dialog"), heading = node("h2", copy.title);
  panel.className = "mcp-settings";
  heading.id = "mcp-title";
  panel.setAttribute("aria-labelledby", heading.id);
  const fields = node("fieldset");
  const live = permission(copy.resources, copy.resourcesHint);
  const budgets = permission(copy.budgets, copy.budgetsHint);
  const models = permission(copy.models, copy.modelsHint);
  const project = node("div"), folder = node("p"), choose = button(copy.choose), remove = button(copy.remove);
  project.append(node("strong", copy.project), node("small", copy.projectHint), folder, choose, remove);
  fields.append(live.label, budgets.label, models.label, project);
  const setup = node("details"), config = node("textarea"), copyButton = button(copy.copy);
  config.readOnly = true;
  config.rows = 9;
  config.setAttribute("aria-label", copy.config);
  const format = node("select");
  format.setAttribute("aria-label", copy.format);
  format.add(new Option(copy.json, "json"));
  format.add(new Option(copy.toml, "toml"));
  setup.append(node("summary", copy.config), node("p", copy.setup), format, config, copyButton);
  const status = node("p"), footer = node("footer"), close = button(copy.cancel), save = button(copy.save);
  status.setAttribute("role", "status");
  save.className = "";
  footer.append(close, save);
  panel.append(heading, node("p", copy.privacy), fields, setup, status, footer);
  document.body.append(panel);

  let selected: string | null = null;
  function select(path: string | null) {
    selected = path;
    folder.textContent = path || copy.none;
    remove.hidden = !path;
  }
  function changed() {
    status.textContent = copy.pending;
    save.disabled = false;
  }
  function updateTrigger(grants: Grants) {
    trigger.textContent = grants.resources || grants.budgets || grants.models || grants.project ? copy.active : copy.trigger;
  }
  async function refresh(update: Grants | null) {
    fields.disabled = save.disabled = true;
    close.disabled = Boolean(update);
    setup.hidden = true;
    status.textContent = copy.loading;
    try {
      const {grants, config: entry} = await invoke<Settings>("mcp_settings", {update});
      updateTrigger(grants);
      live.check.checked = grants.resources;
      budgets.check.checked = Boolean(grants.budgets);
      models.check.checked = grants.models;
      select(grants.project);
      fields.disabled = false;
      const {command, args} = entry.mcpServers.roomit;
      function renderConfig() {
        const toml = format.value === "toml";
        config.rows = toml ? 4 : 10;
        config.value = toml
          ? ["[mcp_servers.roomit]", "command = " + JSON.stringify(command), "args = " + JSON.stringify(args)].join("\n")
          : JSON.stringify(entry, null, 2);
      }
      format.onchange = renderConfig;
      renderConfig();
      setup.hidden = !(grants.resources || grants.budgets || grants.models || grants.project);
      setup.open = Boolean(update);
      status.textContent = update ? (setup.hidden ? copy.revoked : copy.ready) : "";
    } catch (error) {
      status.textContent = String(error || copy.unavailable);
      fields.disabled = save.disabled = !update;
    } finally {
      close.disabled = false;
    }
  }
  fields.onchange = changed;
  choose.onclick = async () => {
    try {
      const path = await open({directory:true, multiple:false, title:copy.choose, canCreateDirectories:false, fileAccessMode:"scoped"});
      if (typeof path === "string") { select(path); changed(); }
    } catch (error) { status.textContent = String(error); }
  };
  remove.onclick = () => { select(null); changed(); choose.focus(); };
  save.onclick = () => void refresh({resources:live.check.checked, budgets:budgets.check.checked, models:models.check.checked, project:selected});
  close.onclick = () => panel.close();
  panel.oncancel = event => { if (close.disabled) event.preventDefault(); };
  copyButton.onclick = async () => {
    try {
      await navigator.clipboard.writeText(config.value);
      status.textContent = copy.copied;
    } catch {
      config.select();
      status.textContent = copy.manual;
    }
  };
  trigger.onclick = () => {
    panel.showModal();
    void refresh(null);
  };
  if (isTauri()) {
    void invoke<Settings>("mcp_settings", {update:null}).then(({grants}) => {
      if (!panel.open) updateTrigger(grants);
    }).catch(() => {});
  }
  return trigger;
}
