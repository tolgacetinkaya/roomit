# Apple Silicon Mac test build

This experimental build targets Apple Silicon (M1 and newer, including M4),
macOS 13 or later. Intel Macs are not included. No developer tools or Rosetta
are needed to run it.

1. Unzip the **Roomit-macos-arm64-test** artifact and open the versioned DMG, or use the DMG directly if supplied separately.
2. In the disk image, drag **Roomit** to **Applications**.
3. Eject the disk image and open **Applications → Roomit**.

The test app has an ad-hoc code signature, not an Apple Developer ID signature
or Apple notarization. macOS may block the first launch. After attempting to
open it, use **System Settings → Privacy & Security → Open Anyway** for Roomit
if macOS offers that option and you trust this download. Do not disable
Gatekeeper globally. If macOS still blocks it, share the exact message.

## Updates

Roomit checks for Mac updates five seconds after launch and every six hours
while open and visible. **Roomit → Check for updates** checks immediately.
Only newer, published Mac packages from the `macos-updates` feed are offered.
**Review update… → Install and restart** is required before installation;
an automatic check never installs silently. Keep the app in Applications,
not on the read-only disk image. Updates preserve saved scans and exclusions.

Updater packages are verified using Roomit's existing signing public key.
This signature is separate from Apple notarization. Future Mac builds must be
published to the Mac feed; a Git push or Windows-only release is not an update.

## Please test

- Launch, window controls, sidebar and folder picker.
- Discovery of installed AI apps and CLI tools; tell us any missing tools.
- Live CPU/RAM, grouped processes and charts. With an active Metal workload
  check whether GPU queue time becomes available after two samples. Compare
  the device-wide shared GPU reading with the driver counters. A missing
  reading must remain unavailable. The Mac table omits dedicated VRAM.
- During an existing transfer, expand an app with a persistent TCP connection
  and compare its observed rates against nettop. Pause, resume, then check for
  stale rates or spikes after closing the connection.
- Save a small soft RAM budget for a running AI tool and check its status.
  Enable only the separate budget permission on a disposable profile and
  verify that MCP cannot read full resource data. Revoke and retry.
- One AI app's data scan, folder sizes, exclusions, progress and cancellation.
- In **AI storage map**, scan **AI locations** first. Next, scan a separate
  **Selected folder**. Switch back and forth after restarting Roomit and check
  that scope, start time, duration and sizes belong to the correct scan.
  Expand any partial result to inspect skipped links or read errors.
- Check **Show in folder** in Finder. In **Large items** and **Scan details**,
  look for the last scan time even if files changed after the scan.
- Compare **Allocated on disk** and **Logical size** for a folder containing
  a sparse image. Check the counts under **Read errors** on a partial scan.
  Pre-0.5.5 results need a rescan for allocation. Skip protected folders if
  you do not intend to share them with Roomit.
- Launch Roomit from Applications and compare the CLI status under **My tools**
  with **Live resources → Limits**. Try a signed-in CLI and a desktop-only
  installation. Discovery checks known native installs including user app
  bundles, Homebrew, NVM, Volta and Bun. Shell aliases, scripts and arbitrary
  PATH entries do not authorize launching a binary. A running desktop app
  alone cannot confirm CLI access. Check for a timestamp or a specific error.
- Compare **Apps** RAM with a simultaneous Activity Monitor sample. Record
  physical memory, used memory, cache and swap separately. Check that the
  chart percentage follows the card and **Est. remaining** is total minus used.
- In **Virtual devices**, check both Android and Apple live matches appear
  above idle entries. Expand an idle simulator, scroll until it is near the
  top, let scrolling settle and wait for three samples. Check the same row
  stays in view. Repeat while paused, with a running device expanded and at
  a narrow window width. Check that a change to another device's running
  status preserves the expanded row and keyboard focus.
- If Android SDK Command-line Tools and a JDK are installed, preview an idle
  test AVD and cancel. For a blocked preview, record the failed checkpoint
  and SDK message without private paths. An unloaded AVD can still appear
  in SDK output with a matching ID and path. Keep removal blocked in that
  case. Do not confirm deletion. Apple simulators are read-only.
- Minimize the main window, then choose **Roomit → Check for Updates…** next
  to the Apple menu. The window should return and show either the installed
  version or an available update with **Review update…**.

Scans inspect filesystem metadata and do not delete files. macOS access-denied
locations are skipped/reported; only grant access to folders you intend to scan.
The runner's native tests and launch smoke test do not establish interactive
MacBook acceptance or prove a real update installation. Please include your
macOS version, app version and steps with any failure; redact personal paths.
