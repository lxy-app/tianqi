import { describe, expect, it } from 'vitest';
import type { AssetDefinition } from './types';
import { isChannelDefinition, isProviderDefinition } from './types';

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

describe('asset definition guards', () => {
  it('recognizes Provider connection fields on Provider only', () => {
    expect(isProviderDefinition(provider)).toBe(true);
    expect(isChannelDefinition(provider)).toBe(false);
  });

  it('recognizes a Channel without protocol or base_url fields', () => {
    expect(isChannelDefinition(channel)).toBe(true);
    expect(isProviderDefinition(channel)).toBe(false);
  });
});
