# AI storage scan scopes

Open **AI storage map → AI locations → Scan AI locations** to measure known local AI folders without choosing a directory. This is a manual scan. Linked storage locations configured for tools also count. **Selected folder → Choose folder** is a separate, recursive scan. Selecting a new location leaves the previous report hidden until you run the scan or close setup.

The latest all-tools, selected-folder, single-app and drive (disk or whole computer) snapshots have independent local indexes. Switching tabs does not start a scan. The last snapshot from an older version is retained in its original scope. Totals from separate scans can overlap and should never be added. Links and reparse points are skipped to avoid loops. Scan a target directory directly to inspect it. Hard links are counted once per AI or selected-folder scan.

## Per-application AI data scans

In **Your AI tools**, choose **Scan app data** on a tool card to scan only that
tool's detected and linked folders. Alternatively, open **New scan**, select the AI
scope, and choose a tool under **AI application**. **All AI tools** retains the
combined scan. Choosing a dropdown option alone does not start a scan.

The card shows the measured total after completion; **View scanned data** opens
the AI storage map. The scan header and saved-results banner identify the scope.
The application selection is saved with the latest report and reused by Rescan,
including after restarting Roomit. Each successful or cancelled scan updates only its own scope. A failed scan preserves the previous report. Partial results are explicitly labeled.

### Custom storage locations

Open **New scan → AI locations → Custom storage locations**. Choose a tool,
then **Link folders…** to add one or more folders on a local or external disk.
The same control on an expanded **My tools** card preselects that tool.
Choose **Start scan** to apply changes. **Unlink** removes only the mapping,
including when the drive is offline. It leaves the folder and its files intact.

Roomit saves mappings in the local app configuration file `ai-locations.json`.
User exclusions and automatic protection take precedence. Directories reached
through links, network paths, whole disks and the home folder are unsupported.
If a drive disconnects, the mapping stays saved. The scan reports partial
coverage or preserves the previous report if no requested locations are available.
Reconnect the disk, choose **Refresh** and scan again.

Each custom path belongs to one tool. For example, if Codex owns `D:/AI` and
Ollama owns `D:/AI/Models`, the Models subtree contributes only to Ollama.
Nested locations for the same owner collapse into the parent. Hard links
contribute to the first measured location once per AI scan. Separate single-tool
scans have independent accounting. Use **All AI tools** for a combined total.
The first scan with the new accounting starts a fresh growth reference.

Known roots include supported local overrides for `CODEX_HOME`, `CLAUDE_CONFIG_DIR`
and `OD_DATA_DIR` when visible to Roomit. Linking a folder measures its files
without changing where the AI application writes its data.

### Local data by type

After an AI scan, expand a tool in **My tools** and look under **Last storage
scan**. Expand a category to see the matching rules, file counts and **Show in
folder**. Locations can be enclosing folders. Only measured categories appear,
largest first. Scan again for rule details if the report predates this feature.

| Category | Evidence |
| --- | --- |
| Models | GGUF, SafeTensors, ONNX or SHA-256 blobs in `models/blobs`. A blob may contain supporting data. Model files take precedence over cache folders. |
| Chats | Supported Codex, Claude Code and Gemini CLI session paths, plus Codex and Claude Code input history. Claude project transcripts retain their project subtotals. |
| Settings | Root-level `config.toml` for Codex, `settings.json` for Claude Code and Gemini CLI, or `opencode.json` and `opencode.jsonc` for OpenCode. |
| Logs | Log filenames, known log or debug directories and Codex log databases. |
| Cache | Known cache directories. Some files may be regenerated, but this cannot be established from the path alone. |
| Unclassified | No matching rule, including mixed databases such as `opencode.db`. |

The AI scan assigns each measured file to one category under its storage owner.
Rule counts use filenames and locations without reading contents. A missing
linked drive makes that tool's breakdown partial. After a rules change, the
first complete scan refreshes category history without treating reclassification
as growth. Comparable folder and overall measurements keep their history.

**Overview** and **AI storage map** show changes in scan-root totals, immediate
subfolders, project dependencies and tool categories. Comparison uses the last
complete reference with matching scope, tool, roots and exclusions among eight
retained scopes. A first partial scan supplies only complete rows. Partial and
cancelled scans preserve an existing reference. These rows can overlap. Net
change uses the full logical byte count, independently of the breakdown.

### AI worktree insights

Go to **Projects → AI worktree insights → Measure worktrees**. Roomit starts
from open and recently observed projects, projects in the last saved scan and
known AI worktree folders. If a repository is missing, scan its main project
folder first and refresh the measurement. Linked checkouts can be on other
local drives, outside the scanned folder. The measurement does not replace
your saved scan. Cancel keeps the last completed result in this window.

Expand a repository to see each checkout and **Show in folder**. Search by
project, path or tool. Project totals and tool subtotals cover matching rows.
The main checkout, shared Git metadata and excluded paths are outside these
totals. Nested checkouts count separately. Hard-linked files count at the
first measured location in path order, even across projects. Filtering never
redistributes those bytes. Allocated bytes can include shared blocks and are
unavailable when the filesystem cannot report them. Neither size predicts
how much disk space could be reclaimed.

