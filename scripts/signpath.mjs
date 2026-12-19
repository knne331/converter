import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  writeFileSync,
} from 'node:fs';
import { join, resolve } from 'node:path';
import { readProjectConfig } from './project-config.mjs';
import { getAuthenticodeSignature } from './signing.mjs';

const UNK_MARKER = Buffer.from('__TAURI_BUNDLE_TYPE_VAR_UNK', 'ascii');
const NSS_MARKER = Buffer.from('__TAURI_BUNDLE_TYPE_VAR_NSS', 'ascii');

function fail(message) {
  throw new Error(message);
}

function sha256(filePath) {
  return createHash('sha256').update(readFileSync(filePath)).digest('hex');
}

function requireFile(filePath, label) {
  if (!existsSync(filePath)) fail(`${label} missing: ${filePath}`);
}

/** Copies the app exe to the SignPath artifact directory and sets the NSIS bundle marker before signing. */
function prepareApp(outDir) {
  const config = readProjectConfig();
  requireFile(config.builtExe, 'Built app exe');
  const bytes = Buffer.from(readFileSync(config.builtExe));
  const markerIndex = bytes.indexOf(UNK_MARKER);
  if (markerIndex === -1) {
    fail(
      `Bundle marker ${UNK_MARKER.toString()} is missing in ${config.builtExe}. The app must be built with "tauri build --no-bundle".`,
    );
  }
  if (bytes.indexOf(UNK_MARKER, markerIndex + UNK_MARKER.length) !== -1) {
    fail(`Bundle marker ${UNK_MARKER.toString()} appears more than once in ${config.builtExe}.`);
  }
  NSS_MARKER.copy(bytes, markerIndex);
  mkdirSync(outDir, { recursive: true });
  const outFile = join(outDir, `${config.binaryName}.exe`);
  writeFileSync(outFile, bytes);
  console.log(
    `App exe prepared for SignPath: ${resolve(outFile)} (${bytes.length} bytes, NSIS marker set, SHA-256 ${sha256(outFile)})`,
  );
}

/** Puts the SignPath-signed app exe where Tauri's bundler expects the already-built main binary. */
function placeApp(signedDir) {
  const config = readProjectConfig();
  const signedExe = join(signedDir, `${config.binaryName}.exe`);
  requireFile(signedExe, 'Signed app exe');
  copyFileSync(signedExe, config.builtExe);
  console.log(
    `Signed app exe placed: ${config.builtExe} (SHA-256 ${sha256(config.builtExe)})`,
  );
}

/** Checks that Tauri's NSIS bundling left the signed app exe byte-for-byte unchanged. */
function checkApp(signedDir) {
  const config = readProjectConfig();
  const signedExe = join(signedDir, `${config.binaryName}.exe`);
  requireFile(signedExe, 'Signed app exe');
  requireFile(config.builtExe, 'App exe in release folder');
  const expectedHash = sha256(signedExe);
  const actualHash = sha256(config.builtExe);
  if (actualHash !== expectedHash) {
    fail(
      `Tauri modified the signed app exe (before ${expectedHash}, after ${actualHash}). The signature would be invalid.`,
    );
  }
  console.log(`Signed app exe is unchanged: ${actualHash}`);
}

/** Copies the newly built NSIS installer under the fixed name expected by the SignPath artifact configuration. */
function stageInstaller(outDir) {
  const config = readProjectConfig();
  if (!existsSync(config.bundleDir)) {
    fail(`NSIS bundle folder missing: ${config.bundleDir}. Was "tauri bundle --bundles nsis" run?`);
  }
  const matches = readdirSync(config.bundleDir).filter(
    (name) => name.startsWith(config.installerPrefix) && name.endsWith('-setup.exe'),
  );
  if (matches.length !== 1) {
    fail(
      `Expected exactly one NSIS installer (${config.installerPrefix}*-setup.exe), found: ${
        matches.length > 0 ? matches.join(', ') : 'none'
      }.`,
    );
  }
  mkdirSync(outDir, { recursive: true });
  const outFile = join(outDir, 'converter-setup.exe');
  copyFileSync(join(config.bundleDir, matches[0]), outFile);
  console.log(`Installer staged for SignPath: ${outFile} (from ${matches[0]})`);
}

