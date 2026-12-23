export function formatTokenCount(
  value: number | null | undefined,
  compact = false,
): string {
  if (value == null || !Number.isFinite(value)) return '—';
  if (!compact) return Math.round(value).toLocaleString('zh-CN');
  const absolute = Math.abs(value);
  if (absolute >= 100_000_000) return `${(value / 100_000_000).toFixed(2)} 亿`;
  if (absolute >= 10_000) return `${(value / 10_000).toFixed(1)} 万`;
  return Math.round(value).toLocaleString('zh-CN');
}

export function formatPercent(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return '—';
  return `${(value * 100).toFixed(1)}%`;
}

export function formatDuration(value: number | null | undefined): string {
  if (value == null || !Number.isFinite(value)) return '—';
  if (value < 1000) return `${Math.round(value).toLocaleString('zh-CN')} ms`;
  return `${(value / 1000).toFixed(2)} s`;
}

function shanghaiDateParts(value: string) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return null;
  const shifted = new Date(date.getTime() + 8 * 60 * 60 * 1000);
  return {
    year: shifted.getUTCFullYear(),
    month: shifted.getUTCMonth() + 1,
    day: shifted.getUTCDate(),
    hour: shifted.getUTCHours(),
    minute: shifted.getUTCMinutes(),
    second: shifted.getUTCSeconds(),
  };
}

function pad(value: number) {
  return String(value).padStart(2, '0');
}

export function formatDateTime(value: string | null | undefined): string {
  if (!value) return '—';
  const parts = shanghaiDateParts(value);
  if (!parts) return value;
  return `${parts.year}-${pad(parts.month)}-${pad(parts.day)} ${pad(parts.hour)}:${pad(parts.minute)}:${pad(parts.second)}（UTC+8）`;
}

export function formatTimeOnly(value: string | null | undefined): string {
  if (!value) return '—';
  const parts = shanghaiDateParts(value);
  if (!parts) return value;
  return `${pad(parts.hour)}:${pad(parts.minute)}:${pad(parts.second)}`;
}

export function formatHourOnly(value: string): string {
  const parts = shanghaiDateParts(value);
  if (!parts) return value;
  return `${pad(parts.hour)}:00`;
}

export function formatDateOnly(value: string): string {
  const parts = shanghaiDateParts(value);
  if (!parts) return value;
  return `${pad(parts.month)}-${pad(parts.day)}`;
}
