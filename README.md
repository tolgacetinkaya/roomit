# Roomit

[![Roomit sample scan. Each tile is one gigabyte: Ollama 36, Codex 4, Claude Code 2.](docs/media/roomit-cover.webp)](#try-a-scan)

See where your AI tools store models, chats and caches on your computer. Roomit is an open-source disk usage analyzer for Windows and Apple Silicon Mac. Inspect a tool’s local folders, open a result in Explorer or Finder, or check how much RAM a running app holds.

**Get Roomit 0.4.9** · [Windows portable EXE][portable] · [Windows installer][installer] · [Apple Silicon DMG][dmg]

[Try a scan](#try-a-scan) · [AI workspace](#ai-workspace) · [File inspection](#file-inspection) · [Installation and updates](#installation-and-updates) · [Build from source](#build-from-source)

## Try a scan

In the example above, **Ollama accounts for 36 GB**. Codex and Claude Code account for the remaining 6 GB. You can follow the same trail on your machine, starting with a single tool.

1. Open **My tools**, find an app or CLI you use, and choose **Scan app data**. Roomit checks the tool’s known local folders.
2. Choose **View scanned data**. Select the tool in **AI storage map** to see the measured folders and their sizes.
3. Choose **Show in folder** to inspect a location. Your files stay in place.

For a model library on another drive, choose **New scan → One folder** and select that library. To compare all supported tools’ known locations, choose **Scan AI data**.

## AI workspace

The four views answer different questions about the same machine. Click any screenshot in the tour to open its full 1400 × 960 window. All examples use fictional data in Roomit 0.4.9’s light theme.

| AI control center | My tools |
| --- | --- |
| [![AI control center with a summary of measured AI storage and running tools.](docs/media/sample-control.webp)](docs/media/sample-control.webp) | [![My tools with running Codex and Ollama cards and a detected Claude Code installation.](docs/media/sample-tools.webp)](docs/media/sample-tools.webp) |
| **Where should I start?** See how much AI data the latest scan measured, which tool occupies the most space and which tools are running. | **Which tools are on this machine?** See desktop and CLI tools together. Scan one tool from its card. Codex and Claude Code can break their measured storage into chats, logs, cache and other files. |

| Live resources | AI storage map |
| --- | --- |
| [![Live CPU and RAM charts, local AI GPU activity and expandable groups of running apps.](docs/media/sample-resources.webp)](docs/media/sample-resources.webp) | [![Ollama selected in the storage map, with a 36 GB models folder and a Show in folder button.](docs/media/sample-storage.webp)](docs/media/sample-storage.webp) |
| **What is busy right now?** CPU and RAM update about every two seconds. Expand an app to see its processes. Windows also reports supported local AI GPU activity. Network throughput is shown per adapter. | **Which folder explains that number?** Select a tool in the map or legend. The folders below it account for the measured size. If two model files look alike, **Possible model copies** can compare their contents locally with SHA-256. |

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

### Choose what to scan

To review JavaScript dependencies in a local build, open **Projects → Choose project folder** and select a repository or the folder containing its lockfile. You can also select **Review dependencies** on a discovered project. Roomit looks for a lockfile alongside `package.json` and offers a choice when it finds multiple projects. **Check online** sends eligible package names and locked versions to npm and OSV. Findings include the publisher's deprecation reason or a known security advisory, with a reported fix when available. Copy the update steps or a project-specific AI prompt to review the changes yourself.

| New scan | Archive candidates |
| --- | --- |
| [![New scan with choices for known AI locations, one folder, one disk or the whole computer.](docs/media/sample-new-scan.webp)](docs/media/sample-new-scan.webp) | [![Archive candidates in Large items, showing why personal files or collections meet a size threshold.](docs/media/sample-archive.webp)](docs/media/sample-archive.webp) |
| Choose a tool, a folder, one disk or the whole computer. Save excluded folders here and cancel a scan in progress. Reopening Roomit restores the latest saved result. | Choose personal folders under **Large items → Archive candidates**. Here, 120 photos add up to 3.6 GB and exceed a 1 GB cutoff as a collection. Each result explains why it qualifies and offers **Show in folder**. |

## Installation and updates

| Platform | Download and first launch |
| --- | --- |
| Windows x64 | Run the [portable EXE][portable] directly, or use the [installer][installer] for a per-user installation. Both use WebView2. The executables ship without an Authenticode publisher certificate. |
| Apple Silicon · macOS 13+ | Open the [DMG][dmg], drag **Roomit** into **Applications**, eject the image and launch it from Applications. The Mac test build is ad-hoc signed and has no Apple notarization. CPU and RAM monitoring are available. [Mac first-launch guide](docs/MACOS-TESTING.md) |

**Already installed?** Roomit checks GitHub automatically. Choose **Roomit → Check for updates** for a manual check. Installing a signed update requires confirmation. Windows portable users can download the next portable EXE or approve running the installer. [Latest release and checksums][latest]

## Privacy and measurement

Roomit needs no account or AI API key. The scan index stays on your device. Reported storage is the logical size of the measured files. A model you still use counts toward the total, and parent folders include their children. You decide what to keep. [Scan behavior](docs/SCANNING.md) · [Per-tool scans](docs/APP_DATA_SCANS.md) · [Resource measurements](docs/LIVE_RESOURCES.md)

## Build from source

Install Node.js 22.18+, Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). To run the version in the screenshots, use the release tag.

```sh
git clone --branch v0.4.9 https://github.com/tolgacetinkaya/roomit.git
cd roomit
npm ci
npm run tauri -- dev
```

Missing an AI tool? Include its name, operating system and a redacted example path in a [tool support request](https://github.com/tolgacetinkaya/roomit/issues/new?template=03_tool_support.md). [Contribution guide](CONTRIBUTING.md) · [MIT license](LICENSE) · [Tool artwork notices](src/assets/tools/LICENSE)

[portable]: https://github.com/tolgacetinkaya/roomit/releases/download/v0.4.9/Roomit-0.4.9.exe
[installer]: https://github.com/tolgacetinkaya/roomit/releases/download/v0.4.9/Roomit-0.4.9-windows-x64-setup.exe
[dmg]: https://github.com/tolgacetinkaya/roomit/releases/download/v0.4.9/Roomit-0.4.9-macos-arm64.dmg
[latest]: https://github.com/tolgacetinkaya/roomit/releases/latest
