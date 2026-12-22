const UNITS = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];

/** Binary-prefix byte formatting with sensible precision for storage sizes. */
export function formatBytes(bytes: number, options?: { precision?: number }): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const exponent = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), UNITS.length - 1);
  const value = bytes / 1024 ** exponent;
  const precision = options?.precision ?? (exponent >= 3 ? 2 : exponent >= 2 ? 1 : 0);
  return `${value.toFixed(value >= 100 ? 0 : precision)} ${UNITS[exponent]}`;
}

export function formatCompactBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  return formatBytes(bytes, { precision: 1 }).replace(".0 ", " ");
}

export function formatCount(count: number, singular: string, plural?: string): string {
  return `${count} ${count === 1 ? singular : (plural ?? `${singular}s`)}`;
}

export function formatMountPoint(mountPoint: string): string {
  return mountPoint.length > 1 && mountPoint.endsWith("/") ? mountPoint.slice(0, -1) : mountPoint;
}

export function joinOrDash(values: string[] | null | undefined): string {
  if (!values || values.length === 0) return "—";
  return values.join(", ");
}
