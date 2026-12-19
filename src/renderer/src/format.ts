const decimal = new Intl.NumberFormat('de-DE', { maximumFractionDigits: 1 });

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  if (bytes < 1024) return `${Math.round(bytes)} B`;

  const units = ['KB', 'MB', 'GB', 'TB'];
  let value = bytes / 1024;
  let index = 0;
  while (value >= 1024 && index < units.length - 1) {
    value /= 1024;
    index += 1;
  }
  return `${decimal.format(value)} ${units[index]}`;
}

export function createId(): string {
  return crypto.randomUUID();
}

export function baseNameOfPath(filePath: string): string {
  const parts = filePath.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? filePath;
}

export function dirNameOfPath(filePath: string): string {
  const trimmed = filePath.replace(/[\\/]+$/, '');
  const index = Math.max(trimmed.lastIndexOf('\\'), trimmed.lastIndexOf('/'));
  if (index < 0) return '';
  const dir = trimmed.slice(0, index);
  if (/^[A-Za-z]:$/.test(dir)) return `${dir}\\`;
  if (dir === '') return filePath.startsWith('/') ? '/' : '';
  return dir;
}

export function formatNamesList(names: string[], max = 2): string {
  if (names.length <= max) return names.join(', ');
  return `${names.slice(0, max).join(', ')} und ${names.length - max} weitere`;
}

export function totalOutputSize(outputs: { size: number }[] | undefined): number {
  return (outputs ?? []).reduce((sum, item) => sum + item.size, 0);
}
