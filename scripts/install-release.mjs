import { createHash } from 'node:crypto';
import { existsSync, readFileSync, statSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { readProjectConfig } from './project-config.mjs';
import { checkSignature, requireValidSignature } from './signing.mjs';

const conf = readProjectConfig();
const installer = conf.releaseInstaller;

if (!existsSync(installer)) {
  console.error(
    `Installer missing: release/${conf.productName}-Setup-${conf.version}.exe. Run "bun run package" first.`,
  );
  process.exit(1);
}
if (process.platform !== 'win32') {
  console.error('Automatic installation is only available on Windows.');
  process.exit(1);
}
const localAppData = process.env.LOCALAPPDATA;
if (!localAppData) {
  console.error('LOCALAPPDATA is not set; the installation directory is unknown.');
  process.exit(1);
}

let installerSignature;
try {
  installerSignature = checkSignature(installer, 'Installer');
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exit(1);
}
if (installerSignature) {
  console.log(`Installer signature is valid (${installerSignature.signer}).`);
} else {
  console.log('Note: the installer is not signed.');
}

const installDir = join(localAppData, conf.productName);
const appExe = join(installDir, `${conf.binaryName}.exe`);
const uninstaller = join(installDir, 'uninstall.exe');

function isConverterRunning() {
  const list = spawnSync('tasklist', ['/FI', `IMAGENAME eq ${conf.binaryName}.exe`, '/NH'], {
    encoding: 'utf8',
    windowsHide: true,
  });
  return Boolean(
    list.stdout &&
      new RegExp(`(?:^|\\s)${conf.binaryName}\\.exe\\s`, 'im').test(list.stdout),
  );
}

// A running installed app locks the exe, so stop it and wait until it is gone.
if (isConverterRunning()) {
  console.log(`${conf.productName} is running; closing it for the update.`);
  spawnSync('taskkill', ['/IM', `${conf.binaryName}.exe`, '/F'], {
    stdio: 'ignore',
    windowsHide: true,
  });
  let stopped = false;
  for (let attempt = 0; attempt < 25; attempt += 1) {
    await new Promise((done) => setTimeout(done, 200));
    if (!isConverterRunning()) {
      stopped = true;
      break;
    }
  }
  if (!stopped) {
    console.error(
      `${conf.productName} could not be closed; close the app and run the packaging step again.`,
    );
    process.exit(1);
  }
}

const result = spawnSync(installer, ['/S'], { stdio: 'inherit', windowsHide: true });
if (result.error) {
  console.error(`Installer could not be started: ${result.error.message}`);
  process.exit(1);
}
if (result.status !== 0) {
  console.error(`Silent installation failed (exit code ${result.status ?? 'unknown'}).`);
  process.exit(1);
}
if (!existsSync(appExe) || !existsSync(uninstaller)) {
  console.error(`Installation incomplete: ${appExe} or ${uninstaller} is missing.`);
  process.exit(1);
}

if (installerSignature) {
  try {
    const appSignature = requireValidSignature(appExe, 'Installed app');
    requireValidSignature(uninstaller, 'Uninstaller');
    console.log(`Installed app signature is valid (${appSignature.signer}).`);
    console.log('Uninstaller signature is valid.');
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exit(1);
  }
}

// Prove the installed exe is the build from this packaging run (hash written by copy-release).
if (existsSync(conf.hashManifest)) {
  const expected = readFileSync(conf.hashManifest, 'utf8').trim().split(/\s+/)[0].toLowerCase();
  const actual = createHash('sha256').update(readFileSync(appExe)).digest('hex');
  if (!expected || expected !== actual) {
    console.error(
      `Installed app does not match the build: expected ${expected || 'unknown'}, found ${actual}.`,
    );
    process.exit(1);
  }
  console.log(`Installed app build hash matches (${actual.slice(0, 12)}…).`);
} else {
  console.log('Note: no build hash manifest found; checking only the installed version.');
}

// Check that the installed app reports the product and version from tauri.conf.json.
const escapePs = (value) => value.replace(/'/g, "''");
const check = spawnSync(
  'powershell.exe',
  [
    '-NoProfile',
    '-Command',
    `$v = (Get-Item -LiteralPath '${escapePs(appExe)}').VersionInfo; if ($v.ProductName -eq '${escapePs(conf.productName)}' -and $v.FileVersion -eq '${escapePs(conf.version)}') { exit 0 } else { Write-Output ("Found: " + $v.ProductName + " " + $v.FileVersion); exit 1 }`,
  ],
  { encoding: 'utf8', windowsHide: true },
);
if (check.status !== 0) {
  console.error(`Installed version does not match ${conf.productName} ${conf.version}.`);
  if (check.stdout?.trim()) console.error(check.stdout.trim());
  process.exit(1);
}

const size = statSync(appExe).size;
console.log(
  `${conf.productName} ${conf.version} installed silently: ${appExe} (${(size / 1024 / 1024).toFixed(1)} MB)`,
);
