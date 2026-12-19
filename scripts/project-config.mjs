import { readFileSync, writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';

export const root = resolve(import.meta.dirname, '..');

export const versionFiles = {
  packageJson: resolve(root, 'package.json'),
  tauriConf: resolve(root, 'src-tauri', 'tauri.conf.json'),
  cargoToml: resolve(root, 'src-tauri', 'Cargo.toml'),
  cargoLock: resolve(root, 'src-tauri', 'Cargo.lock'),
};

const semverPattern = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/;
const escapeRegExp = (value) => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

export function readVersionState() {
  const texts = {
    packageJson: readFileSync(versionFiles.packageJson, 'utf8'),
    tauriConf: readFileSync(versionFiles.tauriConf, 'utf8'),
    cargoToml: readFileSync(versionFiles.cargoToml, 'utf8'),
    cargoLock: readFileSync(versionFiles.cargoLock, 'utf8'),
  };
  const packageJson = JSON.parse(texts.packageJson);
  const tauriConf = JSON.parse(texts.tauriConf);
  const binaryName = texts.cargoToml.match(/^\s*name\s*=\s*"([^"]+)"/m)?.[1] ?? packageJson.name;
  const lockEntryPattern = new RegExp(
    `(\\[\\[package\\]\\][ \\t]*\\r?\\nname[ \\t]*=[ \\t]*"${escapeRegExp(binaryName)}"[ \\t]*\\r?\\nversion[ \\t]*=[ \\t]*)"([^"]+)"`,
  );

  return {
    texts,
    productName: tauriConf.productName,
    binaryName,
    packageVersion: packageJson.version,
    tauriVersion: tauriConf.version,
    cargoVersion: texts.cargoToml.match(/^version\s*=\s*"([^"]+)"/m)?.[1],
    lockVersion: texts.cargoLock.match(lockEntryPattern)?.[2],
    lockEntryPattern,
  };
}

export function assertConsistentVersion(state) {
  const missing = [
    ['package.json', state.packageVersion],
    ['tauri.conf.json', state.tauriVersion],
    ['Cargo.toml', state.cargoVersion],
    ['Cargo.lock', state.lockVersion],
  ]
    .filter(([, version]) => !version)
    .map(([label]) => label);
  if (missing.length > 0) {
    throw new Error(`Version fehlt in: ${missing.join(', ')}.`);
  }
  const versions = new Set([
    state.packageVersion,
    state.tauriVersion,
    state.cargoVersion,
    state.lockVersion,
  ]);
  if (versions.size !== 1) {
    throw new Error(
      `Versionen sind uneinheitlich: package.json ${state.packageVersion}, tauri.conf.json ${state.tauriVersion}, Cargo.toml ${state.cargoVersion}, Cargo.lock ${state.lockVersion}.`,
    );
  }
  if (!semverPattern.test(state.packageVersion)) {
    throw new Error(`Version ${state.packageVersion} hat nicht das Format Major.Minor.Patch.`);
  }
  return state.packageVersion;
}

function replaceVersion(text, pattern, replacement, label, currentVersion) {
  if (!pattern.test(text)) {
    throw new Error(`Version ${currentVersion} nicht in ${label} gefunden.`);
  }
  return text.replace(pattern, replacement);
}

/** Increment the patch version in all project files, or throw without writing on any mismatch. */
export function bumpVersionFiles() {
  const state = readVersionState();
  const previous = assertConsistentVersion(state);
  const [major, minor, patch] = previous.split('.').map(Number);
  const next = `${major}.${minor}.${patch + 1}`;
  const escaped = escapeRegExp(previous);

  const nextTexts = {
    packageJson: replaceVersion(
      state.texts.packageJson,
      new RegExp(`^([ \\t]*"version"[ \\t]*:[ \\t]*")${escaped}(")`, 'm'),
      `$1${next}$2`,
      'package.json',
      previous,
    ),
    tauriConf: replaceVersion(
      state.texts.tauriConf,
      new RegExp(`^([ \\t]*"version"[ \\t]*:[ \\t]*")${escaped}(")`, 'm'),
      `$1${next}$2`,
      'tauri.conf.json',
      previous,
    ),
    cargoToml: replaceVersion(
      state.texts.cargoToml,
      new RegExp(`^([ \\t]*version[ \\t]*=[ \\t]*")${escaped}(")`, 'm'),
      `$1${next}$2`,
      'Cargo.toml',
      previous,
    ),
    cargoLock: replaceVersion(
      state.texts.cargoLock,
      state.lockEntryPattern,
      `$1"${next}"`,
      'Cargo.lock',
      previous,
    ),
  };

  writeFileSync(versionFiles.packageJson, nextTexts.packageJson);
  writeFileSync(versionFiles.tauriConf, nextTexts.tauriConf);
  writeFileSync(versionFiles.cargoToml, nextTexts.cargoToml);
  writeFileSync(versionFiles.cargoLock, nextTexts.cargoLock);
  return { previous, next };
}

export function snapshotVersionFiles() {
  return Object.fromEntries(
    Object.entries(versionFiles).map(([key, path]) => [key, readFileSync(path)]),
  );
}

export function restoreVersionFiles(snapshot) {
  for (const [key, path] of Object.entries(versionFiles)) {
    if (snapshot[key]) writeFileSync(path, snapshot[key]);
  }
}

/** Shared paths and names for the packaging scripts, read from the project configs. */
export function readProjectConfig() {
  const state = readVersionState();
  const version = assertConsistentVersion(state);
  const targetRelease = resolve(root, 'src-tauri', 'target', 'release');

  return {
    productName: state.productName,
    version,
    binaryName: state.binaryName,
    releaseDir: resolve(root, 'release'),
    releaseInstaller: join(resolve(root, 'release'), `${state.productName}-Setup-${version}.exe`),
    bundleDir: join(targetRelease, 'bundle', 'nsis'),
    installerPrefix: `${state.productName}_${version}_`,
    builtExe: join(targetRelease, `${state.binaryName}.exe`),
    hashManifest: join(targetRelease, `${state.binaryName}.sha256`),
  };
}
