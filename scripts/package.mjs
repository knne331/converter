import { spawnSync } from 'node:child_process';
import {
  bumpVersionFiles,
  restoreVersionFiles,
  root,
  snapshotVersionFiles,
} from './project-config.mjs';

function run(label, args) {
  const result = spawnSync(args[0], args.slice(1), {
    cwd: root,
    stdio: 'inherit',
    windowsHide: true,
  });
  if (result.error) {
    throw new Error(`${label} konnte nicht gestartet werden: ${result.error.message}`);
  }
  if (result.status !== 0) {
    const error = new Error(`${label} fehlgeschlagen (Exit-Code ${result.status ?? 'unbekannt'}).`);
    error.exitCode = result.status ?? 1;
    throw error;
  }
}

let snapshot;
let previousVersion = '';

try {
  snapshot = snapshotVersionFiles();
  const bumped = bumpVersionFiles();
  previousVersion = bumped.previous;
  console.log(`Version ${bumped.previous} → ${bumped.next}`);

  run('Installer-Build', [process.execPath, 'run', 'build:installer:raw']);
  run('Release-Kopie', [process.execPath, 'scripts/copy-release.mjs']);
  run('Installation', [process.execPath, 'scripts/install-release.mjs']);
} catch (error) {
  if (snapshot) {
    restoreVersionFiles(snapshot);
    if (previousVersion) console.error(`Version bleibt ${previousVersion}.`);
  }
  console.error(error instanceof Error ? error.message : String(error));
  const exitCode =
    error && typeof error === 'object' && typeof error.exitCode === 'number' ? error.exitCode : 1;
  process.exit(exitCode);
}
