import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { readProjectConfig, root } from './project-config.mjs';
import { isSigningRequired, resolveSigningConfig } from './signing.mjs';

function run(label, args, env) {
  const result = spawnSync(args[0], args.slice(1), {
    cwd: root,
    env,
    stdio: 'inherit',
    windowsHide: true,
  });
  if (result.error) {
    throw new Error(`${label} could not be started: ${result.error.message}`);
  }
  if (result.status !== 0) {
    throw new Error(`${label} failed (exit code ${result.status ?? 'unknown'}).`);
  }
}

const conf = readProjectConfig();
let signing;
try {
  signing = resolveSigningConfig();
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  console.error('See SIGNING.md for the required environment variables.');
  process.exit(1);
}
if (!signing && isSigningRequired()) {
  console.error(
    'Signing is required (CONVERTER_SIGNER_NAME or CONVERTER_REQUIRE_SIGNING=1), but no signing configuration is set.',
  );
  console.error(
    'Set CONVERTER_SIGN_COMMAND or the AZURE_ARTIFACT_SIGNING_* variables; see SIGNING.md.',
  );
  process.exit(1);
}

const childEnv = { ...process.env };
let tempDir = null;
try {
  let overlayPath = null;
  if (signing) {
    tempDir = mkdtempSync(join(tmpdir(), 'converter-signing-'));
    overlayPath = join(tempDir, 'tauri.signing.json');
    const overlay = {
      bundle: {
        windows: {
          signCommand: {
            cmd: process.execPath,
            args: [join(root, 'scripts', 'sign-command.mjs'), '%1'],
          },
        },
      },
    };
    writeFileSync(overlayPath, JSON.stringify(overlay, null, 2));
    childEnv.CONVERTER_SIGN_TOOL = JSON.stringify(signing.command);
    childEnv.CONVERTER_SIGN_MAIN_EXE = conf.builtExe;
    rmSync(conf.hashManifest, { force: true });
    console.log(`Code signing enabled (${signing.provider}): ${signing.command.cmd}`);
  } else {
    console.log('Note: no code signing configured; this build will stay unsigned.');
  }

  run('Renderer build', [process.execPath, 'run', 'build:renderer'], childEnv);
  const tauriArgs = [process.execPath, 'x', 'tauri', 'build'];
  if (overlayPath) tauriArgs.push('--config', overlayPath);
  run('Tauri build', tauriArgs, childEnv);
} catch (error) {
  console.error(error instanceof Error ? error.message : String(error));
  process.exitCode = 1;
} finally {
  if (tempDir) rmSync(tempDir, { recursive: true, force: true });
}