function readVersionInfo(filePath) {
  if (process.platform !== 'win32') {
    fail('Version metadata check with PowerShell is only available on Windows.');
  }
  const escaped = resolve(filePath).replace(/'/g, "''");
  const script = [
    '[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;',
    "$ErrorActionPreference = 'Stop';",
    `$info = (Get-Item -LiteralPath '${escaped}').VersionInfo;`,
    "[pscustomobject]@{ ProductName = [string]$info.ProductName; ProductVersion = [string]$info.ProductVersion } | ConvertTo-Json -Compress",
  ].join(' ');
  const result = spawnSync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command', script],
    { encoding: 'utf8', windowsHide: true },
  );
  if (result.error) fail(`Version metadata check could not be started: ${result.error.message}`);
  if (result.status !== 0) {
    const detail = (result.stderr || result.stdout || '').trim();
    fail(`Version metadata check failed${detail ? `: ${detail}` : ''}`);
  }
  let parsed;
  try {
    parsed = JSON.parse((result.stdout || '').replace(/^\uFEFF/, '').trim());
  } catch {
    fail('Version metadata check returned no valid response from PowerShell.');
  }
  return {
    productName: String(parsed.ProductName || '').trim(),
    productVersion: String(parsed.ProductVersion || '').trim(),
  };
}

function verifyFile(filePath, label, config, policySlug) {
  const absolute = resolve(filePath);
  requireFile(absolute, label);
  const info = readVersionInfo(absolute);
  if (info.productName !== config.productName) {
    fail(
      `${label}: product name is "${info.productName || 'empty'}", expected "${config.productName}".`,
    );
  }
  if (info.productVersion !== config.version) {
    fail(
      `${label}: product version is "${info.productVersion || 'empty'}", expected "${config.version}".`,
    );
  }
  const signature = getAuthenticodeSignature(absolute);
  if (signature.status === 'NotSigned' || !signature.signer) {
    fail(`${label} is not signed: ${absolute}`);
  }
  if (policySlug === 'test-signing') {
    console.warn(
      `${label}: test signature (signing policy test-signing), status ${signature.status}; Windows does not trust the test certificate yet.`,
    );
  } else {
    if (signature.status !== 'Valid') {
      const detail = signature.statusMessage ? `: ${signature.statusMessage}` : '';
      fail(`${label}: signature is not valid (status ${signature.status}${detail}).`);
    }
    if (!signature.signer.toLowerCase().includes('signpath foundation')) {
      fail(
        `${label}: publisher is "${signature.signer}", expected "SignPath Foundation".`,
      );
    }
  }
  console.log(
    `${label}: ${absolute} | SHA-256 ${sha256(absolute)} | signature ${signature.status} | publisher ${signature.signer}`,
  );
}

/** Verifies one signed file (metadata, signature, signer) after SignPath returns it. */
function verifySignedFile(filePath, label) {
  const config = readProjectConfig();
  const policySlug = (process.env.SIGNPATH_POLICY_SLUG || 'release-signing').trim();
  verifyFile(filePath, label, config, policySlug);
}

function verifyApp(appExe) {
  if (!appExe) fail('Usage: bun scripts/signpath.mjs verify-app <signed-app-exe>');
  verifySignedFile(appExe, 'Signed app exe');
}

/** Verifies the signed app exe and installer after SignPath returns them. */
function verify(appExe, installerExe) {
  if (!appExe || !installerExe) {
    fail('Usage: bun scripts/signpath.mjs verify <signed-app-exe> <signed-installer>');
  }
  verifySignedFile(appExe, 'Signed app exe');
  verifySignedFile(installerExe, 'Signed installer');
}

const commands = {
  'prepare-app': () => prepareApp(resolve(process.argv[3] ?? 'stage/app')),
  'place-app': () => placeApp(resolve(process.argv[3] ?? 'signed/app')),
  'check-app': () => checkApp(resolve(process.argv[3] ?? 'signed/app')),
  'stage-installer': () => stageInstaller(resolve(process.argv[3] ?? 'stage/installer')),
  'verify-app': () => verifyApp(process.argv[3]),
  verify: () => verify(process.argv[3], process.argv[4]),
};

const command = process.argv[2];
if (!command || !(command in commands)) {
  console.error(
    'Usage: bun scripts/signpath.mjs <prepare-app|place-app|check-app|stage-installer|verify-app|verify> ...',
  );
  process.exit(1);
}
try {
  commands[command]();
} catch (error) {
  console.error(`Error: ${error.message}`);
  process.exit(1);
}
