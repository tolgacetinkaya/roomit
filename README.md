# Roomit

Roomit shows how much disk space Claude Code, Codex and other AI tools use in each local folder and lets you open it in Explorer or Finder without changing or deleting your files.

**Download 0.4.11** · [Windows installer][installer] · [Windows portable EXE][portable] · [Apple Silicon DMG (test)][dmg]

[![Roomit in 24 seconds. Discover installed tools, see which are running, find a large folder and review a package warning. Open the full video.](docs/media/roomit-tour.gif)](docs/media/roomit-tour.mp4?raw=true)

[**Watch the full video**](docs/media/roomit-tour.mp4?raw=true) · 24 seconds, silent · Sample data in 0.4.10. The screenshots below show 0.4.11.

Roomit is free and [open source](LICENSE). No account or AI API key required.

[Try a scan](#try-a-scan) · [AI workspace](#ai-workspace) · [File inspection](#file-inspection) · [Installation and updates](#installation-and-updates) · [Contribute](#contribute)

## Try a scan

Which folder accounts for most of your AI storage? In the sample below, **8 GB of the 11 GB** sits in the Codex `sessions` folder.

1. Open **My tools**, expand **Codex** or another tool you use, and choose **Scan app data**.
2. Choose **View scanned data** and select the tool in **AI storage map**. Compare the folder sizes below the map.
3. Choose **Show in folder** next to the largest folder to inspect it in Explorer or Finder.

To compare all known AI locations, choose **Scan AI data**. For a model library on another drive, use **New scan → One folder**.

## AI workspace

The last scan tells you what occupies disk space. Live activity tells you what's running now. In this example, Roomit found three tools, but only Claude Code and Codex are running. Click any screenshot for the full window. All examples use sample data.

| AI control center | My tools |
| --- | --- |
| [![Two tools running above the last storage scan of 11 GB.](docs/media/sample-control.webp)](docs/media/sample-control.webp) | [![Codex expanded to show live usage, the last scan and Scan app data.](docs/media/sample-tools.webp)](docs/media/sample-tools.webp) |
| **Which tool uses the most space?** See live activity above the saved breakdown by tool. Check the scan time before deciding to rescan. | **Which tools are installed?** Expand a desktop app or CLI to see how Roomit found it. Scan one tool at a time. Codex and Claude Code can break down chats, logs, caches and other files. |

| Live resources | AI storage map |
| --- | --- |
| [![CPU, RAM and GPU charts with Claude Code and Codex processes and device network traffic.](docs/media/sample-resources.webp)](docs/media/sample-resources.webp) | [![Codex selected in the map. Its sessions folder accounts for 8 GB, with Show in folder alongside.](docs/media/sample-storage.webp)](docs/media/sample-storage.webp) |
| **What's busy right now?** CPU and RAM samples refresh about every two seconds. Expand an app to inspect its processes. Windows can show local GPU usage for supported AI processes. Network traffic is per adapter. | **Where did the space go?** Select a tool to see its measured folders. Here, Claude Code uses 2 GB and Gemini CLI uses 1 GB alongside Codex. **Possible model copies** can compare matching files locally with SHA-256. |

Roomit recognizes known locations for tools including ChatGPT, OpenCode, Cursor, Windsurf, LM Studio, Gemini CLI, Qwen and Kimi. A tool can be running before its disk usage has been measured. [How discovery works](docs/AI_WORKSPACE.md)

## File inspection

Overview and Scan details describe the latest scan. For per-project dependency sizes, choose **New scan → One folder** and select the directory where you keep your repositories.

| Overview | Projects |
| --- | --- |
| [![Overview of the latest scan, including measured space and a breakdown of its findings.](docs/media/sample-overview.webp)](docs/media/sample-overview.webp) | [![Projects showing 3.8 GB of installed dependencies in Field-guide and 1.4 GB in Paper-lantern.](docs/media/sample-projects.webp)](docs/media/sample-projects.webp) |
| **What did the scan find?** Review the measured total and its breakdown. A later scan with matching scope and exclusions can show where storage grew. | **Which repo is holding on to dependencies?** Each project gets one `node_modules` total, largest first. See the last commit, local activity and uncommitted changes before deciding what to review. |

| Large items | Scan details |
| --- | --- |
| [![Large items with folders that meet the selected size filter.](docs/media/sample-large-items.webp)](docs/media/sample-large-items.webp) | [![Scan details showing the measurement scope and coverage of the saved scan.](docs/media/sample-scan-details.webp)](docs/media/sample-scan-details.webp) |
| **What exceeds my size limit?** Enter a minimum in GB to filter the saved scan. Switch between folders and files, then open a result in your file manager. Folder totals include their contents. | **How complete is this result?** Here, Roomit inspected 840 files and 36 folders across three locations. Check the measurement notes when a scan skips entries or stops early. |

**An old commit can belong to a new checkout.** In the Projects example, Field-guide has 3.8 GB of dependencies and meets a five-month inactivity threshold. Paper-lantern has a recent local checkout despite an older commit. Set **Inactivity threshold (months)** and select **Only show review candidates** to make that distinction in your own scan.

### Review project dependencies

Open **Projects → Choose project folder** or select **Review dependencies** on a scanned project. Roomit reads `package.json` and the npm, pnpm, Yarn or Bun lockfile.

**Check online** sends eligible package names and locked versions to npm and OSV. Expand a package to read deprecation notices, security advisories, sources and available fixes. Copy the update steps or a project-specific AI prompt. Roomit never installs upgrades for you.

### Choose what to scan

| New scan | Archive candidates |
| --- | --- |
| [![New scan with choices for known AI locations, one folder, one disk or the whole computer.](docs/media/sample-new-scan.webp)](docs/media/sample-new-scan.webp) | [![Archive candidates in Large items, showing why personal files or collections meet a size threshold.](docs/media/sample-archive.webp)](docs/media/sample-archive.webp) |
| Choose a tool, a folder, one disk or the whole computer. Save excluded folders here and cancel a scan in progress. Reopening Roomit restores the latest saved result. | Choose personal folders under **Large items → Archive candidates**. Here, 120 photos add up to 3.6 GB and exceed a 1 GB cutoff as a collection. Each result explains why it qualifies and offers **Show in folder**. |

<a id="download"></a>

## Installation and updates

| Platform | Download and first launch |
| --- | --- |
| Windows x64 | Run the [portable EXE][portable] directly, or use the [installer][installer] for a per-user installation. Both use WebView2. The executables ship without an Authenticode publisher certificate. |
| Apple Silicon · macOS 13+ | Open the [DMG][dmg], drag **Roomit** into **Applications**, eject the image and launch it from Applications. The Mac test build is ad-hoc signed and has no Apple notarization. CPU and RAM monitoring are available. [Mac first-launch guide](docs/MACOS-TESTING.md) |

**Already installed?** Roomit checks GitHub automatically. Choose **Roomit → Check for updates** for a manual check. Installing a signed update requires confirmation. Windows portable users can download the next portable EXE or approve running the installer. [Windows release and checksums][latest] · [Mac test release and checksums][mac-test]

## Privacy and measurement

The scan index stays on your device. Reported storage is the logical size of the measured files. A model you still use counts toward the total, and parent folders include their children. You decide what to keep. [Scan behavior](docs/SCANNING.md) · [Per-tool scans](docs/APP_DATA_SCANS.md) · [Resource measurements](docs/LIVE_RESOURCES.md)

## Build from source

Install Node.js 22.18+, Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). To run the version in the screenshots, use the release tag.

```sh
git clone --branch v0.4.11 https://github.com/tolgacetinkaya/roomit.git
cd roomit
npm ci
npm run tauri -- dev
```

## Contribute

Missing an AI tool? Include its name, operating system and a redacted example path in a [tool support request](https://github.com/tolgacetinkaya/roomit/issues/new?template=03_tool_support.md). [Contribution guide](CONTRIBUTING.md) · [MIT license](LICENSE) · [Tool artwork notices](src/assets/tools/LICENSE)

[portable]: https://github.com/tolgacetinkaya/roomit/releases/download/v0.4.11/Roomit-0.4.11.exe
[installer]: https://github.com/tolgacetinkaya/roomit/releases/download/v0.4.11/Roomit-0.4.11-windows-x64-setup.exe
[dmg]: https://github.com/tolgacetinkaya/roomit/releases/download/v0.4.11-macos-test.1/Roomit-0.4.11-macos-arm64.dmg
[latest]: https://github.com/tolgacetinkaya/roomit/releases/tag/v0.4.11
[mac-test]: https://github.com/tolgacetinkaya/roomit/releases/tag/v0.4.11-macos-test.1
