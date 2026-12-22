import type {
  ChannelModel,
  ChannelModelRequest,
  ModelDiscoveryItem,
  ProviderModel,
} from './types';

export interface ChannelModelFormValue {
  key: string;
  channel_model_id?: string;
  provider_model_id: string;
  upstream_model: string;
  disabled: boolean;
}

export interface ChannelModelFieldErrors {
  provider_model_id?: string;
  upstream_model?: string;
}

export type ChannelModelFormErrors = Record<string, ChannelModelFieldErrors>;

export const MAX_CHANNEL_MODELS = 500;
const MAX_PROVIDER_MODELS = 500;

function formKey() {
  const suffix =
    typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random().toString(16).slice(2)}`;
  return `channel-model-${suffix}`;
}

function providerModelId() {
  if (
    typeof crypto !== 'undefined' &&
    typeof crypto.randomUUID === 'function'
  ) {
    return crypto.randomUUID();
  }
  // This is an asset identity, not a secret; older browsers still get a UUID-shaped ID.
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (token) => {
    const random = Math.floor(Math.random() * 16);
    const value = token === 'x' ? random : (random & 0x3) | 0x8;
    return value.toString(16);
  });
}

function containsControlCharacter(value: string) {
  for (const char of value) {
    const code = char.codePointAt(0) ?? 0;
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) return true;
  }
  return false;
}

export function emptyChannelModel(): ChannelModelFormValue {
  return {
    key: formKey(),
    provider_model_id: '',
    upstream_model: '',
    disabled: false,
  };
}

export function channelModelsFromDefinition(
  models: ChannelModel[],
): ChannelModelFormValue[] {
  return models.map((model) => ({
    key: `saved-${model.channel_model_id}`,
    channel_model_id: model.channel_model_id,
    provider_model_id: model.provider_model_id,
    upstream_model: model.upstream_model,
    disabled: model.disabled,
  }));
}

export function channelModelsToRequest(
  models: ChannelModelFormValue[],
): ChannelModelRequest[] {
  return models.map((model) => ({
    ...(model.channel_model_id
      ? { channel_model_id: model.channel_model_id }
      : {}),
    provider_model_id: model.provider_model_id,
    upstream_model: model.upstream_model.trim(),
    disabled: model.disabled,
  }));
}

export function validateChannelModels(
  models: ChannelModelFormValue[],
  providerModels?: ProviderModel[],
  savedModels?: ChannelModel[],
  allowProviderModelRebind = false,
): ChannelModelFormErrors {
  const errors: ChannelModelFormErrors = {};
  const providerModelCounts = new Map<string, number>();
  const upstreamCounts = new Map<string, number>();
  const savedById = new Map(
    (savedModels ?? []).map(
      (model) => [model.channel_model_id, model] as const,
    ),
  );
  const catalog = providerModels
    ? new Set(providerModels.map((model) => model.provider_model_id))
    : undefined;

  for (const model of models) {
    if (model.provider_model_id) {
      providerModelCounts.set(
        model.provider_model_id,
        (providerModelCounts.get(model.provider_model_id) ?? 0) + 1,
      );
    }
    const upstream = model.upstream_model.trim();
    if (upstream) {
      upstreamCounts.set(upstream, (upstreamCounts.get(upstream) ?? 0) + 1);
    }
  }

  for (const model of models) {
    const modelErrors: ChannelModelFieldErrors = {};
    const upstream = model.upstream_model.trim();

    if (!model.provider_model_id) {
      modelErrors.provider_model_id = '请选择 Provider 模型。';
    } else if (model.channel_model_id) {
      const saved = savedById.get(model.channel_model_id);
      if (
        saved &&
        saved.provider_model_id !== model.provider_model_id &&
        !allowProviderModelRebind
      ) {
        modelErrors.provider_model_id =
          '已有渠道模型不能更换绑定的 Provider 模型；请删除该行后新增。';
      } else if (catalog && !catalog.has(model.provider_model_id)) {
        modelErrors.provider_model_id =
          '所选 Provider 模型不在该 Provider 当前目录，请重新选择。';
      } else if ((providerModelCounts.get(model.provider_model_id) ?? 0) > 1) {
        modelErrors.provider_model_id =
          '同一渠道不能重复绑定同一 Provider 模型。';
      }
    } else if (catalog && !catalog.has(model.provider_model_id)) {
      modelErrors.provider_model_id =
        '所选 Provider 模型不在该 Provider 当前目录，请重新选择。';
    } else if ((providerModelCounts.get(model.provider_model_id) ?? 0) > 1) {
      modelErrors.provider_model_id = '同一渠道不能重复绑定同一 Provider 模型。';
    }

    if (!upstream) {
      modelErrors.upstream_model = '请输入实际上游模型。';
    } else if (upstream.length > 256) {
      modelErrors.upstream_model = '实际上游模型不能超过 256 字节。';
    } else if (containsControlCharacter(upstream)) {
      modelErrors.upstream_model = '实际上游模型不能包含控制字符。';
    } else if ((upstreamCounts.get(upstream) ?? 0) > 1) {
      modelErrors.upstream_model = '同一渠道的上游模型 ID 不能重复。';
    }

    if (Object.keys(modelErrors).length > 0) {
      errors[model.key] = modelErrors;
    }
  }

  return errors;
}

export interface ChannelModelMergeResult {
  models: ChannelModelFormValue[];
  providerModelAdditions: ProviderModel[];
  added: number;
  retained: number;
  removed: number;
  skipped: number;
}

export function mergeDiscoveredChannelModels(
  current: ChannelModelFormValue[],
  discovered: ModelDiscoveryItem[],
  selected: Set<string>,
  providerModels: ProviderModel[],
): ChannelModelMergeResult {
  const providerModelByUpstream = new Map(
    providerModels.map(
      (model) => [model.upstream_model, model] as const,
    ),
  );
  const models = current
    .filter((model) => selected.has(model.upstream_model))
    .map((model) => ({ ...model }));
  const retained = models.length;
  const removed = current.length - retained;
  const seenUpstream = new Set(models.map((model) => model.upstream_model));
  const usedProviderModels = new Set(
    models
      .map((model) => model.provider_model_id)
      .filter((providerModelId) => providerModelId.length > 0),
  );
  const seenDiscovered = new Set<string>();
  const providerModelAdditions: ProviderModel[] = [];
  let added = 0;
  let skipped = 0;

  for (const model of discovered) {
    if (!selected.has(model.upstream_model)) continue;
    if (seenDiscovered.has(model.upstream_model)) continue;
    seenDiscovered.add(model.upstream_model);
    if (seenUpstream.has(model.upstream_model)) continue;
    let providerModel = providerModelByUpstream.get(model.upstream_model);
    const requiresProviderRegistration = !providerModel;
    if (!providerModel) {
      if (
        model.max_context_tokens == null ||
        model.max_context_tokens <= 0 ||
        model.max_output_tokens == null ||
        model.max_output_tokens <= 0 ||
        model.max_output_tokens > model.max_context_tokens ||
        model.input_modalities.length === 0 ||
        providerModels.length + providerModelAdditions.length >=
          MAX_PROVIDER_MODELS
      ) {
        skipped += 1;
        continue;
      }
      providerModel = {
        provider_model_id: providerModelId(),
        upstream_model: model.upstream_model,
        display_name: model.display_name,
        max_context_tokens: model.max_context_tokens,
        max_output_tokens: model.max_output_tokens,
        input_modalities: [...model.input_modalities],
        reasoning:
          model.reasoning_levels.length > 0
            ? {
                levels: model.reasoning_levels.map((level) => ({ ...level })),
              }
            : null,
        position: providerModels.length + providerModelAdditions.length,
      };
    }
    if (usedProviderModels.has(providerModel.provider_model_id)) {
      skipped += 1;
      continue;
    }
    if (models.length >= MAX_CHANNEL_MODELS) {
      skipped += 1;
      continue;
    }
    models.push({
      key: formKey(),
      provider_model_id: providerModel.provider_model_id,
      upstream_model: model.upstream_model,
      disabled: false,
    });
    if (requiresProviderRegistration) {
      providerModelAdditions.push(providerModel);
    }
    usedProviderModels.add(providerModel.provider_model_id);
    seenUpstream.add(model.upstream_model);
    added += 1;
  }

  return { models, providerModelAdditions, added, retained, removed, skipped };
}
