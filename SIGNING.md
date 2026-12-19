# Windows-Signierung für Converter

Converter baut ohne Zugangsdaten weiterhin unsigniert. Sobald eine Signierung konfiguriert ist, signiert `bun run package` automatisch die App-EXE, die NSIS-Plugins, den Installer und den Deinstaller. Jede Signatur wird direkt danach mit `Get-AuthenticodeSignature` geprüft (`Status: Valid`). `scripts/sign-command.mjs` schreibt dabei den SHA-256-Hash der signierten App-EXE, weil Tauri die unsignierte Build-Ausgabe danach wiederherstellt. `scripts/copy-release.mjs` prüft die Installer-Signatur und bewahrt dieses Hash-Manifest; `scripts/install-release.mjs` prüft Installer, installierte App und Deinstallationsprogramm erneut und vergleicht den SHA-256-Hash der signierten App.

Die Zugangsdaten werden nie im Repository gespeichert. Sie kommen aus Umgebungsvariablen oder CI-Secrets.

## Azure Artifact Signing

Voraussetzungen: Artifact-Signing-Konto, bestandene Identitätsprüfung, Zertifikatsprofil und ein Azure-Login oder ein App-Eintrag in Microsoft Entra. Für Firmen in der EU ist der Weg über eine Organisationsprüfung möglich; Einzelpersonen sind auf USA/Kanada begrenzt.

```bash
export AZURE_ARTIFACT_SIGNING_ENDPOINT="https://<region>.codesigning.azure.net"
export AZURE_ARTIFACT_SIGNING_ACCOUNT="<konto>"
export AZURE_ARTIFACT_SIGNING_PROFILE="<profil>"
# Optional, Standard ist artifact-signing-cli im PATH:
export AZURE_ARTIFACT_SIGNING_CLI="/pfad/zu/artifact-signing-cli"
# Authentifizierung, falls kein az-Login vorhanden ist:
export AZURE_CLIENT_ID="..."
export AZURE_TENANT_ID="..."
export AZURE_CLIENT_SECRET="..."

bun run package
```

Das Werkzeug `artifact-signing-cli` wird mit `cargo install artifact-signing-cli` installiert. Es signiert mit dem übergebenen Zertifikatsprofil; der Produktname `Converter` wird als Beschreibung mitgegeben.

## Anderer Anbieter oder Zertifikat im Windows-Speicher

Mit `CONVERTER_SIGN_COMMAND` lässt sich jedes Signierwerkzeug verwenden. Der Befehl braucht den Platzhalter `%1` für die zu signierende Datei. Ein einfacher Befehl wird an Leerzeichen getrennt (wie bei Tauri). Pfade oder Argumente mit Leerzeichen müssen als JSON-Objekt angegeben werden:

```bash
# Beispiel: signtool mit Zertifikat aus dem Windows-Zertifikatsspeicher
export CONVERTER_SIGN_COMMAND='{"cmd":"C:\\Program Files (x86)\\Windows Kits\\10\\bin\\10.0.26100.0\\x64\\signtool.exe","args":["sign","/fd","sha256","/sha1","<THUMBPRINT>","/tr","http://timestamp.digicert.com","/td","sha256","%1"]}'

# Oder als einfacher Befehl, wenn das Werkzeug im PATH liegt:
# export CONVERTER_SIGN_COMMAND="artifact-signing-cli -e https://<region>.codesigning.azure.net -a <konto> -c <profil> -d Converter %1"

bun run package
```

Ein Hardware-Token oder ein Cloud-HSM des Zertifikatanbieters muss im Windows-Zertifikatsspeicher bzw. über dessen Signierwerkzeug erreichbar sein. Signatur und Zeitstempel müssen gültig sein; fehlt der Zeitstempel, bleibt die Signatur nur bis zum Ablauf des Zertifikats gültig.

## Optionale Prüfungen

- `CONVERTER_SIGNER_NAME="<Text>"`: Jede Signatur muss diesen Text im Herausgebernamen enthalten (Groß-/Kleinschreibung egal). Beispiel: `SignPath Foundation` oder der Firmenname aus dem Zertifikat. Das Setzen dieser Variable verlangt automatisch eine Signatur; unsignierte Builds, Installer und Dateien werden abgelehnt.
- `CONVERTER_REQUIRE_SIGNING=1`: Build und Installation brechen ab, wenn eine Datei unsigniert ist. Für öffentliche Release-Builds empfohlen.

## SignPath Foundation (Open Source)

SignPath Foundation signiert Open-Source-Projekte kostenlos, aber nur über GitHub Actions in einem öffentlichen Repository. Windows zeigt dann `SignPath Foundation` als Herausgeber, nicht `Converter`. Die Signierung läuft über den CI-Workflow, nicht über den lokalen `signCommand`-Weg; der lokale Paketweg bleibt bis zur SignPath-Freigabe unsigniert.

Vorbereitet:

- `LICENSE` (GPL-3.0) und `README.md` mit dem Abschnitt **Code signing policy** (Pflichttext, Rollen, Privacy-Satz inkl. FFmpeg und WebView2-Bootstrapper).
- `.github/workflows/windows-signpath.yml`: manuell startbarer Workflow auf `windows-latest`. Er baut die App mit `tauri build --no-bundle`, setzt vor der Signatur den NSIS-Bundle-Marker (`scripts/signpath.mjs prepare-app`), lässt die App-EXE von SignPath signieren, prüft die App-Signatur sofort (`verify-app`), baut mit `tauri bundle --no-binary-patching --bundles nsis` den Installer um die signierte EXE, lässt den Installer signieren, prüft beide Signaturen (`verify`) und legt bei `release-signing` einen neuen Draft-Release an.
- `.signpath/artifact-configurations/app.xml` und `installer.xml`: Artefaktkonfigurationen mit Metadatenprüfung (`product-name=Converter`, `product-version=${version}`).

