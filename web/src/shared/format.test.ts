import { describe, expect, it } from 'vitest';
import { formatDateTime, formatDuration, formatHourOnly, formatPercent, formatTimeOnly, formatTokenCount } from './format';
import { formatAmount, formatMicros, parseMicros } from './money';

describe('shared display formatting', () => {
  it('formats money for display without changing form values', () => {
    expect(formatAmount(150_000_000, 'CNY')).toBe('¥150.00');
    expect(formatAmount(9_400_000, 'CNY')).toBe('¥9.40');
    expect(formatAmount(123, 'CNY')).toBe('¥0.000123');
    expect(formatAmount(123_456_789_012, 'CNY')).toBe('¥123,456.79');
    expect(formatAmount(999_999, 'CNY')).toBe('¥1.00');
    expect(formatAmount(-9_400_000, 'USD')).toBe('-$9.40');
    expect(formatMicros(123_456_789_012)).toBe('123456.789012');
    expect(parseMicros(formatMicros(123_456_789_012))).toBe(123_456_789_012);
  });

  it('formats tokens, rates, durations and UTC+8 timestamps', () => {
    expect(formatTokenCount(12_345)).toBe('12,345');
    expect(formatTokenCount(12_345, true)).toBe('1.2 万');
    expect(formatTokenCount(123_456_789, true)).toBe('1.23 亿');
    expect(formatTokenCount(null)).toBe('—');
    expect(formatPercent(0.1234)).toBe('12.3%');
    expect(formatPercent(null)).toBe('—');
    expect(formatDuration(850)).toBe('850 ms');
    expect(formatDuration(1200)).toBe('1.20 s');
    expect(formatDateTime('2026-12-17T00:00:00Z')).toBe('2026-12-17 08:00:00（UTC+8）');
    expect(formatTimeOnly('2026-12-17T00:00:00Z')).toBe('08:00:00');
    expect(formatHourOnly('2026-12-17T00:00:00Z')).toBe('08:00');
    expect(formatDateTime('invalid')).toBe('invalid');
  });
});
