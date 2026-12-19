# Converter

Converter is a free, open-source Windows app that converts files locally on your PC. There is no account, no upload, and no telemetry. The interface runs in a Tauri 2 app with a React frontend; the conversion engine is written in Rust, and FFmpeg is embedded for media conversion.

## Features

- **Local and private:** files are converted entirely on your PC. Converter itself sends no telemetry, requires no account, and opens no network connections.
- **Many file types:** images and PDFs, audio, video, text and documents (DOCX, ODT, PPTX, EPUB, and more), subtitles, and data files (JSON, YAML, XML, CSV, XLSX, and more).
- **Batch conversion:** drag and drop multiple files, see per-file progress, cancel a running batch, and choose where to save results (ask, next to the source, or a fixed folder).
- **High quality:** quality-preserving defaults, lossless options where supported, PDF page selection, and stream copy for compatible audio and video codecs.
- **No ads:** Converter shows no advertising.
- **No paid content:** every feature is free. There is no paid tier, subscription, in-app purchase, or locked content.
- **Written in Rust:** the conversion backend is implemented in Rust for the best possible performance and efficiency.

## Download

Installers are published on the [GitHub Releases page](https://github.com/knne331/converter/releases).

The first release (`v1.0.7`) is an initial unsigned build while code signing through SignPath Foundation is being prepared. Signed builds will be published after approval. The app interface itself is currently in German. See [SIGNING.md](SIGNING.md) for details and limits.

## Build

Requirements on Windows: Bun 1.4.2, Rust (stable), and the Tauri prerequisites (Microsoft C++ Build Tools, WebView2 Runtime).

```bash
bun install --frozen-lockfile
bun run typecheck
bun run package
```

`bun run package` bumps the patch version, builds the installer, copies it to `release/`, and installs the app locally. Without a signing configuration, the build stays unsigned.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

- Authors, committers and reviewers: [@knne331](https://github.com/knne331)
- Approvers: [@knne331](https://github.com/knne331)
- Privacy policy: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. Converter processes files only locally and sends no telemetry, requires no sign-in, and does not check for updates automatically. [FFmpeg](https://ffmpeg.org) is embedded as an open-source component through [ffmpeg-static](https://github.com/eugeneware/ffmpeg-static). The installer includes Microsoft's WebView2 bootstrapper; if the WebView2 Runtime is missing, the bootstrapper downloads it from Microsoft during installation (see the [Microsoft Privacy Statement](https://go.microsoft.com/fwlink/?LinkId=521839)). Converter itself opens no network connections.
- Every signing request is approved manually in SignPath. Builds run on GitHub-hosted runners in the [Windows Release (SignPath)](.github/workflows/windows-signpath.yml) workflow.

## License

Converter is licensed under the GNU General Public License v3.0 or later (GPL-3.0-or-later). The full license text is in [LICENSE](LICENSE).
