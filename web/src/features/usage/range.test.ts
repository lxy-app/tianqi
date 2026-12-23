import { describe, expect, it } from 'vitest';
import { createUsageRange, customUsageRange, rangeDates, usageRangeError } from './range';

const now = new Date('2026-12-22T15:30:00.000Z');

describe('usage ranges', () => {
  it('builds presets on Asia/Shanghai natural days', () => {
    expect(rangeDates(createUsageRange('today', now))).toEqual(['2026-12-22', '2026-12-22']);
    expect(rangeDates(createUsageRange('7d', now))).toEqual(['2026-12-16', '2026-12-22']);
    expect(rangeDates(createUsageRange('30d', now))).toEqual(['2026-11-23', '2026-12-22']);
    expect(rangeDates(createUsageRange('month', now))).toEqual(['2026-12-01', '2026-12-22']);
    expect(createUsageRange('today', now).from).toBe('2026-12-21T16:00:00.000Z');
    expect(createUsageRange('today', now).to).toBe('2026-12-22T16:00:00.000Z');
  });

  it('builds an aligned rolling 24 hour range including the current hour', () => {
    const range = createUsageRange('24h', now);
    expect(range.from).toBe('2026-12-21T16:00:00.000Z');
    expect(range.to).toBe('2026-12-22T16:00:00.000Z');
    expect(range.granularity).toBe('hour');
    expect((new Date(range.to).getTime() - new Date(range.from).getTime()) / 3_600_000).toBe(24);
    expect(usageRangeError(range)).toBeNull();
  });

  it('treats a custom end date as inclusive and validates limits', () => {
    const range = customUsageRange('2026-12-01', '2026-12-07');
    expect(range).not.toBeNull();
    expect(rangeDates(range!)).toEqual(['2026-12-01', '2026-12-07']);
    expect(range!.from).toBe('2026-11-30T16:00:00.000Z');
    expect(range!.to).toBe('2026-12-07T16:00:00.000Z');
    expect(usageRangeError(range!)).toBeNull();
    expect(customUsageRange('2026-12-08', '2026-12-07')).toBeNull();
    expect(customUsageRange('not-a-date', '2026-12-07')).toBeNull();

    expect(usageRangeError(customUsageRange('2026-01-01', '2026-04-01')!)).toMatch('90 天');
    expect(
      usageRangeError({ ...customUsageRange('2026-12-01', '2026-12-08')!, granularity: 'hour' }),
    ).toMatch('7 天');
    expect(usageRangeError({
      from: '2026-12-22T00:15:00.000Z',
      to: '2026-12-22T01:15:00.000Z',
      granularity: 'hour',
    })).toMatch('整点对齐');
  });
});
