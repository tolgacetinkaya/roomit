# Live resources

## AI usage and project attribution

Open **Live resources → Usage**. Choose **Today**, **7 days** or **30 days**.
Each period ends with the current, unfinished local day. This view starts
collecting data with the first supported build. It cannot reconstruct usage
from older charts, chat timestamps or saved storage reports.

- **AI tools** ranks tools by observed running time. Expand a tool to see its
  projects, last observation and daily pattern.
- **Projects** groups the same activity by project. Expand a project to see
  which tools contributed. Same-named folders get a short ID. **Unassigned**
  retains all activity without reliable project evidence.
- Use **Sort by** and **Average** or **Peak** to compare CPU, RAM, GPU,
  download and upload. Missing counters stay unavailable. Apple GPU readings
  are estimates. Rates cover observed TCP traffic.

Time counts between consecutive samples at most six seconds apart, and only
when a group was present at both ends. The total counts overlapping tools
once. Each row has its own clock, so individual times can overlap. An idle
tool can still accumulate running time. Roomit cannot determine keyboard
activity, prompt duration or time spent on a specific task from these readings.
Parent rows use independent measurements because peaks can occur at different
times. Averages cover available samples while the group was observed.

For recognized CLI processes Roomit checks the working directory against
project markers such as `.git`, `package.json` and `Cargo.toml`. It uses the
nearest supported root. Shared desktop processes, background servers,
helpers, ambiguous launch options, excluded or inaccessible paths and missing
markers can all leave work unassigned. A working folder is an association,
not proof that the process worked exclusively on that project. No chat
content is needed. A storage scan is optional.

Usage shares the local history database and sampler. It keeps separate
15-minute aggregates for up to 31 days, including short project folder
names and hashed identifiers. Changed exclusions affect new observations.
Previous summaries expire normally. Full paths, command lines, PIDs and
network endpoints are absent from these summaries. No project attribution
is exported through MCP.

## AI resource history

Open **Live resources → History**. Select all recognized AI tools or a
previously observed tool. No storage scan is required. Choose **1 hour**
for minute bars, **24 hours** for hourly bars or **7 days** for local
calendar days. Each range includes the current, unfinished interval.
Repeated hours are identified by their UTC offset in the interval picker.

Select a bar or use the picker to read the average and peak across all five
rows for that interval. Choose **Full range** to return to the overview.
Each observed sample has equal weight, including measured zeroes. Missing
values do not enter the average. Partial results can reflect missing samples
or incomplete process coverage. The graph refreshes about every 15 seconds
while measurements arrive.

- CPU and resident RAM sum recognized AI processes. CPU is a percentage
  of device capacity. Shared RAM can count more than once.
- GPU uses the live sampler's tool or combined AI reading. Peaks for
  separate processes or devices are never added together.
- Download and upload show observed TCP rates. They exclude unrelated
  device traffic and can miss connections. They are not total bytes transferred.

The desktop app saves minute summaries while its live sampler runs.
Control Center, My tools and Live resources (except Docker) request samples.
Enabled resource alerts can also request samples in other visible views.
Pausing monitoring, hiding the document or closing Roomit stops new samples.
An individual tool has no entries while it is absent. There is no background
service or reconstruction of missing periods.

Roomit keeps eight days of minute summaries in a local SQLite database under
`resource-history` in the app's local data directory. It prunes expired
rows when the store is used. The minute chart records only tool IDs,
timestamps and aggregate statistics. No process names, PIDs, project paths or network
addresses are saved here. History survives restart and is independent
of saved storage scans.

## Two-minute live charts

CPU, RAM and AI GPU cards share a 120-second time axis and fixed 0–100% scale.
Visible resource views poll sequentially at roughly two-second intervals. The
history contains real returned sample timestamps; no generated points, smoothing,
interpolated pauses or prefilled curve is used in production. The buffer is
bounded to 121 entries and to the last 120 seconds. This buffer stays in memory and
does not survive app restart. Switching between resource views retains it.