Der Workflow stellt zwei Signaturanfragen (App-EXE, dann Installer); jede wartet bis zu 2 Stunden auf eine manuelle Freigabe in SignPath. Der Deinstaller, den der NSIS-Installer erst bei der Installation erzeugt, bleibt bei diesem Weg unsigniert, weil SignPath ihn nicht nachträglich signieren kann. App-EXE und Installer sind signiert.

Bei `SIGNPATH_POLICY_SLUG=test-signing` wird **kein** GitHub-Release angelegt oder geändert; die test-signierten Dateien bleiben nur als Workflow-Artefakt `signed-windows` verfügbar. Bei `release-signing` prüft der Workflow vor dem Build, dass der Release-Tag `v<version>` noch nicht existiert (sonst bricht er ab, damit kein bestehender Release überschrieben wird).

### Was du selbst tun musst

1. **GitHub vorbereiten:** Zwei-Faktor-Authentifizierung aktivieren, ein öffentliches Repository anlegen und den Projektstand pushen. `.gitignore` hält `mini-converter/`, `node_modules/`, `out/`, `release/` und `src-tauri/target/` aus dem Repository. Das Handle `@knne331` in `README.md` bei Bedarf an das Repo-Konto anpassen.
2. **Öffentliche Erstveröffentlichung:** Ein Release `v<version>` (z. B. `v1.0.7`) mit dem vorhandenen Installer und Release-Hinweisen anlegen; die Hinweise müssen Kurzbeschreibung und Code signing policy nennen (Pflichttext und Link zum README-Abschnitt). Nach der SignPath-Freigabe für den signierten Release eine neue Version verwenden, weil der Workflow `v<version>` nicht überschreibt: `bun run package` erhöht z. B. 1.0.7 → 1.0.8, danach die vier Versionsdateien committen und pushen.
3. **Bewerbung:** Auf <https://signpath.org/apply> mit der Repository-URL bewerben. SignPath prüft das Projekt und richtet Organisation und Projekt ein.
4. **In SignPath einrichten:**
   - GitHub.com als Trusted Build System hinzufügen/verbinden; falls verlangt, die SignPath-GitHub-App auf dem Repository installieren.
   - Artifact Configuration mit Slug `app` anlegen und `.signpath/artifact-configurations/app.xml` einfügen; ebenso Slug `installer` mit `installer.xml`.
   - CI-Benutzer mit Rolle Submitter für die Signing-Policy anlegen und einen API-Token erzeugen. Zuerst die Policy `test-signing` (Testzertifikat) verwenden, danach `release-signing` (Foundation-Zertifikat, wird nach bestandener Testsignierung freigeschaltet).
5. **GitHub-Secrets und -Variablen** unter Settings → Secrets and variables → Actions anlegen:
   - Secret `SIGNPATH_API_TOKEN`: API-Token des CI-Benutzers.
   - Variable `SIGNPATH_ORGANIZATION_ID`: Organisations-ID aus SignPath (GUID).
   - Optional: `SIGNPATH_PROJECT_SLUG` (Standard `converter`), `SIGNPATH_POLICY_SLUG` (Standard `release-signing`; für den ersten Test `test-signing`), `SIGNPATH_APP_CONFIG` (Standard `app`), `SIGNPATH_INSTALLER_CONFIG` (Standard `installer`).
6. **Testlauf:** `SIGNPATH_POLICY_SLUG` auf `test-signing` setzen und Actions → Windows Release (SignPath) → Run workflow starten; beide Signaturanfragen in SignPath freigeben. Bei `test-signing` prüft `scripts/signpath.mjs` nur, dass signiert wurde; Windows vertraut dem Testzertifikat noch nicht, und es entsteht kein GitHub-Release. Das Workflow-Artefakt `signed-windows` dient nur zur Kontrolle. Melde SignPath, dass die Testsignierung geklappt hat.
7. **Signierter Release:** `SIGNPATH_POLICY_SLUG` auf `release-signing` setzen, bei Bedarf die Version erhöhen (Schritt 2), den Workflow starten und beide Signaturanfragen freigeben. Der Workflow prüft App-EXE und Installer und legt einen Draft-Release `v<version>` mit Kurzbeschreibung, SHA-256 und Code-signing-policy-Link an. Draft prüfen und veröffentlichen.

Wenn eine Anfrage nicht innerhalb von 2 Stunden freigegeben wird, bricht der Job ab und kann mit Run workflow erneut gestartet werden. Der Workflow startet nur manuell; für Releases bei Tags kann später `on.push.tags: ['v*']` ergänzt werden.

## Grenzen

- Eine Signatur beseitigt die SmartScreen-Warnung nicht sofort. Windows baut Vertrauen über mehrere Versionen mit derselben Signatur auf. EV-Zertifikate haben seit 2024 keinen sofortigen Vorteil mehr.
- Selbstsignierte Zertifikate sind nur für lokale Tests geeignet und dürfen nicht veröffentlicht werden.
- Tauri ruft den Signierbefehl mehrfach pro Build auf (App-EXE, NSIS-Plugins, Installer, Deinstaller). Cloud-Dienste mit Signaturkontingent müssen das berücksichtigen.
