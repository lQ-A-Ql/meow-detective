export function formatBytes(bytes: number | bigint) {
  if (typeof bytes === 'bigint') {
    if (bytes < 1024n) return `${bytes} B`;
    const [unit, label, decimals]: [bigint, string, number] =
      bytes < 1024n ** 2n ? [1024n, 'KB', 1] : bytes < 1024n ** 3n ? [1024n ** 2n, 'MB', 1] : [1024n ** 3n, 'GB', 2];
    const factor = 10n ** BigInt(decimals);
    const scaled = (bytes * factor + unit / 2n) / unit;
    return `${scaled / factor}.${(scaled % factor).toString().padStart(decimals, '0')} ${label}`;
  }
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}
