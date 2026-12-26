# Roomit roadmap

Roomit focuses on understanding AI tools and their local data. General disk
inspection supports that goal. This is a proposed direction, not a delivery
schedule or a list of features already available.

## Available in v0.4.4

- Catalog-based discovery of desktop and CLI AI tools; running tools appear first.
- Local CPU/RAM and supported Windows GPU monitoring, with explicit coverage.
- Per-app scans, an interactive storage map and folder/disk scanning.
- Persistent exclusions and the latest saved scan, with manual rescan and change warnings.
- Windows setup, portable EXE and signed updates with installation consent.
- [Apple Silicon test DMG](../README.md#download) with a separate signed Mac update feed.

## Local 0.5.0 preview

- [AI sessions by project](APP_DATA_SCANS.md#ai-sessions-by-project) groups
  sessions from supported tools and compares compatible storage scans.
- [Docker storage and live resources](DOCKER.md) separates disk snapshots
  from live container statistics. GPU attribution requires local telemetry.
- [IDEs and editors](LIVE_RESOURCES.md#ides-and-editors) shows live process
  groups and measures known Android Studio, VS Code and Xcode data folders.
  Shared SDKs, Gradle caches and detected Gradle outputs have a separate group.

## Local features after 0.5.0

- [AI resource management](AI_INSIGHTS.md#manage-ai-resource-budgets)
  provides per-tool soft budgets and a separate read-only MCP permission.
- [Activity periods](AI_INSIGHTS.md#review-agent-activity) and [Codex usage limits](AI_INSIGHTS.md#codex-usage-limits)
  use observed processes and opt-in local usage records.
- [Repeated dependencies](AI_INSIGHTS.md#compare-installed-packages)
  compares installed packages across selected projects.
- [Storage history, recommendations and shareable summaries](AI_INSIGHTS.md#compare-storage-and-share-a-summary)
  build on comparable manual scans.
- [Process telemetry](LIVE_RESOURCES.md#process-telemetry) adds supported GPU
  memory and traffic readings to Live resources.

- [AI model inventory, offline dependency review and local MCP access](AI_INSIGHTS.md)
  show indexed model files, flag potentially unused direct packages and
  let users choose what a local AI client can request.

- [AI worktree insights](APP_DATA_SCANS.md#ai-worktree-insights) in Projects
  measures linked Git checkouts on demand. Tool-specific folder layouts suggest
  a likely creator. Recent or live usage is separate evidence.

- [Resource and storage alerts](LIVE_RESOURCES.md#resource-and-storage-alerts)
  use opt-in CPU, RAM, AI GPU and per-volume disk usage limits with configurable
  duration and notification intervals while Roomit is visible.

- [Local data by type](APP_DATA_SCANS.md#local-data-by-type) explains which
  filenames and directories matched each AI storage category. Unclassified
  files remain visible and sizes do not imply recoverable space.

- [Per-tool folder mappings](APP_DATA_SCANS.md#custom-storage-locations) persist
  across restarts and account for nested paths, hard links and offline drives.

- [Virtual devices](LIVE_RESOURCES.md#virtual-devices) groups Android Emulator
  and Apple Simulator devices by configuration. Inspect live host processes,
  device storage, snapshots and shared images separately. Real running-device
  checks on Windows and macOS are pending.

## Other proposed priorities

| Priority | Idea | What would make it useful |
| --- | --- | --- |
| 1 | Expand measurement coverage | Confirm GPU and network counters against physical devices. Keep unsupported readings unknown. |
| 2 | Broader platform confidence | Expand CI coverage and reproducible fixtures. Verify Windows packages and exercise first launch, scans and a version-to-version update on a physical MacBook. |

## Boundaries

No automatic deletion or background rescanning is planned in this proposal.
Last-modified dates and running-process status do not prove that files are unused.
Cache classification must not label histories, credentials or model weights as
safe to delete. Any future cleanup flow needs a separate design and review.

Suggest a use case through the [feature request template](https://github.com/tolgacetinkaya/roomit/issues/new?template=02_feature_request.md).
For detection gaps, use [tool support](https://github.com/tolgacetinkaya/roomit/issues/new?template=03_tool_support.md).
Proposals can be reprioritized based on reproducible problems and contributor capacity.
