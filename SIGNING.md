# Windows code signing for Converter

Without signing credentials, Converter still builds unsigned. Once signing is configured, `bun run package` signs the app exe, the NSIS plugins, the installer, and the uninstaller automatically. Every signature is checked immediately afterwards with `Get-AuthenticodeSignature` (`Status: Valid`). `scripts/sign-command.mjs` records the SHA-256 hash of the signed app exe because Tauri restores the unsigned build output afterwards. `scripts/copy-release.mjs` checks the installer signature and keeps that hash manifest; `scripts/install-release.mjs` checks the installer, the installed app, and the uninstaller again and compares the SHA-256 hash of the signed app.

Credentials are never stored in the repository. They come from environment variables or CI secrets.

## Azure Artifact Signing

Prerequisites: an Artifact Signing account, a passed identity check, a certificate profile, and an Azure login or an app registration in Microsoft Entra. For companies in the EU, an organization verification path is available; individuals are limited to the USA and Canada.

```bash
export AZURE_ARTIFACT_SIGNING_ENDPOINT="https://<region>.codesigning.azure.net"
export AZURE_ARTIFACT_SIGNING_ACCOUNT="<account>"
export AZURE_ARTIFACT_SIGNING_PROFILE="<profile>"
# Optional; defaults to artifact-signing-cli on PATH:
export AZURE_ARTIFACT_SIGNING_CLI="/path/to/artifact-signing-cli"
# Authentication if no Azure CLI login is available:
export AZURE_CLIENT_ID="..."
export AZURE_TENANT_ID="..."
export AZURE_CLIENT_SECRET="..."

bun run package
```

Install the tool with `cargo install artifact-signing-cli`. It signs with the given certificate profile; the product name `Converter` is passed as the description.

## Other provider or certificate in the Windows certificate store

`CONVERTER_SIGN_COMMAND` lets you use any signing tool. The command needs the placeholder `%1` for the file to sign. A simple command is split on spaces (as with Tauri). Paths or arguments with spaces must be given as a JSON object:

```bash
# Example: signtool with a certificate from the Windows certificate store
export CONVERTER_SIGN_COMMAND='{"cmd":"C:\\Program Files (x86)\\Windows Kits\\10\\bin\\10.0.26100.0\\x64\\signtool.exe","args":["sign","/fd","sha256","/sha1","<THUMBPRINT>","/tr","http://timestamp.digicert.com","/td","sha256","%1"]}'

# Or a simple command when the tool is on PATH:
# export CONVERTER_SIGN_COMMAND="artifact-signing-cli -e https://<region>.codesigning.azure.net -a <account> -c <profile> -d Converter %1"

bun run package
```

A hardware token or the certificate provider's cloud HSM must be reachable through the Windows certificate store or its signing tool. The signature and timestamp must be valid; without a timestamp, the signature is valid only until the certificate expires.

## Optional checks

- `CONVERTER_SIGNER_NAME="<text>"`: every signature must contain this text in the publisher name (case-insensitive). Example: `SignPath Foundation` or the company name from the certificate. Setting this variable also requires a signature; unsigned builds, installers, and files are rejected.
- `CONVERTER_REQUIRE_SIGNING=1`: build and installation fail if any file is unsigned. Recommended for public release builds.

## SignPath Foundation (open source)

SignPath Foundation signs open-source projects for free, but only through GitHub Actions in a public repository. Windows then shows `SignPath Foundation` as the publisher, not `Converter`. Signing runs through the CI workflow, not through the local `signCommand` path; the local packaging path stays unsigned until SignPath approval.

Prepared in this repository:

- `LICENSE` (GPL-3.0) and `README.md` with the **Code signing policy** section (required text, roles, privacy statement including FFmpeg and the WebView2 bootstrapper).
- `.github/workflows/windows-signpath.yml`: a manually started workflow on `windows-latest`. It builds the app with `tauri build --no-bundle`, sets the NSIS bundle marker before signing (`scripts/signpath.mjs prepare-app`), lets SignPath sign the app exe, verifies the app immediately (`verify-app`), builds the installer around the signed exe with `tauri bundle --no-binary-patching --bundles nsis`, lets SignPath sign the installer, verifies both files (`verify`), and creates a new draft release for `release-signing`.
- `.signpath/artifact-configurations/app.xml` and `installer.xml`: artifact configurations with metadata checks (`product-name=Converter`, `product-version=${version}`).

