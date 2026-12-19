import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, resolve } from 'node:path';
import { readProjectConfig } from './project-config.mjs';
import { parseSignCommand, requireValidSignature } from './signing.mjs';

// Tauri calls this script for every binary it signs (app exe, NSIS plugins,
// installer and uninstaller). It runs the configured tool, verifies the
// resulting Authenticode signature and records the hash of the signed main exe
// before Tauri restores the unsigned build output.
const targetArg = process.argv[2];
if (!targetArg) {
  console.error('sign-command: Pfad der zu signierenden Datei fehlt.');
  process.exit(1);
}
const targetPath = resolve(targetArg);
if (!existsSync(targetPath)) {
  console.error(`sign-command: Datei nicht gefunden: ${targetPath}`);
  process.exit(1);
}

let tool;
try {
  tool = parseSignCommand(process.env.CONVERTER_SIGN_TOOL || '');
} catch (error) {
  console.error(`sign-command: ${error instanceof Error ? error.message : String(error)}`);
  process.exit(1);
}

const args = tool.args.map((arg) => (arg === '%1' ? targetPath : arg));
const result = spawnSync(tool.cmd, args, { stdio: 'inherit', windowsHide: true });
if (result.error) {
  console.error(
    `Signierwerkzeug konnte nicht gestartet werden (${tool.cmd}): ${result.error.message}`,
  );
  process.exit(1);
}
if (result.status !== 0) {
  console.error(
    `Signierung fehlgeschlagen für ${basename(targetPath)} (Exit-Code ${result.status ?? 'unbekannt'}).`,
  );
  process.exit(result.status ?? 1);
}

try {
  const signature = requireValidSignature(targetPath, basename(targetPath));
  const mainExe = process.env.CONVERTER_SIGN_MAIN_EXE;
  if (mainExe && resolve(mainExe).toLowerCase() === targetPath.toLowerCase()) {
    const conf = readProjectConfig();
    const hash = createHash('sha256').update(readFileSync(targetPath)).digest('hex');
    writeFileSync(conf.hashManifest, `${hash}  ${conf.binaryName}.exe\n`);
  }
  console.log(`Signiert: ${basename(targetPath)} (${signature.signer})`);
} catch (error) {
  console.error(
    `Signaturprüfung nach dem Signieren fehlgeschlagen: ${error instanceof Error ? error.message : String(error)}`,
  );
  process.exit(1);
}
