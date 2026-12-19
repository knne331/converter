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
    `Installer fehlt: release/${conf.productName}-Setup-${conf.version}.exe. Zuerst "bun run package" ausführen.`,
  );
  process.exit(1);
}
if (process.platform !== 'win32') {
  console.error('Die automatische Installation läuft nur unter Windows.');
  process.exit(1);
}
const localAppData = process.env.LOCALAPPDATA;
if (!localAppData) {
  console.error('LOCALAPPDATA ist nicht gesetzt; das Installationsziel ist unbekannt.');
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
  console.log(`Installer-Signatur gültig (${installerSignature.signer}).`);
} else {
  console.log('Hinweis: Der Installer ist nicht signiert.');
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
  console.log(`${conf.productName} läuft; wird für die Neuinstallation beendet.`);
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
      `${conf.productName} konnte nicht beendet werden; bitte die App schließen und erneut paketieren.`,
    );
    process.exit(1);
  }
}

const result = spawnSync(installer, ['/S'], { stdio: 'inherit', windowsHide: true });
if (result.error) {
  console.error(`Installer konnte nicht gestartet werden: ${result.error.message}`);
  process.exit(1);
}
if (result.status !== 0) {
  console.error(`Stille Installation fehlgeschlagen (Exit-Code ${result.status ?? 'unbekannt'}).`);
  process.exit(1);
}
if (!existsSync(appExe) || !existsSync(uninstaller)) {
  console.error(`Installation unvollständig: ${appExe} oder ${uninstaller} fehlt.`);
  process.exit(1);
}

if (installerSignature) {
  try {
    const appSignature = requireValidSignature(appExe, 'Installierte App');
    requireValidSignature(uninstaller, 'Deinstallationsprogramm');
    console.log(`Signatur der installierten App gültig (${appSignature.signer}).`);
    console.log('Signatur des Deinstallationsprogramms gültig.');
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
      `Installierte App passt nicht zum Build: erwartet ${expected || 'unbekannt'}, gefunden ${actual}.`,
    );
    process.exit(1);
  }
  console.log(`Build-Hash der installierten App stimmt (${actual.slice(0, 12)}…).`);
} else {
  console.log('Hinweis: Kein Build-Hash-Manifest gefunden; installierte Version wird nur geprüft.');
}

// Check that the installed app reports the product and version from tauri.conf.json.
const escapePs = (value) => value.replace(/'/g, "''");
const check = spawnSync(
  'powershell.exe',
  [
    '-NoProfile',
    '-Command',
    `$v = (Get-Item -LiteralPath '${escapePs(appExe)}').VersionInfo; if ($v.ProductName -eq '${escapePs(conf.productName)}' -and $v.FileVersion -eq '${escapePs(conf.version)}') { exit 0 } else { Write-Output ("Gefunden: " + $v.ProductName + " " + $v.FileVersion); exit 1 }`,
  ],
  { encoding: 'utf8', windowsHide: true },
);
if (check.status !== 0) {
  console.error(`Installierte Version passt nicht zu ${conf.productName} ${conf.version}.`);
  if (check.stdout?.trim()) console.error(check.stdout.trim());
  process.exit(1);
}

const size = statSync(appExe).size;
console.log(
  `${conf.productName} ${conf.version} still installiert: ${appExe} (${(size / 1024 / 1024).toFixed(1)} MB)`,
);
