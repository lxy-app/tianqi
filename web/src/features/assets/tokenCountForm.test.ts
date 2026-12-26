import { describe, expect, it } from 'vitest';
import {
  MAX_TOKEN_COUNT,
  parseTokenCount,
  parseTokenCountInput,
  tokenCountInputFromValue,
  validateTokenCountInput,
} from './tokenCountForm';

describe('tokenCountForm', () => {
  it.each([
    ['1024', 1024],
    ['1K', 1024],
    ['128k', 131_072],
    ['  128K  ', 131_072],
    ['1M', 1_048_576],
    ['2m', 2_097_152],
    ['001K', 1024],
    [` ${MAX_TOKEN_COUNT} `, MAX_TOKEN_COUNT],
    ['4194303K', 4_294_966_272],
  ])('parses %j as %i tokens', (input, expected) => {
    expect(parseTokenCount(input)).toBe(expected);
    expect(parseTokenCountInput(input)).toEqual({ ok: true, value: expected });
  });

  it('checks u32 multiplication before converting to Number', () => {
    expect(parseTokenCount('4095M')).toBe(4095 * 1_048_576);
    for (const input of [
      '4294967296',
      '4096M',
      '4194304K',
      '9007199254740993',
      '9007199254740993M',
      '9'.repeat(500),
      `9${'0'.repeat(100)}M`,
    ]) {
      expect(parseTokenCountInput(input)).toEqual({
        ok: false,
        reason: 'out_of_range',
      });
      expect(parseTokenCount(input)).toBeNull();
    }
  });

  it('rejects zero, decimals, unsupported suffixes, and embedded whitespace', () => {
    for (const input of [
      '0',
      '0K',
      '000M',
      '1.5',
      '1.5K',
      '0.5M',
      '.5K',
      '1G',
      '1g',
      '1Token',
      '1 Token',
      '1 tokens',
      '1KB',
      '1KiB',
      '1 K',
      '+1K',
      '-1K',
      '1e3',
      '0x10',
      '1,024',
      'K',
      'M',
      'abc',
    ]) {
      expect(parseTokenCountInput(input)).toEqual({
        ok: false,
        reason: 'invalid',
      });
      expect(parseTokenCount(input)).toBeNull();
    }
  });

  it('distinguishes empty values and maps validation messages', () => {
    const messages = {
      required: '必填',
      invalid: '正整数',
      outOfRange: '超出 u32',
    };
    expect(parseTokenCountInput('')).toEqual({ ok: false, reason: 'empty' });
    expect(parseTokenCountInput(' \t ')).toEqual({
      ok: false,
      reason: 'empty',
    });
    expect(validateTokenCountInput(' ', messages)).toBe('必填');
    expect(validateTokenCountInput('1.5K', messages)).toBe('正整数');
    expect(validateTokenCountInput('1G', messages)).toBe('正整数');
    expect(validateTokenCountInput('4096M', messages)).toBe('超出 u32');
    expect(validateTokenCountInput('1m', messages)).toBeUndefined();
  });

  it('converts model values into editable string form values', () => {
    expect(tokenCountInputFromValue(32_768)).toBe('32768');
    expect(tokenCountInputFromValue('1M')).toBe('1M');
    expect(tokenCountInputFromValue(null)).toBe('');
    expect(tokenCountInputFromValue(undefined)).toBe('');
  });
});
