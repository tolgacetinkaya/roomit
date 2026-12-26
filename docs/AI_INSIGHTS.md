# AI insights and local MCP access

## Find model files

Run **Scan AI data** for known or mapped locations, or scan a folder or
disk directly. Open **AI Storage Map → AI model inventory**. Overview also
shows the inventory when the scan finds model files. Search by filename,
format or app. Expand a filename for its location, or use **Show in folder**.

Roomit reads the saved file index, largest first, ten files per page. It
recognizes GGUF, Safetensors, ONNX and Ollama-style blobs. The closest
matching app folder supplies the owner when available. An unknown owner
means the scan did not establish a match.

Counts refer to files. A model may have many shards, and a blob can be
shared between models. Hard links count once per file identity and size.
Logical bytes can differ from allocated or recoverable space. Identical
sizes alone do not establish duplicates. Content verification remains a
separate, explicit action.

## Review direct dependencies offline

Under **Projects → Project dependencies**, choose a project folder or use
**Review dependencies** on a project. Select **Find unused dependencies**.
A readable `package.json` is enough. The separate **Check online** action
requires a supported lockfile and sends eligible package metadata to npm
and OSV.

The offline pass checks direct dependencies and dev dependencies against
source literals, package scripts, common CLI names and configuration. It
skips generated trees, dependencies, links and exclusions. It omits some
implicit packages, optional dependencies and peers. Nested source files
can supply evidence for a workspace root.

Treat the list as candidates for manual review. Computed imports, custom
commands and framework conventions can hide usage. A string that happens
to match a package can also hide an unused dependency. Roomit does not run
scripts or change the project.

The review limits input to 2 MiB per file, 96 MiB in total, 80,000 entries
and 40 levels. A partial review can miss references. If no source is
readable, unresolved packages are withheld.

## Connect a local AI client

1. Keep the Roomit executable at a stable path. Open **AI control center →
   MCP access**. All grants start off.
2. Choose any combination of live resources, AI resource budgets, model
   summaries and one local project containing `package.json`. Select **Save access**.
3. Open **Client setup** and choose JSON or [Codex TOML](https://developers.openai.com/codex/mcp/).
   Copy the configuration and merge the Roomit entry into your client's
   existing settings. The generated configuration contains your local
   executable path. Keep it private. Restart the client.
4. Ask the client to use a tool below. If you move or rename the executable,
   update the client's command.

| Tool | What the client receives |
| --- | --- |
| `roomit_resources` | A fresh CPU and RAM sample, AI GPU percentage with measurement status, and anonymized disk capacities and free bytes. |
| `roomit_resource_budgets` | Limits, live usage, status and recommendations for configured tools only. This has a separate grant, off by default even for existing clients. |
| `roomit_models` | File counts and logical bytes by format in the last saved scan, with scope, timestamp and partial status. No new scan runs. |
| `roomit_unused_dependencies` | A fresh offline review of the approved folder. Returns counts, review coverage and up to 500 candidate names with declaration sections. |

The client launches the same executable with `--mcp` over
[standard input and output](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports).
There is no listener port or API key. These four tools take no arguments.
They expose no file contents, project paths, model filenames or process
names. The dependency tool reads source locally. Package names may still
identify private work.

Grants apply to any local client running Roomit as your OS user, even
with the desktop window closed. Only connect trusted clients. They may
forward results to a remote provider. To revoke access, clear the
checkboxes and choose **Remove access** for the project, then **Save
access**. Earlier responses can remain in client history.

A missing, excluded or replaced directory blocks the project tool. If
you intentionally replace a project at the same path, remove access and
save before selecting the new directory. The grant follows the directory
identity. It does not distinguish Git branches or changes to files in
that directory.

## Manage AI resource budgets

Open **Live resources → AI budgets**. Choose CPU and GPU thresholds as
percentages of local capacity and enter RAM in GiB. Empty fields disable
individual thresholds. Save to persist across restarts. The latest sample
time indicates how recent the readings are. Existing alerts remain separate.

A client can ask `roomit_resource_budgets` before starting more work. For
example, tell your agent “Check my Roomit budget before launching parallel
tasks. If the limit is reached, defer additional workers and explain why.”
Roomit has no scheduler and cannot require an agent to consult or obey it.
Grant access only if you are comfortable sharing which tools have budgets.

| Recommendation | Meaning |
| --- | --- |
| `defer_parallel_work` | At least one measured value meets or exceeds the configured threshold. |
| `check_usage_first` | A configured reading is incomplete or unavailable. |
| `not_detected` | Roomit could not identify a running process for this tool. |
| `within_budget` | All configured readings are available and below their thresholds. |

## Review agent activity

**Live resources → Apps** includes **Agent activity timeline**. It retains
up to 120 observed tool periods in memory. A gap longer than six seconds
starts another period. The peaks cover all recognized processes for a tool.
They do not identify individual prompts, tasks or subagents.

## Codex usage limits

**Live resources → Limits** uses the installed Codex CLI and its existing
session. The [app server](https://learn.chatgpt.com/docs/app-server) receives
only the startup handshake and `account/rateLimits/read`. The CLI handles
authentication. Roomit neither opens credential files nor stores the raw
response. It never requests a reset credit or runs a model.

Every reported quota window has its own percentage and reset time. A weekly
window is 10,080 minutes, independent of its primary or secondary slot.
Remaining allowance is 100 minus usedPercent. Reset timestamps are Unix
seconds displayed in the local time zone. Limits apply across projects.
They cannot be derived from local token counts or used to infer billing.
Compare the same account and window in the CLI with `/status`.

While visible, Roomit refreshes every three minutes on this tab, or across
views when the low allowance switch is on. A failed refresh or an age of
five minutes marks the prior reading stale. A passed reset suppresses the
old percentage until the server replies. Only the switch preference persists.
The in-app alert uses a threshold of 20% or less on fresh windows.

## Compare installed packages

Choose **Projects → Repeated dependencies → Add projects**. Select at
least two project folders with package.json and node_modules, then choose
**Compare packages**. You can add folders on different drives in separate
selections. The review groups matching installed names and versions,
including scoped packages and pnpm store entries. It measures files in
matching directories and counts shared hard links once. It skips nested
node_modules, symbolic links and excluded folders. Yarn Plug'n'Play
archives are outside this comparison. Equal versions can contain
different files. Logical totals do not measure reclaimable space.

## Compare storage and share a summary

Use **Overview** or **AI Storage Map** after a scan. **Storage history**
filters comparable measurements to 7, 30 or 90 days ending at the scan.
Roomit keeps the first and latest complete measurements for each UTC day
and up to eight recent scopes. Changing roots or exclusions starts another
comparison. No scheduled scan runs. **What to review** offers suggestions
based on the current report, with links to the evidence.

**Share report** builds a local preview using aggregate counts and sizes.
Review it before copying or saving TXT. The preview excludes paths,
filenames, tool names, projects, free-form notes and conversations. No
report is sent automatically.
