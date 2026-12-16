import type {
  InputModality,
  ModelDiscoveryItem,
  ProviderModel,
  ProviderModelRequest,
  ReasoningLevel,
} from './types';

export interface ProviderReasoningLevelFormValue {
  key: string;
  level: ReasoningLevel;
  api_value: string;
}

export interface ProviderModelFormValue {
  key: string;
  provider_model_id?: string;
  upstream_model: string;
  display_name: string;
  max_context_tokens: number | null;
  max_output_tokens: number | null;
  input_modalities: InputModality[];
  reasoning_enabled: boolean;
  reasoning_levels: ProviderReasoningLevelFormValue[];
}

export interface ProviderModelFieldErrors {
  upstream_model?: string;
  max_context_tokens?: string;
  max_output_tokens?: string;
  input_modalities?: string;
  reasoning?: string;
}

export type ProviderModelFormErrors = Record<string, ProviderModelFieldErrors>;

function formKey(prefix: string) {
  const suffix =
    typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random().toString(16).slice(2)}`;
  return `${prefix}-${suffix}`;
}

export function providerModelsFromDefinition(
  models: ProviderModel[],
): ProviderModelFormValue[] {
  return models.map((model) => ({
    key: `saved-${model.provider_model_id}`,
    provider_model_id: model.provider_model_id,
    upstream_model: model.upstream_model,
    display_name: model.display_name ?? '',
    max_context_tokens: model.max_context_tokens,
    max_output_tokens: model.max_output_tokens,
    input_modalities: [...model.input_modalities],
    reasoning_enabled: model.reasoning != null,
    reasoning_levels:
      model.reasoning?.levels.map((level) => ({
        key: formKey('reasoning'),
        level: level.level,
        api_value: level.api_value ?? '',
      })) ?? [],
  }));
}

export interface ProviderModelMergeResult {
  models: ProviderModelFormValue[];
  added: number;
  retained: number;
  removed: number;
  skipped: number;
}

function discoveredModelToForm(
  model: ModelDiscoveryItem,
): ProviderModelFormValue {
  const reasoningLevels = model.reasoning_levels.map((level) => ({
    key: formKey('reasoning'),
    level: level.level,
    api_value: level.api_value ?? '',
  }));
  return {
    key: formKey('provider-model'),
    upstream_model: model.upstream_model,
    display_name: model.display_name ?? '',
    max_context_tokens: model.max_context_tokens ?? null,
    max_output_tokens: model.max_output_tokens ?? null,
    input_modalities: [...model.input_modalities],
    reasoning_enabled: reasoningLevels.length > 0,
    reasoning_levels:
      reasoningLevels.length > 0
        ? reasoningLevels
        : [{ key: formKey('reasoning'), level: 'off', api_value: '' }],
  };
}

export function mergeDiscoveredProviderModels(
  current: ProviderModelFormValue[],
  discovered: ModelDiscoveryItem[],
  selected: Set<string>,
): ProviderModelMergeResult {
  const existing = new Map(
    current.map((model) => [model.upstream_model, model] as const),
  );
  const models = current
    .filter((model) => selected.has(model.upstream_model))
    .map((model) => ({ ...model }));
  const retained = models.length;
  const removed = current.length - retained;
  let added = 0;
  let skipped = 0;
  const seen = new Set(models.map((model) => model.upstream_model));
  for (const model of discovered) {
    if (
      selected.has(model.upstream_model) &&
      !existing.has(model.upstream_model) &&
      !seen.has(model.upstream_model)
    ) {
      seen.add(model.upstream_model);
      if (models.length >= 500) {
        skipped += 1;
        continue;
      }
      models.push(discoveredModelToForm(model));
      added += 1;
    }
  }
  return { models, added, retained, removed, skipped };
}

export function validateProviderModels(
  models: ProviderModelFormValue[],
): ProviderModelFormErrors {
  const errors: ProviderModelFormErrors = {};
  const upstreamCounts = new Map<string, number>();
  for (const model of models) {
    const upstream = model.upstream_model.trim();
    if (upstream) {
      upstreamCounts.set(upstream, (upstreamCounts.get(upstream) ?? 0) + 1);
    }
  }

  for (const model of models) {
    const modelErrors: ProviderModelFieldErrors = {};
    const upstream = model.upstream_model.trim();
    if (!upstream) {
      modelErrors.upstream_model = '请输入上游模型 ID。';
    } else if (upstream.length > 256) {
      modelErrors.upstream_model = '上游模型 ID 不能超过 256 字节。';
    } else if ((upstreamCounts.get(upstream) ?? 0) > 1) {
      modelErrors.upstream_model = '同一 Provider 的上游模型 ID 不能重复。';
    }

    if (model.max_context_tokens == null) {
      modelErrors.max_context_tokens = '请输入上下文窗口。';
    } else if (
      !Number.isInteger(model.max_context_tokens) ||
      model.max_context_tokens <= 0
    ) {
      modelErrors.max_context_tokens = '上下文窗口必须为正整数。';
    }

    if (model.max_output_tokens == null) {
      modelErrors.max_output_tokens = '请输入最大输出 token 数。';
    } else if (
      !Number.isInteger(model.max_output_tokens) ||
      model.max_output_tokens <= 0
    ) {
      modelErrors.max_output_tokens = '最大输出必须为正整数。';
    } else if (
      model.max_context_tokens != null &&
      model.max_output_tokens > model.max_context_tokens
    ) {
      modelErrors.max_output_tokens = '最大输出不能超过上下文窗口。';
    }

    if (model.input_modalities.length === 0) {
      modelErrors.input_modalities = '至少选择一种输入类型。';
    }

    if (model.reasoning_enabled) {
      if (
        model.reasoning_levels.length === 0 ||
        model.reasoning_levels.length > 8
      ) {
        modelErrors.reasoning = '推理档位需要 1–8 行。';
      } else {
        const levels = new Set<ReasoningLevel>();
        for (const level of model.reasoning_levels) {
          if (levels.has(level.level)) {
            modelErrors.reasoning = '推理档位不能重复。';
            break;
          }
          levels.add(level.level);
          if (level.level !== 'off' && !level.api_value.trim()) {
            modelErrors.reasoning = `${level.level} 档需要填写 API 参数值。`;
            break;
          }
        }
      }
    }

    if (Object.keys(modelErrors).length > 0) {
      errors[model.key] = modelErrors;
    }
  }
  return errors;
}

export function providerModelsToRequest(
  models: ProviderModelFormValue[],
): ProviderModelRequest[] {
  return models.map((model) => ({
    ...(model.provider_model_id
      ? { provider_model_id: model.provider_model_id }
      : {}),
    upstream_model: model.upstream_model.trim(),
    display_name: model.display_name.trim() || null,
    max_context_tokens: model.max_context_tokens as number,
    max_output_tokens: model.max_output_tokens as number,
    input_modalities: model.input_modalities,
    reasoning: model.reasoning_enabled
      ? {
          levels: model.reasoning_levels.map((level) => ({
            level: level.level,
            api_value:
              level.level === 'off' && !level.api_value.trim()
                ? null
                : level.api_value.trim(),
          })),
        }
      : null,
  }));
}
