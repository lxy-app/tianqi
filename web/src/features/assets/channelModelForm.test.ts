import { describe, expect, it } from 'vitest';
import {
  channelModelsFromDefinition,
  channelModelsToRequest,
  mergeDiscoveredChannelModels,
  validateChannelModels,
} from './channelModelForm';
import type { ChannelModelFormValue } from './channelModelForm';
import type {
  ChannelModel,
  ModelDiscoveryItem,
  ProviderModel,
} from './types';

function formModel(
  overrides: Partial<ChannelModelFormValue> = {},
): ChannelModelFormValue {
  return {
    key: 'row-1',
    provider_model_id: 'provider-model-1',
    upstream_model: 'upstream-1',
    disabled: false,
    ...overrides,
  };
}

function providerModel(
  overrides: Partial<ProviderModel> = {},
): ProviderModel {
  return {
    provider_model_id: 'provider-model-1',
    upstream_model: 'upstream-1',
    display_name: 'Model One',
    max_context_tokens: 32_000,
    max_output_tokens: 8_000,
    input_modalities: ['text'],
    reasoning: null,
    position: 0,
    ...overrides,
  };
}

function savedChannelModel(
  overrides: Partial<ChannelModel> = {},
): ChannelModel {
  return {
    channel_model_id: 'channel-model-1',
    provider_model_id: 'provider-model-1',
    upstream_model: 'upstream-1',
    disabled: false,
    position: 0,
    ...overrides,
  };
}

function discovered(upstreamModel: string): ModelDiscoveryItem {
  return {
    upstream_model: upstreamModel,
    display_name: null,
    max_context_tokens: 32_000,
    max_output_tokens: 4096,
    input_modalities: ['text'],
    reasoning_levels: [],
  };
}

