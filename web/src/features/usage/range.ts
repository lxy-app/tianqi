import type { UsageGranularity, UsageRangeValue } from './types';

const DAY_MS = 24 * 60 * 60 * 1000;
const HOUR_MS = 60 * 60 * 1000;
const SHANGHAI_OFFSET_MS = 8 * 60 * 60 * 1000;

export const usagePresets = [
  { key: 'today', label: '今日' },
  { key: '24h', label: '近 24 小时' },
  { key: '7d', label: '近 7 天' },
  { key: '30d', label: '近 30 天' },
  { key: 'month', label: '本月' },
] as const;

export type UsagePreset = (typeof usagePresets)[number]['key'];

function shanghaiParts(date: Date) {
  const shifted = new Date(date.getTime() + SHANGHAI_OFFSET_MS);
  return {
    year: shifted.getUTCFullYear(),
    month: shifted.getUTCMonth(),
    day: shifted.getUTCDate(),
  };
}

function shanghaiDayStart(date: Date): Date {
  const { year, month, day } = shanghaiParts(date);
  return new Date(Date.UTC(year, month, day) - SHANGHAI_OFFSET_MS);
}

function addDays(date: Date, days: number): Date {
  return new Date(date.getTime() + days * DAY_MS);
}

export function toShanghaiDateInput(date: Date): string {
  const { year, month, day } = shanghaiParts(date);
  return `${year}-${String(month + 1).padStart(2, '0')}-${String(day).padStart(2, '0')}`;
}

export function fromShanghaiDateInput(value: string): Date | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(value);
  if (!match) return null;
  const year = Number(match[1]);
  const month = Number(match[2]) - 1;
  const day = Number(match[3]);
  const date = new Date(Date.UTC(year, month, day) - SHANGHAI_OFFSET_MS);
  return toShanghaiDateInput(date) === value ? date : null;
}

export function createUsageRange(
  preset: UsagePreset = '30d',
  now = new Date(),
  granularity: UsageGranularity = 'day',
): UsageRangeValue {
  if (preset === '24h') {
    const currentHour = new Date(now);
    currentHour.setUTCMinutes(0, 0, 0);
    const end = new Date(currentHour.getTime() + HOUR_MS);
    return {
      from: new Date(end.getTime() - DAY_MS).toISOString(),
      to: end.toISOString(),
      granularity: 'hour',
      preset,
    };
  }
  const end = addDays(shanghaiDayStart(now), 1);
  let start: Date;
  if (preset === 'today') start = shanghaiDayStart(now);
  else if (preset === '7d') start = addDays(end, -7);
  else if (preset === 'month') {
    const { year, month } = shanghaiParts(now);
    start = new Date(Date.UTC(year, month, 1) - SHANGHAI_OFFSET_MS);
  } else start = addDays(end, -30);
  return {
    from: start.toISOString(),
    to: end.toISOString(),
    granularity,
    preset,
  };
}

export function customUsageRange(
  fromDate: string,
  toDate: string,
  granularity: UsageGranularity = 'day',
): UsageRangeValue | null {
  const from = fromShanghaiDateInput(fromDate);
  const lastDay = fromShanghaiDateInput(toDate);
  if (!from || !lastDay) return null;
  const to = addDays(lastDay, 1);
  if (from >= to) return null;
  return {
    from: from.toISOString(),
    to: to.toISOString(),
    granularity,
  };
}

export function usageRangeError(range: UsageRangeValue): string | null {
  const from = new Date(range.from).getTime();
  const to = new Date(range.to).getTime();
  if (!Number.isFinite(from) || !Number.isFinite(to) || from >= to) {
    return '请选择有效的开始和结束日期。';
  }
  const span = to - from;
  const maxDays = range.granularity === 'hour' ? 7 : 90;
  if (span / DAY_MS > maxDays) {
    return range.granularity === 'hour'
      ? '按小时统计最多查询 7 天，请缩短时间范围。'
      : '按天统计最多查询 90 天，请缩短时间范围。';
  }
  const step = range.granularity === 'hour' ? HOUR_MS : DAY_MS;
  if (
    span % step !== 0
    || (from + SHANGHAI_OFFSET_MS) % step !== 0
    || (to + SHANGHAI_OFFSET_MS) % step !== 0
  ) {
    return range.granularity === 'hour'
      ? '按小时统计的开始和结束时间必须按 UTC+8 整点对齐。'
      : '按天统计的开始和结束时间必须按 UTC+8 自然日对齐。';
  }
  return null;
}

export function rangeDates(range: UsageRangeValue): [string, string] {
  const from = new Date(range.from);
  const to = new Date(range.to);
  return [
    toShanghaiDateInput(from),
    toShanghaiDateInput(new Date(to.getTime() - 1)),
  ];
}
