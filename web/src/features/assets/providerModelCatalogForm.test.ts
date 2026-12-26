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
    max_context_tokens: '32000',
    max_output_tokens: '8000',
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
        max_context_tokens: '',
        max_output_tokens: '',
        input_modalities: [],
      }),
      formModel({
        key: 'duplicate-a',
        upstream_model: 'duplicate',
      }),
      formModel({
        key: 'duplicate-b',
        upstream_model: 'duplicate',
        max_context_tokens: '1000',
        max_output_tokens: '2000',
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
      max_context_tokens: '32000',
      max_output_tokens: '8000',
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

  it('normalizes binary K/M token counts and compares parsed values', () => {
    const valid = formModel({
      key: 'friendly',
      max_context_tokens: ' 1m ',
      max_output_tokens: '128k',
    });
    expect(validateProviderModels([valid])).toEqual({});
    expect(providerModelsToRequest([valid])[0]).toMatchObject({
      max_context_tokens: 1_048_576,
      max_output_tokens: 131_072,
    });

    const maxU32 = formModel({
      key: 'max-u32',
      max_context_tokens: '4294967295',
      max_output_tokens: '4095M',
    });
    expect(validateProviderModels([maxU32])).toEqual({});
    expect(providerModelsToRequest([maxU32])[0]).toMatchObject({
      max_context_tokens: 4_294_967_295,
      max_output_tokens: 4095 * 1_048_576,
    });

    const errors = validateProviderModels([
      formModel({
        key: 'output-exceeds',
        max_context_tokens: '128K',
        max_output_tokens: '1M',
      }),
      formModel({
        key: 'context-overflow',
        max_context_tokens: '4096M',
        max_output_tokens: '1K',
      }),
      formModel({
        key: 'output-overflow',
        max_context_tokens: '1M',
        max_output_tokens: '4294967296',
      }),
      formModel({
        key: 'fractional',
        max_context_tokens: '1.5M',
        max_output_tokens: '0.5K',
      }),
      formModel({
        key: 'suffix',
        max_context_tokens: '1G',
        max_output_tokens: '128 Token',
      }),
    ]);

    expect(errors['output-exceeds'].max_output_tokens).toBe(
      '最大输出不能超过上下文窗口。',
    );
    expect(errors['context-overflow'].max_context_tokens).toBe(
      '上下文窗口不能超过 4294967295。',
    );
    expect(errors['output-overflow'].max_output_tokens).toBe(
      '最大输出不能超过 4294967295。',
    );
    expect(errors['fractional'].max_context_tokens).toBe(
      '上下文窗口必须为正整数。',
    );
    expect(errors['fractional'].max_output_tokens).toBe(
      '最大输出必须为正整数。',
    );
    expect(errors['suffix'].max_context_tokens).toBe(
      '上下文窗口必须为正整数。',
    );
    expect(errors['suffix'].max_output_tokens).toBe(
      '最大输出必须为正整数。',
    );
  });
});
