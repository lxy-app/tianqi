import { describe, expect, it } from 'vitest';
import {
  providerModelsFromDefinition,
  providerModelsToRequest,
  validateProviderModels,
} from './providerModelCatalogForm';
import type { ProviderModelFormValue } from './providerModelCatalogForm';
import type { ProviderModel } from './types';

function formModel(
  overrides: Partial<ProviderModelFormValue> = {},
): ProviderModelFormValue {
  return {
    key: 'pm-1',
    upstream_model: 'k3.1-pro',
    display_name: '',
    max_context_tokens: 32_000,
    max_output_tokens: 8_000,
    input_modalities: ['text'],
    reasoning_enabled: false,
    reasoning_levels: [{ key: 'off', level: 'off', api_value: '' }],
    ...overrides,
  };
}

function responseModel(
  overrides: Partial<ProviderModel> = {},
): ProviderModel {
  return {
    provider_model_id: 'provider-model-1',
    upstream_model: 'upstream-chat',
    display_name: 'Upstream Chat',
    max_context_tokens: 32_000,
    max_output_tokens: 8_000,
    input_modalities: ['text'],
    reasoning: {
      levels: [{ level: 'low', api_value: 'low' }],
    },
    position: 0,
    ...overrides,
  };
}

describe('providerModelCatalogForm', () => {
  it('validates required catalog metadata, duplicates and output bounds', () => {
    const errors = validateProviderModels([
      formModel({
        key: 'missing',
        upstream_model: '',
        max_context_tokens: null,
        max_output_tokens: null,
        input_modalities: [],
      }),
      formModel({
        key: 'duplicate-a',
        upstream_model: 'duplicate',
      }),
      formModel({
        key: 'duplicate-b',
        upstream_model: 'duplicate',
        max_context_tokens: 1000,
        max_output_tokens: 2000,
      }),
    ]);

    expect(errors['missing'].upstream_model).toBe('请输入上游模型 ID。');
    expect(errors['missing'].max_context_tokens).toBe('请输入上下文窗口。');
    expect(errors['missing'].max_output_tokens).toBe(
      '请输入最大输出 token 数。',
    );
    expect(errors['missing'].input_modalities).toBe(
      '至少选择一种输入类型。',
    );
    expect(errors['duplicate-a'].upstream_model).toBe(
      '同一 Provider 的上游模型 ID 不能重复。',
    );
    expect(errors['duplicate-b'].upstream_model).toBe(
      '同一 Provider 的上游模型 ID 不能重复。',
    );
    expect(errors['duplicate-b'].max_output_tokens).toBe(
      '最大输出不能超过上下文窗口。',
    );
  });

  it('maps saved catalog metadata into form values and back into request bodies', () => {
    const form = providerModelsFromDefinition([responseModel()]);
    expect(form).toHaveLength(1);
    expect(form[0]).toMatchObject({
      key: 'saved-provider-model-1',
      provider_model_id: 'provider-model-1',
      upstream_model: 'upstream-chat',
      display_name: 'Upstream Chat',
      max_context_tokens: 32_000,
      max_output_tokens: 8_000,
      input_modalities: ['text'],
      reasoning_enabled: true,
    });
    expect(form[0].reasoning_levels).toMatchObject([
      { level: 'low', api_value: 'low' },
    ]);

    const request = providerModelsToRequest([
      { ...form[0], upstream_model: '  upstream-chat  ' },
      formModel({
        key: 'new',
        upstream_model: ' new-model ',
        reasoning_enabled: true,
        reasoning_levels: [
          { key: 'off', level: 'off', api_value: '' },
          { key: 'high', level: 'high', api_value: ' high ' },
        ],
      }),
    ]);

    expect(request[0]).toMatchObject({
      provider_model_id: 'provider-model-1',
      upstream_model: 'upstream-chat',
      reasoning: { levels: [{ level: 'low', api_value: 'low' }] },
    });
    expect(request[1]).not.toHaveProperty('provider_model_id');
    expect(request[1]).toMatchObject({
      upstream_model: 'new-model',
      reasoning: {
        levels: [
          { level: 'off', api_value: null },
          { level: 'high', api_value: 'high' },
        ],
      },
    });
  });
});
