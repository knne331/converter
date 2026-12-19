# Converter

Converter ist eine Windows-App, die Dateien lokal auf dem eigenen PC umwandelt. Es gibt kein Konto, keine Uploads und keine Telemetrie. Die Oberfläche läuft in einer Tauri-2-App (React + Rust); FFmpeg ist für Medienumwandlungen eingebettet.

## Download

Fertige Installer stehen auf der GitHub-Releases-Seite: [Releases](../../releases).

Die veröffentlichten Windows-Installer werden über SignPath Foundation signiert. Hinweise zum Signierablauf und zu den Grenzen stehen in [SIGNING.md](SIGNING.md).

## Build

Voraussetzungen unter Windows: Bun 1.4.2, Rust (stable) und die Tauri-Voraussetzungen (Microsoft C++ Build Tools, WebView2-Runtime).

```bash
bun install --frozen-lockfile
bun run typecheck
bun run package
```

`bun run package` erhöht die Patch-Version, baut den Installer, nimmt ihn in `release/` auf und installiert die App lokal. Ohne Signierkonfiguration bleibt der Build unsigniert.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

- Authors, committers and reviewers: [@knne331](https://github.com/knne331)
- Approvers: [@knne331](https://github.com/knne331)
- Privacy policy: This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it. Converter verarbeitet Dateien ausschließlich lokal, sendet keine Telemetrie, fordert keine Anmeldung an und prüft nicht automatisch auf Updates. [FFmpeg](https://ffmpeg.org) ist als Open-Source-Komponente über [ffmpeg-static](https://github.com/eugeneware/ffmpeg-static) eingebettet. Der Installer enthält den WebView2-Bootstrapper von Microsoft; fehlt die WebView2-Runtime, lädt der Bootstrapper sie bei der Installation von Microsoft nach (siehe [Microsoft-Datenschutzerklärung](https://go.microsoft.com/fwlink/?LinkId=521839)). Converter selbst öffnet keine Netzwerkverbindungen.
- Jede Signaturanfrage wird in SignPath von Hand freigegeben. Die Builds laufen auf GitHub-gehosteten Runnern im Workflow [Windows Release (SignPath)](.github/workflows/windows-signpath.yml).

## Lizenz

Converter steht unter der GNU General Public License v3.0 oder später (GPL-3.0-or-later). Der vollständige Lizenztext steht in [LICENSE](LICENSE).
