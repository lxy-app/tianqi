import { formatMicros, parseMicros } from '../../shared/money';
import type { Currency, ModelPricing } from './types';

export interface ModelPricingFormValue {
  currency: Currency;
  input: string;
  output: string;
  cache_creation_input: string;
  cache_read_input: string;
}

export interface ModelPricingFormErrors {
  currency?: string;
  input?: string;
  output?: string;
  cache_creation_input?: string;
  cache_read_input?: string;
}

export function emptyModelPricing(): ModelPricingFormValue {
  return {
    currency: 'CNY',
    input: '',
    output: '',
    cache_creation_input: '0',
    cache_read_input: '0',
  };
}

export function modelPricingFromDefinition(
  pricing: ModelPricing,
): ModelPricingFormValue {
  return {
    currency: pricing.currency,
    input: formatMicros(pricing.input_micros_per_million_tokens),
    output: formatMicros(pricing.output_micros_per_million_tokens),
    cache_creation_input: formatMicros(
      pricing.cache_creation_input_micros_per_million_tokens,
    ),
    cache_read_input: formatMicros(
      pricing.cache_read_input_micros_per_million_tokens,
    ),
  };
}

export function validateModelPricing(
  value: ModelPricingFormValue,
): ModelPricingFormErrors {
  const errors: ModelPricingFormErrors = {};
  const fields = [
    ['input', '输入单价'],
    ['output', '输出单价'],
    ['cache_creation_input', '缓存写入单价'],
    ['cache_read_input', '缓存读取单价'],
  ] as const;
  for (const [key, label] of fields) {
    if (parseMicros(value[key]) === null) {
      errors[key] = `${label}必须是不超过 6 位小数的非负数。`;
    }
  }
  if (!errors.output && parseMicros(value.output) === 0) {
    errors.output = '输出单价必须大于 0。';
  }
  return errors;
}

export function hasModelPricingErrors(errors: ModelPricingFormErrors): boolean {
  return Object.values(errors).some(Boolean);
}

export function modelPricingToRequest(
  value: ModelPricingFormValue,
): ModelPricing {
  return {
    currency: value.currency,
    input_micros_per_million_tokens: parseMicros(value.input) as number,
    output_micros_per_million_tokens: parseMicros(value.output) as number,
    cache_creation_input_micros_per_million_tokens: parseMicros(
      value.cache_creation_input,
    ) as number,
    cache_read_input_micros_per_million_tokens: parseMicros(
      value.cache_read_input,
    ) as number,
  };
}
