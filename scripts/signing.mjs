import { spawnSync } from 'node:child_process';
import { readProjectConfig } from './project-config.mjs';

const AZURE_SIGNING_VARS = [
  'AZURE_ARTIFACT_SIGNING_ENDPOINT',
  'AZURE_ARTIFACT_SIGNING_ACCOUNT',
  'AZURE_ARTIFACT_SIGNING_PROFILE',
];

export function parseSignCommand(value) {
  if (typeof value !== 'string' || value.trim() === '') {
    throw new Error('CONVERTER_SIGN_COMMAND ist leer.');
  }
  const trimmed = value.trim();
  if (trimmed.startsWith('{')) {
    let parsed;
    try {
      parsed = JSON.parse(trimmed);
    } catch {
      throw new Error('CONVERTER_SIGN_COMMAND ist kein gültiges JSON-Objekt.');
    }
    const argsValid =
      Array.isArray(parsed.args) && parsed.args.every((arg) => typeof arg === 'string');
    if (typeof parsed.cmd !== 'string' || parsed.cmd.trim() === '' || !argsValid) {
      throw new Error(
        'CONVERTER_SIGN_COMMAND braucht als JSON-Objekt die Felder cmd (Text) und args (Textliste).',
      );
    }
    if (!parsed.args.includes('%1')) {
      throw new Error('CONVERTER_SIGN_COMMAND braucht den Platzhalter %1 in args.');
    }
    return { cmd: parsed.cmd.trim(), args: parsed.args };
  }
  const [cmd, ...args] = trimmed.split(' ').filter(Boolean);
  if (!cmd || !args.includes('%1')) {
    throw new Error(
      'CONVERTER_SIGN_COMMAND braucht einen Befehl und den Platzhalter %1 (z. B. "signtool sign ... %1"). Pfade mit Leerzeichen als JSON-Objekt angeben.',
    );
  }
  return { cmd, args };
}

export function resolveSigningConfig(env = process.env) {
  const custom = env.CONVERTER_SIGN_COMMAND?.trim();
  if (custom) {
    return { provider: 'custom', command: parseSignCommand(custom) };
  }
  const configured = AZURE_SIGNING_VARS.filter((name) => env[name]?.trim());
  if (configured.length === 0) return null;
  const missing = AZURE_SIGNING_VARS.filter((name) => !env[name]?.trim());
  if (missing.length > 0) {
    throw new Error(
      `Azure Artifact Signing ist unvollständig eingerichtet; es fehlen: ${missing.join(', ')}.`,
    );
  }
  const { productName } = readProjectConfig();
  return {
    provider: 'azure-artifact-signing',
    command: {
      cmd: env.AZURE_ARTIFACT_SIGNING_CLI?.trim() || 'artifact-signing-cli',
      args: [
        '-e',
        env.AZURE_ARTIFACT_SIGNING_ENDPOINT.trim(),
        '-a',
        env.AZURE_ARTIFACT_SIGNING_ACCOUNT.trim(),
        '-c',
        env.AZURE_ARTIFACT_SIGNING_PROFILE.trim(),
        '-d',
        productName,
        '%1',
      ],
    },
  };
}

export function getAuthenticodeSignature(filePath) {
  if (process.platform !== 'win32') {
    throw new Error('Die Signaturprüfung mit PowerShell ist nur unter Windows verfügbar.');
  }
  const escaped = filePath.replace(/'/g, "''");
  const script = [
    '[Console]::OutputEncoding = [System.Text.Encoding]::UTF8;',
    "$ErrorActionPreference = 'Stop';",
    `$sig = Get-AuthenticodeSignature -LiteralPath '${escaped}';`,
    "$signer = if ($sig.SignerCertificate) { $sig.SignerCertificate.Subject } else { '' };",
    "$thumbprint = if ($sig.SignerCertificate) { $sig.SignerCertificate.Thumbprint } else { '' };",
    "[pscustomobject]@{ Status = [string]$sig.Status; StatusMessage = [string]$sig.StatusMessage; Signer = $signer; Thumbprint = $thumbprint } | ConvertTo-Json -Compress",
  ].join(' ');
  const result = spawnSync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-Command', script],
    { encoding: 'utf8', windowsHide: true },
  );
  if (result.error) {
    throw new Error(`Signaturprüfung konnte nicht gestartet werden: ${result.error.message}`);
  }
  if (result.status !== 0) {
    const detail = (result.stderr || result.stdout || '').trim();
    throw new Error(`Signaturprüfung fehlgeschlagen${detail ? `: ${detail}` : ''}`);
  }
  let parsed;
  try {
    parsed = JSON.parse((result.stdout || '').replace(/^\uFEFF/, '').trim());
  } catch {
    throw new Error('Signaturprüfung lieferte keine gültige Antwort von PowerShell.');
  }
  return {
    status: String(parsed.Status || ''),
    statusMessage: String(parsed.StatusMessage || ''),
    signer: String(parsed.Signer || ''),
    thumbprint: String(parsed.Thumbprint || ''),
  };
}

export function isSigningRequired(env = process.env) {
  return env.CONVERTER_REQUIRE_SIGNING === '1' || Boolean(env.CONVERTER_SIGNER_NAME?.trim());
}

function assertUnsignedAllowed(label, env) {
  if (!isSigningRequired(env)) return;
  const reason =
    env.CONVERTER_REQUIRE_SIGNING === '1'
      ? 'CONVERTER_REQUIRE_SIGNING=1'
      : 'CONVERTER_SIGNER_NAME';
  throw new Error(`${label} ist nicht signiert; eine Signatur ist erforderlich (${reason}).`);
}

function assertExpectedSigner(signature, label, env) {
  const expected = env.CONVERTER_SIGNER_NAME?.trim();
  if (!expected) return;
  if (!signature.signer.toLowerCase().includes(expected.toLowerCase())) {
    throw new Error(
      `${label}: falscher Herausgeber (${signature.signer || 'unbekannt'}), erwartet wird „${expected}“.`,
    );
  }
}

/** Returns the signature for a signed file, null for an unsigned file, or throws for an invalid one. */
export function checkSignature(filePath, label, env = process.env) {
  const signature = getAuthenticodeSignature(filePath);
  if (signature.status === 'NotSigned') {
    assertUnsignedAllowed(label, env);
    return null;
  }
  if (signature.status !== 'Valid') {
    const detail = signature.statusMessage ? ` (${signature.statusMessage})` : '';
    throw new Error(`${label} hat keine gültige Signatur: Status ${signature.status}${detail}.`);
  }
  assertExpectedSigner(signature, label, env);
  return signature;
}

export function requireValidSignature(filePath, label, env = process.env) {
  const signature = checkSignature(filePath, label, env);
  if (!signature) throw new Error(`${label} ist nicht signiert.`);
  return signature;
}
