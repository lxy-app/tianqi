import type {
  InputModality,
  ProviderModel,
  ProviderModelRequest,
  ReasoningLevel,
} from './types';
import {
  parseTokenCount,
  tokenCountInputFromValue,
  validateTokenCountInput,
} from './tokenCountForm';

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
  max_context_tokens: string;
  max_output_tokens: string;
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
    max_context_tokens: tokenCountInputFromValue(model.max_context_tokens),
    max_output_tokens: tokenCountInputFromValue(model.max_output_tokens),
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

    const contextError = validateTokenCountInput(model.max_context_tokens, {
      required: '请输入上下文窗口。',
      invalid: '上下文窗口必须为正整数。',
      outOfRange: '上下文窗口不能超过 4294967295。',
    });
    if (contextError) modelErrors.max_context_tokens = contextError;

    const outputError = validateTokenCountInput(model.max_output_tokens, {
      required: '请输入最大输出 token 数。',
      invalid: '最大输出必须为正整数。',
      outOfRange: '最大输出不能超过 4294967295。',
    });
    if (outputError) modelErrors.max_output_tokens = outputError;

    const contextTokens = parseTokenCount(model.max_context_tokens);
    const outputTokens = parseTokenCount(model.max_output_tokens);
    if (
      !modelErrors.max_context_tokens &&
      !modelErrors.max_output_tokens &&
      contextTokens !== null &&
      outputTokens !== null &&
      outputTokens > contextTokens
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
    max_context_tokens: parseTokenCount(model.max_context_tokens) as number,
    max_output_tokens: parseTokenCount(model.max_output_tokens) as number,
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