Git's worktree registration, common directory and checkout pointer must agree.
The linked checkout layout supports **likely** attribution to
[Codex](https://learn.chatgpt.com/docs/environments/git-worktrees)
(`$CODEX_HOME/worktrees` or `~/.codex/worktrees`),
[Claude Code](https://code.claude.com/docs/en/cli-reference)
(`<project>/.claude/worktrees/<name>`), Cursor (`~/.cursor/worktrees`) and
[OpenCode](https://github.com/anomalyco/opencode/blob/dev/packages/opencode/src/worktree/index.ts)
(`~/.local/share/opencode/worktree`). Custom locations can appear as
**Creator unknown**. A branch name is insufficient for attribution.
**Used by** comes from existing process and recent workspace evidence.
It never changes the likely creator or adds a second copy of the size.

This view handles standard local Git repositories with a main `.git`
directory. It skips unverified registrations, bare repositories and Git
submodule pointers. Roomit reads small Git metadata files and measures file
metadata without opening source files or chat transcripts. There is no
checkout, cleanup or removal action.

### AI storage spikes

Open **AI storage map** after two complete **Scan AI data** runs with the
same tools, locations and exclusions. **AI storage spikes** compares the
two scan times shown. It does not track writes in the background. Changing
the minimum increase filters the saved results immediately. The default is
1 GB and the selection stays on this device.

Roomit checks each tool's total, each scanned location and each project's
session growth for that tool. The largest qualifying increase appears first.
Expand the tool for its before and after sizes, then open the project for
session groups or a folder for **Show in folder**. For example, if sessions
grow by 8 GB and a separate cache shrinks by 2 GB, the tool grows by 6 GB.
These measurements overlap and must not be added together.

Both root totals must reconcile with the corresponding scan total. Partial
or cancelled scans cannot trigger a spike. Project evidence is included only
when the session baseline matches the storage comparison time. An unmatched
session stays unmatched. An increase identifies where bytes were measured
and does not establish which process wrote the files.

### AI sessions by project

Run **Scan AI data** with **All AI tools** to combine tools in one scan.
**Scan app data** on a single tool card keeps the scope limited to that tool.
In **AI storage map** or **Projects**, open **AI sessions by project**, then
expand a project and a tool. The tool filter updates the totals. Matching
uses full project paths so folders with the same name remain separate.

Repeat the same scan for **Growth**. An older Codex-only all-tools report
cannot establish growth for newly supported tools. The first combined scan
starts a new reference. The comparison date may differ from the overall
scan date. **Size** shows current session file lengths. Removed files affect
the project summary. Individual session changes cover files still present.

Roomit does not open transcripts or select message bodies. Project discovery's
seven-day limit does not apply. Unknown project paths appear under **Unmatched**.

- **Codex** uses indexed `.jsonl` and `.jsonl.zst` files in `sessions` and
  `archived_sessions`, working directories, rollout paths and thread edges
  from the local SQLite index.
- **Claude Code** measures project transcripts and nested `subagents` files.
  The session directory identifies the parent. Roomit uses session IDs,
  project paths and original paths from `sessions-index.json`. If the index
  lacks the path, Roomit can match the folder against a unique known working
  directory from the scan. Ambiguous matches stay unassigned.
- **Gemini CLI** measures `tmp/*/chats/session-*.json` and `.jsonl` files.
  Project evidence comes from `.project_root`, `projects.json` or an exact
  hash match against a known working directory. Metadata reads are bounded
  to 8 MiB per JSON index and 32 KiB per path marker. Missing metadata does
  not prevent file measurement.
- **OpenCode** reads session IDs, directories and available update times from
  `opencode.db` in detected data roots. The shared database contributes to
  general storage. Its individual sessions have counts and a database location
  only. No database bytes are allocated to projects or session growth.

Hard links count once in this panel. Ambiguous owners appear under Shared.
Changes in assignment cannot move a file's previous bytes between projects.
Replacements and compression can appear as both added and missing files.
The reference keeps file identities, byte counts and project evidence locally.
There is no session count limit. Roomit processes files, parent links and
previous measurements using disk-backed SQLite tables. Large scans need
temporary disk space. The interface loads ten session groups at a time.
Incomplete session directories or unstable file metadata preserve the last
usable reference. Logical sizes do not predict recoverable space.

### Agent & sub-agent explorer

Open a session group with linked sub-agents in **AI storage spikes** or
**AI sessions by project**. The first row shows the entire group. Expand
it for the main agent and its direct children, then expand a child for its
own files and descendants. Each agent shows only its own bytes and change.
**Show in folder** on the group selects the largest measured file in the
family. On an individual agent it selects that agent's largest file.

Codex relationships come from recorded parent links. Claude Code links
come from the parent session's subagents folder. Roomit keeps projects
and data sources separate and never reads chat text for this view.
Missing intermediate agents appear as **Not measured**. Cyclic or invalid
links do not create a tree. Gemini CLI and OpenCode keep their existing
session views. Scan again to add tree data to a pre-upgrade report.

**Possible model copies** groups nonempty GGUF, safetensors, ONNX and Ollama
model blobs by size within the current scan. File identities collapse hardlink
aliases. Select **Verify contents (SHA-256)** to read and compare one group.
Changed, excluded and inaccessible files are skipped. Verification can be
cancelled. Verified groups describe the contents observed during that check.

Category scans use names, locations and filesystem metadata. Existing exclusions, protected
data rules, cancellation, progress and stale-result monitoring continue to apply.
These sizes do not establish whether data is unused or safe to delete. No deletion
action is available.

Development changes use a feature branch and pull request targeting `main`.
Opening a PR does not merge it or publish a release. Release packaging follows
review and merge as a separate step.
