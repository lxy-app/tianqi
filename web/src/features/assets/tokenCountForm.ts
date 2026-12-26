export const MAX_TOKEN_COUNT = 4_294_967_295;
export const TOKEN_COUNT_HELP =
  '支持十进制整数或 K/M 后缀（1K=1024，1M=1048576），例如 1M / 128K。';

const TOKEN_COUNT_PATTERN = /^(\d+)([kKmM]?)$/;
const MAX_U32 = 4_294_967_295n;
const KIBI = 1_024n;
const MEBI = 1_048_576n;

export type TokenCountParseFailure = 'empty' | 'invalid' | 'out_of_range';

export type TokenCountParseResult =
  | { ok: true; value: number }
  | { ok: false; reason: TokenCountParseFailure };

export interface TokenCountValidationMessages {
  required: string;
  invalid: string;
  outOfRange: string;
}

export function tokenCountInputFromValue(
  value: number | string | null | undefined,
): string {
  return value == null ? '' : String(value);
}

export function parseTokenCountInput(input: string): TokenCountParseResult {
  const trimmed = input.trim();
  if (!trimmed) return { ok: false, reason: 'empty' };

  const match = TOKEN_COUNT_PATTERN.exec(trimmed);
  if (!match) return { ok: false, reason: 'invalid' };

  const significantDigits = match[1].replace(/^0+/, '');
  if (!significantDigits) return { ok: false, reason: 'invalid' };
  // u32 values have at most 10 decimal digits; reject oversized mantissas
  // before BigInt conversion so pasted strings cannot trigger large math.
  if (significantDigits.length > 10) {
    return { ok: false, reason: 'out_of_range' };
  }

  const suffix = match[2].toLowerCase();
  const multiplier = suffix === 'k' ? KIBI : suffix === 'm' ? MEBI : 1n;
  const tokens = BigInt(significantDigits) * multiplier;
  if (tokens > MAX_U32) return { ok: false, reason: 'out_of_range' };

  return { ok: true, value: Number(tokens) };
}

export function parseTokenCount(input: string): number | null {
  const result = parseTokenCountInput(input);
  return result.ok ? result.value : null;
}

export function validateTokenCountInput(
  input: string,
  messages: TokenCountValidationMessages,
): string | undefined {
  const result = parseTokenCountInput(input);
  if (result.ok) return undefined;
  if (result.reason === 'empty') return messages.required;
  if (result.reason === 'out_of_range') return messages.outOfRange;
  return messages.invalid;
}
