const MICRO_SCALE = 1_000_000;
const UNSIGNED_MICROS = /^\d+(\.\d{1,6})?$/;
const SIGNED_MICROS = /^-?\d+(\.\d{1,6})?$/;

export type Currency = 'CNY' | 'USD';

export const currencySymbols: Record<string, string> = {
  CNY: '¥',
  USD: '$',
};

export function formatMicros(micros: number): string {
  const sign = micros < 0 ? '-' : '';
  const absolute = Math.abs(micros);
  const whole = Math.floor(absolute / MICRO_SCALE);
  const fraction = absolute % MICRO_SCALE;
  if (fraction === 0) return `${sign}${whole}`;
  return `${sign}${whole}.${String(fraction).padStart(6, '0').replace(/0+$/, '')}`;
}

function parsePattern(input: string, pattern: RegExp): number | null {
  const trimmed = input.trim();
  if (!pattern.test(trimmed)) return null;
  const negative = trimmed.startsWith('-');
  const digits = negative ? trimmed.slice(1) : trimmed;
  const [whole, fraction = ''] = digits.split('.');
  const micros = Number(`${whole}${fraction.padEnd(6, '0')}`);
  if (!Number.isSafeInteger(micros)) return null;
  return negative ? -micros : micros;
}

export function parseMicros(input: string): number | null {
  return parsePattern(input, UNSIGNED_MICROS);
}

export function parseSignedMicros(input: string): number | null {
  return parsePattern(input, SIGNED_MICROS);
}

export function formatAmount(micros: number, currency: string): string {
  const symbol = currencySymbols[currency] ?? '';
  const sign = micros < 0 ? '-' : '';
  const absolute = Math.abs(micros);
  const whole = Math.floor(absolute / MICRO_SCALE);
  const fraction = absolute % MICRO_SCALE;
  const wholeText = whole.toLocaleString('zh-CN');
  // Keep tiny charges visible instead of rounding them to zero. Larger amounts
  // use two decimals so adjacent cards and table rows scan consistently.
  const fractionText =
    absolute > 0 && absolute < 10_000
      ? String(fraction).padStart(6, '0').replace(/0+$/, '')
      : String(Math.round(fraction / 10_000)).padStart(2, '0');
  const roundedWhole = fractionText === '100' ? whole + 1 : whole;
  const normalizedFraction = fractionText === '100' ? '00' : fractionText;
  const displayWhole =
    roundedWhole === whole ? wholeText : roundedWhole.toLocaleString('zh-CN');
  return `${sign}${symbol}${displayWhole}${
    normalizedFraction ? `.${normalizedFraction}` : ''
  }`;
}
