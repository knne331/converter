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
  if (!existsSync(filePath)) fail(`${label} fehlt: ${filePath}`);
}

/** Copies the app exe to the SignPath artifact directory and sets the NSIS bundle marker before signing. */
function prepareApp(outDir) {
  const config = readProjectConfig();
  requireFile(config.builtExe, 'Gebaute App-EXE');
  const bytes = Buffer.from(readFileSync(config.builtExe));
  const markerIndex = bytes.indexOf(UNK_MARKER);
  if (markerIndex === -1) {
    fail(
      `Bundle-Marker ${UNK_MARKER.toString()} fehlt in ${config.builtExe}. Die App muss mit "tauri build --no-bundle" gebaut werden.`,
    );
  }
  if (bytes.indexOf(UNK_MARKER, markerIndex + UNK_MARKER.length) !== -1) {
    fail(`Bundle-Marker ${UNK_MARKER.toString()} kommt in ${config.builtExe} mehrfach vor.`);
  }
  NSS_MARKER.copy(bytes, markerIndex);
  mkdirSync(outDir, { recursive: true });
  const outFile = join(outDir, `${config.binaryName}.exe`);
  writeFileSync(outFile, bytes);
  console.log(
    `App-EXE für SignPath vorbereitet: ${resolve(outFile)} (${bytes.length} Bytes, NSIS-Marker gesetzt, SHA-256 ${sha256(outFile)})`,
  );
}

/** Puts the SignPath-signed app exe where Tauri's bundler expects the already-built main binary. */
function placeApp(signedDir) {
  const config = readProjectConfig();
  const signedExe = join(signedDir, `${config.binaryName}.exe`);
  requireFile(signedExe, 'Signierte App-EXE');
  copyFileSync(signedExe, config.builtExe);
  console.log(
    `Signierte App-EXE eingesetzt: ${config.builtExe} (SHA-256 ${sha256(config.builtExe)})`,
  );
}

/** Checks that Tauri's NSIS bundling left the signed app exe byte-for-byte unchanged. */
function checkApp(signedDir) {
  const config = readProjectConfig();
  const signedExe = join(signedDir, `${config.binaryName}.exe`);
  requireFile(signedExe, 'Signierte App-EXE');
  requireFile(config.builtExe, 'App-EXE im Release-Ordner');
  const expectedHash = sha256(signedExe);
  const actualHash = sha256(config.builtExe);
  if (actualHash !== expectedHash) {
    fail(
      `Tauri hat die signierte App-EXE verändert (vorher ${expectedHash}, jetzt ${actualHash}). Die Signatur wäre ungültig.`,
    );
  }
  console.log(`Signierte App-EXE ist unverändert: ${actualHash}`);
}

/** Copies the newly built NSIS installer under the fixed name expected by the SignPath artifact configuration. */
function stageInstaller(outDir) {
  const config = readProjectConfig();
  if (!existsSync(config.bundleDir)) {
    fail(`NSIS-Bundle-Ordner fehlt: ${config.bundleDir}. Wurde "tauri bundle --bundles nsis" ausgeführt?`);
  }
  const matches = readdirSync(config.bundleDir).filter(
    (name) => name.startsWith(config.installerPrefix) && name.endsWith('-setup.exe'),
  );
  if (matches.length !== 1) {
    fail(
      `Erwartet genau einen NSIS-Installer (${config.installerPrefix}*-setup.exe), gefunden: ${
        matches.length > 0 ? matches.join(', ') : 'keiner'
      }.`,
    );
  }
  mkdirSync(outDir, { recursive: true });
  const outFile = join(outDir, 'converter-setup.exe');
  copyFileSync(join(config.bundleDir, matches[0]), outFile);
  console.log(`Installer für SignPath bereitgestellt: ${outFile} (von ${matches[0]})`);
}

function readVersionInfo(filePath) {
  if (process.platform !== 'win32') {
    fail('Die Metadatenprüfung mit PowerShell ist nur unter Windows verfügbar.');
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
  if (result.error) fail(`Metadatenprüfung konnte nicht gestartet werden: ${result.error.message}`);
  if (result.status !== 0) {
    const detail = (result.stderr || result.stdout || '').trim();
    fail(`Metadatenprüfung fehlgeschlagen${detail ? `: ${detail}` : ''}`);
  }
  let parsed;
  try {
    parsed = JSON.parse((result.stdout || '').replace(/^\uFEFF/, '').trim());
  } catch {
    fail('Metadatenprüfung lieferte keine gültige Antwort von PowerShell.');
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
      `${label}: Produktname ist „${info.productName || 'leer'}“, erwartet wird „${config.productName}“.`,
    );
  }
  if (info.productVersion !== config.version) {
    fail(
      `${label}: Produktversion ist „${info.productVersion || 'leer'}“, erwartet wird „${config.version}“.`,
    );
  }
  const signature = getAuthenticodeSignature(absolute);
  if (signature.status === 'NotSigned' || !signature.signer) {
    fail(`${label} ist nicht signiert: ${absolute}`);
  }
  if (policySlug === 'test-signing') {
    console.warn(
      `${label}: Test-Signatur (Signing-Policy test-signing), Status ${signature.status}; Windows vertraut dem Testzertifikat noch nicht.`,
    );
  } else {
    if (signature.status !== 'Valid') {
      const detail = signature.statusMessage ? `: ${signature.statusMessage}` : '';
      fail(`${label}: Signatur ist nicht gültig (Status ${signature.status}${detail}).`);
    }
    if (!signature.signer.toLowerCase().includes('signpath foundation')) {
      fail(
        `${label}: Herausgeber ist „${signature.signer}“, erwartet wird „SignPath Foundation“.`,
      );
    }
  }
  console.log(
    `${label}: ${absolute} | SHA-256 ${sha256(absolute)} | Signatur ${signature.status} | Herausgeber ${signature.signer}`,
  );
}

/** Verifies one signed file (metadata, signature, signer) after SignPath returns it. */
function verifySignedFile(filePath, label) {
  const config = readProjectConfig();
  const policySlug = (process.env.SIGNPATH_POLICY_SLUG || 'release-signing').trim();
  verifyFile(filePath, label, config, policySlug);
}

function verifyApp(appExe) {
  if (!appExe) fail('Aufruf: bun scripts/signpath.mjs verify-app <signierte-app-exe>');
  verifySignedFile(appExe, 'Signierte App-EXE');
}

/** Verifies the signed app exe and installer after SignPath returns them. */
function verify(appExe, installerExe) {
  if (!appExe || !installerExe) {
    fail('Aufruf: bun scripts/signpath.mjs verify <signierte-app-exe> <signierter-installer>');
  }
  verifySignedFile(appExe, 'Signierte App-EXE');
  verifySignedFile(installerExe, 'Signierter Installer');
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
    'Aufruf: bun scripts/signpath.mjs <prepare-app|place-app|check-app|stage-installer|verify-app|verify> ...',
  );
  process.exit(1);
}
try {
  commands[command]();
} catch (error) {
  console.error(`Fehler: ${error.message}`);
  process.exit(1);
}
