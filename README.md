# Roomit

Find out how much disk space your AI tools use and which folders account for it. Roomit is an open-source desktop app for Windows and Apple Silicon Mac. It can take you from a large Ollama model library or a growing Claude Code history straight to its location in Explorer or Finder. Scans run locally and leave your files in place.

**Download 0.4.9** · [Windows portable EXE][portable] · [Windows installer][installer] · [Apple Silicon DMG][dmg]

[Latest release and checksums][latest] · [Installation and updates](#installation-and-updates)

[![Roomit's AI storage map with a selected tool and its measured folders.](docs/media/sample-storage.webp)](docs/media/sample-storage.webp)

**Ollama accounts for 36 GB of the 42 GB scanned.** Selecting Ollama shows its models folder below the map. **Show in folder** opens that location. All four screenshots show Roomit 0.4.9 in the light theme with fictional data.

## Scan one AI tool first

1. Open **My tools** and find a desktop app or CLI you use, such as Ollama, Codex, Claude Code or LM Studio.
2. Select **Scan app data** on its card. Roomit measures that tool’s known local data folders. For a model library you keep on another drive, choose **New scan → One folder**.
3. Select **View scanned data**. In **AI storage map**, pick a tool to see its folders and their sizes. **Show in folder** opens the location so you can inspect the files yourself.

To compare tools, choose **Scan AI data**. Codex and Claude Code also break their measured data into chats, logs, cache and other files. The totals are logical file sizes. A 30 GB model you use every day still shows up as 30 GB.

<details>
<summary>See how desktop and CLI tools appear in My tools</summary>

[![My tools shows Codex and Ollama running alongside a detected Claude Code installation.](docs/media/sample-tools.webp)](docs/media/sample-tools.webp)

Running processes and measured storage appear separately. A CLI can keep several gigabytes of data after you quit it. Roomit also recognizes known installations and data folders for tools such as OpenCode, Cursor, ChatGPT, Gemini CLI, Qwen and Kimi.

</details>

## Find projects with large dependency folders

Scan the folder where you keep your repositories, then open **Projects**. Each project shows a single `node_modules` total alongside its Git status. The projects with the largest dependency folders appear first.

Set **Inactivity threshold (months)** to your review period, then select **Only show review candidates**. In the example below, Field-guide has 3.8 GB of dependencies and meets the five-month threshold. Paper-lantern has an old commit and a recent local checkout. Roomit treats that checkout as recent activity. Open workspaces and uncommitted changes have their own labels. When there’s too little evidence, you’ll see **Activity uncertain**.

[![Projects view with per-project dependency sizes and local activity evidence.](docs/media/sample-projects.webp)](docs/media/sample-projects.webp)

## What is running right now?

Open **Live resources** to see device CPU and RAM sampled about every two seconds. Expand an AI or development app to inspect its processes. On Windows, the GPU chart covers recognized local AI processes. Network throughput belongs to the selected adapter. You can open this view before running a disk scan.

[![Live resources with device charts and a ranked list of running apps.](docs/media/sample-resources.webp)](docs/media/sample-resources.webp)

## Other ways to inspect a scan

| When you want to… | Where to look |
| --- | --- |
| Find large files or folders on one disk | **Large items** lets you change the minimum size in GB against the saved scan. |
| Review photos, installers or archives for external storage | **Large items → Archive candidates** scans the personal folders you select and explains which files or collections meet your threshold. |
| Check whether two model files match | **Possible model copies** groups candidates by size. Select **Verify contents (SHA-256)** to compare their contents locally. |
| Understand a partial result | **Scan details** shows which locations were measured or skipped. The latest scan and exclusions persist when you close Roomit. |

## Installation and updates

- **Windows x64.** Run the [portable EXE][portable] directly or use the [installer][installer] for a per-user installation. Both use WebView2. When updating from a portable copy, you can download the new portable EXE or approve installation. Windows executables ship without an Authenticode publisher certificate.
- **Apple Silicon, macOS 13 or later.** Open the [DMG][dmg], drag **Roomit** into **Applications**, eject the image and launch Roomit from Applications. The Mac test build is ad-hoc signed and has no Apple notarization. GPU readings are unavailable on macOS. [Mac first-launch guide](docs/MACOS-TESTING.md)
- **Already installed?** Open **Roomit → Check for updates**. Roomit also checks GitHub automatically and asks for confirmation before installing a signed update.

## Privacy and contributing

Roomit needs no account or AI API key. The scan index stays on your device. GitHub handles update checks and downloads. When reporting a detection issue, include the tool name, operating system and a redacted example path. [Request support for a tool](https://github.com/tolgacetinkaya/roomit/issues/new?template=03_tool_support.md) · [Contribution guide](CONTRIBUTING.md)

Building from source requires Node.js 22.18+, Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). To run the version shown above, use the release tag.

```sh
git clone --branch v0.4.9 https://github.com/tolgacetinkaya/roomit.git
cd roomit
npm ci
npm run tauri -- dev
```

[AI tool discovery](docs/AI_WORKSPACE.md) · [Scan behavior](docs/SCANNING.md) · [Resource measurements](docs/LIVE_RESOURCES.md) · [MIT license](LICENSE) · [Tool artwork notices](src/assets/tools/LICENSE)

[portable]: https://github.com/tolgacetinkaya/roomit/releases/download/v0.4.9/Roomit-0.4.9.exe
[installer]: https://github.com/tolgacetinkaya/roomit/releases/download/v0.4.9/Roomit-0.4.9-windows-x64-setup.exe
[dmg]: https://github.com/tolgacetinkaya/roomit/releases/download/v0.4.9/Roomit-0.4.9-macos-arm64.dmg
[latest]: https://github.com/tolgacetinkaya/roomit/releases/latest