describe('channelModelForm', () => {
  it('round-trips saved channel model identity and omits new row identities', () => {
    const saved = channelModelsFromDefinition([
      savedChannelModel({ disabled: true }),
    ]);
    expect(saved[0]).toMatchObject({
      key: 'saved-channel-model-1',
      channel_model_id: 'channel-model-1',
      provider_model_id: 'provider-model-1',
      upstream_model: 'upstream-1',
      disabled: true,
    });

    const request = channelModelsToRequest([
      saved[0],
      formModel({
        key: 'new-row',
        provider_model_id: 'provider-model-2',
        upstream_model: '  upstream-2  ',
      }),
    ]);

    expect(request[0]).toMatchObject({
      channel_model_id: 'channel-model-1',
      provider_model_id: 'provider-model-1',
      upstream_model: 'upstream-1',
      disabled: true,
    });
    expect(request[1]).not.toHaveProperty('channel_model_id');
    expect(request[1]).toMatchObject({
      provider_model_id: 'provider-model-2',
      upstream_model: 'upstream-2',
      disabled: false,
    });
  });

  it('validates required fields, duplicate bindings and immutable saved identity', () => {
    const errors = validateChannelModels(
      [
        formModel({
          key: 'missing',
          provider_model_id: '',
          upstream_model: '',
        }),
        formModel({
          key: 'duplicate-a',
          provider_model_id: 'provider-model-1',
          upstream_model: 'same-upstream',
        }),
        formModel({
          key: 'duplicate-b',
          provider_model_id: 'provider-model-1',
          upstream_model: 'same-upstream',
        }),
        formModel({
          key: 'immutable',
          channel_model_id: 'channel-model-1',
          provider_model_id: 'provider-model-2',
          upstream_model: 'upstream-2',
        }),
        formModel({
          key: 'unknown-catalog',
          provider_model_id: 'not-in-catalog',
          upstream_model: 'upstream-x',
        }),
      ],
      [
        providerModel(),
        providerModel({
          provider_model_id: 'provider-model-2',
          upstream_model: 'upstream-2',
        }),
      ],
      [savedChannelModel()],
    );

    expect(errors.missing.provider_model_id).toBe('请选择 Provider 模型。');
    expect(errors.missing.upstream_model).toBe('请输入实际上游模型。');
    expect(errors['duplicate-a'].provider_model_id).toBe(
      '同一渠道不能重复绑定同一 Provider 模型。',
    );
    expect(errors['duplicate-b'].upstream_model).toBe(
      '同一渠道的上游模型 ID 不能重复。',
    );
    expect(errors.immutable.provider_model_id).toBe(
      '已有渠道模型不能更换绑定的 Provider 模型；请删除该行后新增。',
    );
    expect(errors['unknown-catalog'].provider_model_id).toBe(
      '所选 Provider 模型不在该 Provider 当前目录，请重新选择。',
    );
  });

  it('allows saved identity rebinding only across Providers and still checks the new catalog', () => {
    const errors = validateChannelModels(
      [
        formModel({
          key: 'rebind',
          channel_model_id: 'channel-model-1',
          provider_model_id: 'provider-model-2',
          upstream_model: 'upstream-2',
        }),
        formModel({
          key: 'unknown-catalog',
          channel_model_id: 'channel-model-2',
          provider_model_id: 'not-in-catalog',
          upstream_model: 'upstream-x',
        }),
      ],
      [
        providerModel(),
        providerModel({
          provider_model_id: 'provider-model-2',
          upstream_model: 'upstream-2',
        }),
      ],
      [
        savedChannelModel(),
        savedChannelModel({
          channel_model_id: 'channel-model-2',
          provider_model_id: 'provider-model-old',
        }),
      ],
      true,
    );

    expect(errors.rebind).toBeUndefined();
    expect(errors['unknown-catalog'].provider_model_id).toBe(
      '所选 Provider 模型不在该 Provider 当前目录，请重新选择。',
    );
  });

  it('merges existing catalog entries and skips incomplete discoveries', () => {
    const current = [
      formModel({
        key: 'saved-keep',
        channel_model_id: 'channel-model-keep',
        provider_model_id: 'provider-model-keep',
        upstream_model: 'keep',
        disabled: true,
      }),
      formModel({
        key: 'saved-remove',
        channel_model_id: 'channel-model-remove',
        provider_model_id: 'provider-model-remove',
        upstream_model: 'remove',
      }),
    ];
    const providerModels = [
      providerModel({
        provider_model_id: 'provider-model-keep',
        upstream_model: 'keep',
      }),
      providerModel({
        provider_model_id: 'provider-model-new',
        upstream_model: 'new-model',
      }),
    ];
    const merged = mergeDiscoveredChannelModels(
      current,
      [
        discovered('keep'),
        discovered('new-model'),
        discovered('new-model'),
        {
          ...discovered('not-in-provider-catalog'),
          max_context_tokens: null,
        },
      ],
      new Set(['keep', 'new-model', 'not-in-provider-catalog']),
      providerModels,
    );

    expect(merged).toMatchObject({ added: 1, retained: 1, removed: 1, skipped: 1 });
    expect(merged.models).toHaveLength(2);
    expect(merged.models[0]).toMatchObject({
      key: 'saved-keep',
      channel_model_id: 'channel-model-keep',
      provider_model_id: 'provider-model-keep',
      upstream_model: 'keep',
      disabled: true,
    });
    expect(merged.models[1]).toMatchObject({
      provider_model_id: 'provider-model-new',
      upstream_model: 'new-model',
      disabled: false,
    });
    expect(merged.models[1].channel_model_id).toBeUndefined();
    expect(
      merged.models.map((model) => model.provider_model_id),
    ).not.toContain('not-in-provider-catalog');
  });

  it('does not add a discovered model when its Provider model is already bound', () => {
    const current = [
      formModel({
        key: 'saved-custom',
        channel_model_id: 'channel-model-custom',
        provider_model_id: 'provider-model-1',
        upstream_model: 'custom-upstream',
      }),
    ];
    const merged = mergeDiscoveredChannelModels(
      current,
      [discovered('upstream-1')],
      new Set(['custom-upstream', 'upstream-1']),
      [providerModel()],
    );

    expect(merged).toMatchObject({ added: 0, retained: 1, removed: 0, skipped: 1 });
    expect(merged.models).toHaveLength(1);
    expect(merged.models[0]).toMatchObject({
      channel_model_id: 'channel-model-custom',
      provider_model_id: 'provider-model-1',
      upstream_model: 'custom-upstream',
    });
  });

  it('registers a newly discovered catalog model and retains the existing channel model', () => {
    const merged = mergeDiscoveredChannelModels(
      [
        formModel({
          key: 'saved-flash',
          channel_model_id: 'channel-model-flash',
          provider_model_id: 'provider-model-flash',
          upstream_model: 'deepseek-flash',
        }),
      ],
      [discovered('deepseek-flash'), discovered('deepseek-v4-pro')],
      new Set(['deepseek-flash', 'deepseek-v4-pro']),
      [
        providerModel({
          provider_model_id: 'provider-model-flash',
          upstream_model: 'deepseek-flash',
        }),
      ],
    );

    expect(merged).toMatchObject({
      added: 1,
      retained: 1,
      removed: 0,
      skipped: 0,
    });
    expect(merged.models).toHaveLength(2);
    expect(merged.providerModelAdditions).toHaveLength(1);
    const addition = merged.providerModelAdditions[0];
    expect(addition).toMatchObject({
      upstream_model: 'deepseek-v4-pro',
      max_context_tokens: 32_000,
      max_output_tokens: 4096,
      input_modalities: ['text'],
      position: 1,
    });
    expect(addition.provider_model_id).toMatch(
      /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/,
    );
    expect(merged.models[1]).toMatchObject({
      provider_model_id: addition.provider_model_id,
      upstream_model: 'deepseek-v4-pro',
      disabled: false,
    });
  });

  it('does not invent Provider limits for discovered models with incomplete metadata', () => {
    const merged = mergeDiscoveredChannelModels(
      [],
      [{ ...discovered('unknown-limits'), max_context_tokens: null }],
      new Set(['unknown-limits']),
      [],
    );

    expect(merged).toMatchObject({ added: 0, skipped: 1 });
    expect(merged.models).toEqual([]);
    expect(merged.providerModelAdditions).toEqual([]);
  });
});
