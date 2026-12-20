import { describe, expect, it } from 'vitest';
import type { AssetDefinition } from './types';
import {
  isChannelDefinition,
  isModelDefinition,
  isProviderDefinition,
  isRouteDefinition,
} from './types';

const model = {
  display_name: 'Support Chat',
  max_context_tokens: 8192,
  max_request_bytes: 4096,
  pricing: {
    currency: 'CNY',
    input_micros_per_million_tokens: 2_000_000,
    output_micros_per_million_tokens: 8_000_000,
    cache_creation_input_micros_per_million_tokens: 250_000,
    cache_read_input_micros_per_million_tokens: 200_000,
  },
} as AssetDefinition;

const provider = {
  display_name: 'Provider A',
  protocol: 'openai_compatible',
  base_url: 'https://provider.example.com',
  models: [],
} as AssetDefinition;

const channel = {
  provider_id: 'provider-1',
  account_label: 'team-a',
  plan_label: 'coding-plan',
  models: [],
} as AssetDefinition;

const route = {
  model_id: 'model-1',
  candidates: [],
} as AssetDefinition;

describe('asset definition guards', () => {
  it('recognizes a Model by its limits without capability fields', () => {
    expect(isModelDefinition(model)).toBe(true);
    expect(isModelDefinition(provider)).toBe(false);
    expect(isModelDefinition(channel)).toBe(false);
    expect(isModelDefinition(route)).toBe(false);
    expect(isRouteDefinition(route)).toBe(true);
  });

  it('recognizes Provider connection fields on Provider only', () => {
    expect(isProviderDefinition(provider)).toBe(true);
    expect(isChannelDefinition(provider)).toBe(false);
  });

  it('recognizes a Channel without protocol or base_url fields', () => {
    expect(isChannelDefinition(channel)).toBe(true);
    expect(isProviderDefinition(channel)).toBe(false);
  });
});