Each chart has an accessible text description with the actual point count and
range. A single first sample is a point rather than a fabricated historical line.
Unknown/invalid values remain gaps. Manual pause, leaving the resource views,
document hiding, IPC failure, missed intervals over six seconds and changing
GPU coverage break lines. Partial GPU percentages use a dashed line and remain
lower bounds. GPU still covers recognized local AI processes, not all GPU work,
VRAM or cloud inference. Unsupported providers explicitly say “Unavailable”.

The RAM card uses binary GiB/MiB. The chart and alerts use the same percentage.

- Windows uses the OS-visible total minus available memory. Available memory
  includes reclaimable cache.
- macOS uses the native sampler's `sysinfo::System::used_memory` counter.
  The independent available estimate can fall to zero under compression.
  **Est. remaining** subtracts reported use from physical capacity. This
  excludes swap and can differ from Cached Files in Activity Monitor.
- System total: physical memory usable by the OS, excluding reserved capacity.
- Installed RAM: separate firmware capacity where the Windows provider supports
  it; never added to the percentage denominator or inferred by rounding.

Invalid samples remain unknown, including simultaneous zeros for used and
available on macOS. A measured full capacity is valid. Tool/process RAM remains
resident memory, with the existing shared-page caveat; sums can overlap.

The **RAM display** selector provides capacity, percent and both (default).
The choice applies to RAM cards, tool aggregates and process rows and is stored
only under `roomit-ram-display`. Percentages use system total. CPU and GPU already
use percentages, and all chart axes always remain percentages. Display changes
do not clear filters, history, saved scans, exclusions or trigger a scan.

On measurement errors all current CPU/RAM/GPU fields become unavailable instead
of continuing to look live. Focused process controls retain focus while CPU/RAM
and GPU cells refresh. Charts are local canvas renderings; no chart dependency,
telemetry, cloud call, new file-writing capability or deletion command was added.

Validation for this version is recorded in `docs/VALIDATION.md`. Browser fixtures
are explicitly sample data; real native read-only measurements were checked
separately. Native GUI and macOS device acceptance are not implied by either.

## Expandable application groups — 0.4.1

Live resources groups recognized AI tools and their known helpers together.
Other processes share a group when their native executable identity matches;
known Chrome, Docker Desktop and Android Studio bundled helpers can share an
installation group. macOS app bundles form groups. Different unknown executable
locations remain separate, even when their filenames match. A process with no
readable executable path remains an individual group. No command-line text or
executable path is added to the IPC response for grouping.

Select an application row to expand its process rows. Headers show process count,
combined CPU, exact resident-memory sum and the native group GPU measurement.
Children show their own PID, CPU, RAM and GPU. RAM can include shared pages.
Group GPU combines counters on each engine before selecting the busiest engine;
it is never the sum of individual process GPU peaks. Missing and partial values
remain explicit. Search selects whole groups, so a PID match does not reduce the
group's resource totals. Sorting uses those totals before pagination.

Application pages and expanded member pages each contain at most 50 entries.
There is no overall result cutoff. Open groups, child pages and focused controls
survive live samples. Rows are reused and updated in place; exited processes are
removed. Group state is session-only. Existing scanning, exclusions and saved
results are independent of these controls.

Validation for 0.4.1: the combined check passed 50 frontend tests, 33 core tests,
and 53 desktop tests (the existing interactive reveal test remains ignored).
New coverage includes complete-group aggregation, exact large RAM counts,
PID filtering, group/member pagination, unknown measurements, installation
identity separation, bundled helpers, and native per-group GPU membership.
Browser fixtures confirmed expansion, second-page retention and keyboard focus
across live samples, independent child values, and PID search without reducing
totals. Fixture values are sample data; the native sampler tests use real local
measurements. macOS device checks remain pending.
## Tools holding RAM at low CPU

