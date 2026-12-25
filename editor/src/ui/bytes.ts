const amount = (n: number) => n.toLocaleString(undefined, { maximumFractionDigits: 1, useGrouping: false });
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return bytes + ' B';
  if (bytes < 1024 ** 2) return amount(bytes / 1024) + ' KB';
  if (bytes < 1024 ** 3) return amount(bytes / 1024 ** 2) + ' MB';
  return amount(bytes / 1024 ** 3) + ' GB';
}
