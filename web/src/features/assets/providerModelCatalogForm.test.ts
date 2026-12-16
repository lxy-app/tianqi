import { describe, expect, it } from 'vitest';
import {
  mergeDiscoveredProviderModels,
  type ProviderModelFormValue,
} from './providerModelCatalogForm';
import type { ModelDiscoveryItem } from './types';

function existing(id: string): ProviderModelFormValue {
  return {
    key: `saved-${id}`,
    provider_model_id: `provider-${id}`,
    upstream_model: id,
    display_name: '手工名称',
    max_context_tokens: 12345,
    max_output_tokens: 1234,
    input_modalities: ['text'],
    reasoning_enabled: false,
    reasoning_levels: [{ key: 'off-key', level: 'off', api_value: '' }],
  };
}

function discovered(id: string): ModelDiscoveryItem {
  return {
    upstream_model: id,
    display_name: `上游 ${id}`,
    max_context_tokens: 64000,
    max_output_tokens: 8000,
    input_modalities: ['text', 'image'],
    reasoning_levels: [
      { level: 'low', api_value: 'low' },
      { level: 'high', api_value: 'high' },
    ],
  };
}

describe('mergeDiscoveredProviderModels', () => {
  it('preserves existing configuration and appends selected metadata', () => {
    const current = [existing('existing-model')];
    const merged = mergeDiscoveredProviderModels(
      current,
      [discovered('existing-model'), discovered('new-model')],
      new Set(['existing-model', 'new-model']),
    );

    expect(merged).toMatchObject({ added: 1, retained: 1, removed: 0 });
    expect(merged.models).toHaveLength(2);
    expect(merged.models[0]).toMatchObject({
      key: 'saved-existing-model',
      provider_model_id: 'provider-existing-model',
      display_name: '手工名称',
      max_context_tokens: 12345,
      max_output_tokens: 1234,
    });
    expect(merged.models[1]).toMatchObject({
      upstream_model: 'new-model',
      display_name: '上游 new-model',
      max_context_tokens: 64000,
      max_output_tokens: 8000,
      input_modalities: ['text', 'image'],
      reasoning_enabled: true,
    });
    expect(merged.models[1].reasoning_levels).toMatchObject([
      { level: 'low', api_value: 'low' },
      { level: 'high', api_value: 'high' },
    ]);
  });

  it('removes only explicitly deselected models and deduplicates discovery IDs', () => {
    const merged = mergeDiscoveredProviderModels(
      [existing('keep'), existing('remove')],
      [discovered('keep'), discovered('new'), discovered('new')],
      new Set(['keep', 'new']),
    );

    expect(merged).toMatchObject({ added: 1, retained: 1, removed: 1 });
    // The backend rejects duplicates; the UI also avoids adding one defensively.
    expect(merged.models.map((model) => model.upstream_model)).toEqual([
      'keep',
      'new',
    ]);
  });

  it('enforces the 500-entry catalog limit during defensive merges', () => {
    const current = Array.from({ length: 500 }, (_, index) =>
      existing(`existing-${index}`),
    );
    const merged = mergeDiscoveredProviderModels(
      current,
      [discovered('new-model')],
      new Set([...current.map((model) => model.upstream_model), 'new-model']),
    );

    expect(merged.models).toHaveLength(500);
    expect(merged).toMatchObject({
      added: 0,
      retained: 500,
      removed: 0,
      skipped: 1,
    });
  });

  it('uses a disabled off baseline when no reasoning metadata exists', () => {
    const item = { ...discovered('plain'), reasoning_levels: [] };
    const merged = mergeDiscoveredProviderModels([], [item], new Set(['plain']));

    expect(merged.models[0].reasoning_enabled).toBe(false);
    expect(merged.models[0].reasoning_levels).toMatchObject([
      { level: 'off', api_value: '' },
    ]);
  });
});