In **Your AI tools**, expand the low-CPU observation on a tool's card to see
its CPU and resident RAM over the last 20 minutes. The card reports the latest
RAM and the full duration of the observed pattern. It appears after 20 continuous
minutes with at least 1 GiB of combined resident memory and at most 1% of
total device CPU across the tool's recognized processes. Shared pages can count
toward multiple processes. GPU work and remote requests can continue at low CPU.

The existing live sampler runs while the AI control center, tools, or resources
view is visible. Pausing, leaving those views, hiding the window, a failed
measurement, or a sample gap over six seconds restarts observation. Exiting
the tool or crossing either threshold also restarts its timer. History stays
in memory for the current session.

## IDEs and editors

Open **Live resources → IDEs & editors**. The upper table reuses the local
sampler and expandable process groups from Apps. Recognized editors include
Android Studio, Visual Studio Code, Xcode and other supported development tools.
Docker has its own view. Expand an editor to inspect individual processes.
Pause monitoring freezes sampling. Unavailable GPU readings remain unknown.

Choose **Measure disk usage** to inspect known user folders, including those
of closed editors. Expand a group to see paths and use **Show in folder**.

| Group | Measured locations |
| --- | --- |
| Android Studio | Versioned configuration, plugins, system data and logs |
| Visual Studio Code | Stable and Insiders extensions, selected caches, logs, workspace and global storage |
| Xcode on macOS | DerivedData, Archives, iOS DeviceSupport, UserData and the app cache |
| Shared development tools & builds | Default Android SDK, Gradle caches and distributions, detected Android project build and app/build directories |

Project hints use an accessible working directory and a recognized project
marker at measurement time. They cannot identify every open tab or assign
CPU, RAM or shared caches to individual projects. A shared SDK or a folder
left behind by an uninstalled editor can still appear. Custom data roots,
application binaries and simulator device folders are outside this scan.

The scan uses filesystem metadata, observes exclusions and skips links
to other locations. Hard-linked files contribute to the first measured
location only. Skipped or unreadable entries can reduce coverage. Sizes
are logical bytes, not physical or reclaimable space. The result stays in
memory and does not replace the saved file scan. Cancel keeps the previous
snapshot. Use **Refresh disk usage** after folder or exclusion changes.

## Resource and storage alerts

Go to **Live resources → Alerts**. Turn on any combination of CPU, RAM, AI GPU
and disk space, set each limit from 1 to 100 percent and choose **Save alerts**.
All rules start off. Settings are stored on this device. Alert history is
session-only. A card marked **At limit** shows the latest sample. The in-app
notice waits for sustained readings at or above the limit.

- CPU and RAM cover the device. GPU covers measured local AI processes only.
  Partial GPU readings can trigger an alert when their lower bound reaches the
  limit. Missing readings never count as zero or trigger an alert.
- Disk space means capacity used on each local volume. A single limit applies
  to each volume separately. The dialog shows the highest reading. Hover over
  it for individual readings. Capacity checks run about every ten seconds
  without scanning files. Disconnecting a drive resets its observation.
- **Sustained for** applies to all rules. Choose 10 or 30 seconds, or 1, 2 or
  5 minutes. **Time between alerts** limits new notifications independently
  per resource and volume. Choose every new episode or 5, 15 or 60 minutes.
  The defaults are 30 seconds and 5 minutes. Dismissing a notification silences
  that episode. It also clears automatically when usage falls below the limit.
- Enabled alerts continue across tabs while Roomit is visible. Hiding the
  window, pausing monitoring or losing readings breaks continuity. Resume
  monitoring for a fresh observation. There is no background service, OS
  notification, file deletion or process control.

## Virtual devices

Open **Live resources → Virtual devices**. The first visit reads local device
registrations. Use **Refresh devices** after creating or removing a device.
Roomit never boots a device, launches adb or simctl, or starts a service.

Android and Apple devices with matched live processes appear first, followed
by Apple devices marked **Booted at refresh** and then the remaining devices.
Pausing clears live readings and keeps the current order. Refreshing the
inventory checks the saved Apple boot state again.