The workflow makes two signing requests (app exe, then installer); each waits up to 2 hours for manual approval in SignPath. The uninstaller that the NSIS installer creates at install time stays unsigned on this path because SignPath cannot sign it afterwards. The app exe and installer are signed.

With `SIGNPATH_POLICY_SLUG=test-signing`, the workflow creates or changes **no** GitHub release; the test-signed files are available only as the `signed-windows` workflow artifact. With `release-signing`, the workflow checks before the build that the release tag `v<version>` does not exist yet (otherwise it stops so an existing release is never overwritten).

### What you need to do

1. **GitHub:** enable two-factor authentication (required by SignPath) and keep the public repository at <https://github.com/knne331/converter> up to date. `.gitignore` keeps `mini-converter/`, `node_modules/`, `out/`, `release/`, `stage/`, `signed/`, `.env*`, and `src-tauri/target/` out of the repository.
2. **Initial public release:** publish release `v<version>` (this repository uses `v1.0.7`) with the installer and release notes that include the feature description and Code signing policy. After SignPath approval for a signed release, use a new version because the workflow never overwrites an existing tag: `bun run package` bumps, for example, 1.0.7 to 1.0.8; commit and push the four version files.
3. **Application:** apply at <https://signpath.org/apply> with the repository URL. SignPath reviews the project and creates the organization and project.
4. **Set up SignPath:**
   - Add/connect GitHub.com as a trusted build system; install the SignPath GitHub App on the repository if requested.
   - Create an artifact configuration with slug `app` and paste `.signpath/artifact-configurations/app.xml`; create slug `installer` with `installer.xml`.
   - Create a CI user with the Submitter role for the signing policy and generate an API token. Use the `test-signing` policy first (test certificate), then `release-signing` (Foundation certificate, enabled after successful test signing).
5. **GitHub secrets and variables** under Settings → Secrets and variables → Actions:
   - Secret `SIGNPATH_API_TOKEN`: API token of the CI user.
   - Variable `SIGNPATH_ORGANIZATION_ID`: organization ID from SignPath (GUID).
   - Optional: `SIGNPATH_PROJECT_SLUG` (default `converter`), `SIGNPATH_POLICY_SLUG` (default `release-signing`; use `test-signing` for the first test), `SIGNPATH_APP_CONFIG` (default `app`), `SIGNPATH_INSTALLER_CONFIG` (default `installer`).
6. **Test run:** set `SIGNPATH_POLICY_SLUG` to `test-signing` and start Actions → Windows Release (SignPath) → Run workflow; approve both signing requests in SignPath. With `test-signing`, `scripts/signpath.mjs` only checks that signing happened; Windows does not trust the test certificate yet, and no GitHub release is created. The `signed-windows` workflow artifact is for inspection only. Tell SignPath that test signing worked.
7. **Signed release:** set `SIGNPATH_POLICY_SLUG` to `release-signing`, bump the version if needed (step 2), run the workflow, and approve both signing requests. The workflow checks the app exe and installer and creates a draft release `v<version>` with a short description, SHA-256, and a Code signing policy link. Review the draft and publish it.

If a request is not approved within 2 hours, the job fails and can be restarted with Run workflow. The workflow starts manually only; add `on.push.tags: ['v*']` later if releases should run on tags.

## Limits

- A signature does not remove the SmartScreen warning immediately. Windows builds reputation over several versions signed with the same certificate. EV certificates have no immediate advantage since 2024.
- Self-signed certificates are only suitable for local tests and must never be published.
- Tauri calls the sign command several times per build (app exe, NSIS plugins, installer, uninstaller). Cloud services with signing quotas must account for this.
