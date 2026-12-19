import { createHash } from 'node:crypto';
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from 'node:fs';
import { join } from 'node:path';
import { readProjectConfig, root } from './project-config.mjs';
import { checkSignature } from './signing.mjs';

const conf = readProjectConfig();
const installers = existsSync(conf.bundleDir)
  ? readdirSync(conf.bundleDir).filter(
      (name) => name.startsWith(conf.installerPrefix) && name.toLowerCase().endsWith('-setup.exe'),
    )
  : [];
if (installers.length === 0) {
  console.error(
    `Kein NSIS-Installer für ${conf.productName} ${conf.version} gefunden. Zuerst "bun run package" ausführen.`,
  );
  process.exit(1);
}
const source = join(conf.bundleDir, installers.sort()[0]);
const fileName = `${conf.productName}-Setup-${conf.version}.exe`;
const target = join(conf.releaseDir, fileName);

let installerSignature;
try {
  installerSignature = checkSignature(source, 'NSIS-Installer');
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exit(1);
}
if (installerSignature) {
  // scripts/sign-command.mjs wrote the hash while Tauri had the patched app exe
  // signed, because Tauri restores the unsigned app exe after bundling.
  if (!existsSync(conf.hashManifest)) {
    console.error(
      'Signierter Installer gefunden, aber das Hash-Manifest der signierten App fehlt. Wurde der Build über scripts/build-installer.mjs gebaut?',
    );
    process.exit(1);
  }
  console.log(`Signierter Installer (${installerSignature.signer}).`);
} else {
  console.log('Hinweis: Der Installer ist nicht signiert.');
  if (!existsSync(conf.builtExe)) {
    console.error(`Gebaute App nicht gefunden: ${conf.builtExe}`);
    process.exit(1);
  }
  // Record the hash of the built exe before it is removed from the target folder,
  // so the install step can prove that the installed app is this build. Tauri's
  // NSIS installer writes the bundle type into the bundled copy (UNK -> NSS), so
  // hash the same patched bytes that the installer will extract.
  const builtBytes = Buffer.from(readFileSync(conf.builtExe));
  const placeholder = Buffer.from('TAURI_BUNDLE_TYPE_VAR_UNK');
  const nsisMarker = Buffer.from('TAURI_BUNDLE_TYPE_VAR_NSS');
  const markerIndex = builtBytes.indexOf(placeholder);
  if (markerIndex >= 0) builtBytes.set(nsisMarker, markerIndex);
  const builtHash = createHash('sha256').update(builtBytes).digest('hex');
  writeFileSync(conf.hashManifest, `${builtHash}  ${conf.binaryName}.exe\n`);
}

mkdirSync(conf.releaseDir, { recursive: true });
for (const name of readdirSync(conf.releaseDir)) {
  if (name.toLowerCase().endsWith('.exe') && name !== fileName) {
    rmSync(join(conf.releaseDir, name));
  }
}
copyFileSync(source, target);

// Only the installer is a finished deliverable; remove loose app copies left in the build cache.
rmSync(join(root, 'src-tauri', 'target', 'release', `${conf.binaryName}.exe`), { force: true });
rmSync(join(root, 'src-tauri', 'target', 'debug', `${conf.binaryName}.exe`), { force: true });
for (const profile of ['release', 'debug']) {
  const buildDir = join(root, 'src-tauri', 'target', profile, 'build', conf.binaryName);
  if (!existsSync(buildDir)) continue;
  for (const entry of readdirSync(buildDir, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const outDir = join(buildDir, entry.name, 'out');
    if (!existsSync(outDir)) continue;
    for (const file of readdirSync(outDir)) {
      if (new RegExp(`^${conf.binaryName}(?:-[0-9a-f]+)?\\.exe$`, 'i').test(file)) {
        rmSync(join(outDir, file), { force: true });
      }
    }
  }
}

const size = statSync(target).size;
console.log(`release/${fileName} written (${(size / 1024 / 1024).toFixed(1)} MB)`);
