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

- [Per-tool folder mappings](APP_DATA_SCANS.md#custom-storage-locations) persist
  across restarts and account for nested paths, hard links and offline drives.

- [Virtual devices](LIVE_RESOURCES.md#virtual-devices) groups Android Emulator
  and Apple Simulator devices by configuration. Inspect live host processes,
  device storage, snapshots and shared images separately. Real running-device
  checks on Windows and macOS are pending.

## Other proposed priorities

| Priority | Idea | What would make it useful |
| --- | --- | --- |
| 1 | Explain AI data categories | Distinguish models, history, settings, logs and known regenerable caches. Show the matching rule, evidence and uncertainty. Keep unclassified data explicit. |
| 2 | Compare scan snapshots | Show which apps and folders grew or shrank, with dates. Compare equivalent scopes and exclusions. Preserve previous measurements when coverage is incomplete. |
| 3 | Resource and storage thresholds | Optional local alerts while Roomit is open. Separate sustained usage from short spikes and let users control notification frequency. |
| 4 | Broader platform confidence | Expand CI coverage and reproducible fixtures. Verify Windows packages and exercise first launch, scans and a version-to-version update on a physical MacBook. |

## Explore later

- **Model inventory:** show model files and possible duplicates. Any content
  hashing would be explicit opt-in; account for hardlinks and shared storage.
- **GPU memory and per-app networking:** add platform-specific measurements only
  when coverage and attribution can be explained. Keep unsupported values unknown.
- **Shareable reports:** optional local export with path redaction and a preview
  before the user shares anything.

## Boundaries

No automatic deletion or background rescanning is planned in this proposal.
Last-modified dates and running-process status do not prove that files are unused.
Cache classification must not label histories, credentials or model weights as
safe to delete. Any future cleanup flow needs a separate design and review.

Suggest a use case through the [feature request template](https://github.com/tolgacetinkaya/roomit/issues/new?template=02_feature_request.md).
For detection gaps, use [tool support](https://github.com/tolgacetinkaya/roomit/issues/new?template=03_tool_support.md).
Proposals can be reprioritized based on reproducible problems and contributor capacity.