Use **Add AVD folder** to include a project with a `.local/avd` directory
or select the device directory itself. Roomit remembers the selected paths
locally. Removing a location from the list leaves the files in place.

**Review AVD removal** is a separate, permanent operation available only in
the desktop UI. Check the device, descriptor, folder, sizes and snapshot loss.
You must acknowledge data loss and confirm in a native dialog within two
minutes. Close all Android emulators and QEMU first. Roomit rechecks file
identities, metadata and known references before removing the paired files.
The installed Android SDK Command-line Tools (latest) and a compatible JDK
are required. Roomit checks the SDK list, device ID, registration and actual
data directory, including relocated devices. It requests deletion through
the SDK only after confirmation, then lists devices again and verifies both
paths are absent. Shared images and Apple simulators are outside the operation.
An ambiguous match, active emulator, missing configuration or lock blocks
removal. A broken registration for another device in the same AVD home can
also prevent the SDK from confirming a complete list. Review all entries in
Device Manager before retrying. SDK failure can leave partial data. Check both paths in Android Studio
before retrying. There is no automatic undo.

| Platform | Configuration | Live evidence |
| --- | --- | --- |
| Android Emulator on Windows and macOS | AVD index files in Android user and emulator homes, including ANDROID_AVD_HOME, and the referenced .avd configuration | SDK emulator or QEMU executable with a unique AVD argument |
| Apple Simulator on macOS | User CoreSimulator device.plist records | A launchd_sim tree linked to one device ID through launcher arguments or executable paths |

Live samples use the existing foreground monitor. CPU is normalized to the
host, RAM sums resident process bytes, and Windows GPU readings depend on
available counters. A shared or unidentifiable process can leave a device
without readings. Apple boot state is a separate snapshot at inventory
refresh. No live match does not prove that a device stopped. The frontend
receives hashed matching keys and process IDs without raw launch arguments.

Choose **Measure disk usage** and expand a device to compare its allocated
bytes, logical data, snapshots and configured virtual capacity when known.
Snapshots are included in the logical total. **Show in folder** opens the
measured location. SDK system images and user-owned simulator runtimes appear
separately. System-managed Apple runtimes outside user storage can appear
with an unknown size. The SDK in IDE storage can include the same images.
Avoid adding totals from different tabs.

The scan observes exclusions, skips redirected folders and counts hard links
once, with shared images first. Allocated bytes can include shared filesystem
blocks and do not predict reclaimable space. Cancel retains the last completed
view. Device measurements stay in memory and leave the saved file scan intact.
Refresh disk usage after changing exclusions or running a device.

## Process telemetry

Expand an application group for individual processes. On Windows the VRAM
column shows dedicated allocations from GPU Process Memory counters.
Shared allocations can appear in more than one process. TCP connection
counts include established IPv4 and IPv6 sockets. Rates require active
Windows EStats counters and consecutive observations. Roomit does not
enable counters or change system settings. UDP, short-lived connections
and connections without counters can be missing. Up to 1,024 connections
are queried for rates per sample. Local traffic can be included.

On Apple silicon the local preview checks the Apple GPU driver registry
for system memory in use. This is a device-wide reading from the shared
memory pool. It cannot be attributed to individual applications. The Mac
table omits dedicated VRAM. It estimates per-process GPU time from changes
in observed command queue counters. Parallel queues may overlap. A change
in queue count, reset, missing counter or new PID prevents that sample
from being used as a normal measurement. Driver properties vary by OS.

The macOS sampler reads established TCP connections from nettop. A rate
requires two valid cumulative readings for the same process and socket.
No endpoints are exposed to the UI or to MCP. These probes run without
privilege elevation. Missing or unexpected output stays unavailable.
Physical Apple silicon validation is still pending.

See [AI insights](AI_INSIGHTS.md) for soft budgets, agent activity periods
and [Codex usage limits](AI_INSIGHTS.md#codex-usage-limits).
