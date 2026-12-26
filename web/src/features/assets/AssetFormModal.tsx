import { PlusOutlined } from '@ant-design/icons';
import { useContext, useId, useRef, useState } from 'react';
import {
  Alert,
  Button,
  Flex,
  Form,
  Input,
  InputNumber,
  Modal,
  Radio,
  Select,
  Space,
  Tooltip,
  Typography,
} from 'antd';
import { ApiError, getErrorMessage } from '../../shared/api/errors';
import { SessionContext } from '../auth/session-context';
import { useGroupsQuery } from '../governance/queries';
import { disambiguateGroupLabels } from '../governance/groupLabels';
import { createAsset, discoverChannelModels, updateAsset } from './api';
import { ChannelModelEditor } from './ChannelModelEditor';
import { ModelDiscoveryModal } from './ModelDiscoveryModal';
import { ProviderModelCatalog } from './ProviderModelCatalog';
import {
  MAX_CHANNEL_MODELS,
  channelModelsFromDefinition,
  channelModelsToRequest,
  emptyChannelModel,
  mergeDiscoveredChannelModels,
  validateChannelModels,
} from './channelModelForm';
import type {
  ChannelModelFormErrors,
  ChannelModelFormValue,
} from './channelModelForm';
import {
  providerModelsFromDefinition,
  providerModelsToRequest,
  validateProviderModels,
} from './providerModelCatalogForm';
import type {
  ProviderModelFormErrors,
  ProviderModelFormValue,
} from './providerModelCatalogForm';
import { assetKindConfigs } from './config';
import {
  emptyModelPricing,
  hasModelPricingErrors,
  modelPricingFromDefinition,
  modelPricingToRequest,
  validateModelPricing,
} from './modelPricingForm';
import type {
  ModelPricingFormErrors,
  ModelPricingFormValue,
} from './modelPricingForm';
import {
  emptyRouteScope,
  groupMissingModelGrant,
  routeScopeFromDefinition,
  routeScopeToRequest,
  validateRouteScope,
} from './routeScopeForm';
import type {
  RouteScopeFormValue,
  RouteScopeKind,
} from './routeScopeForm';
import {
  TOKEN_COUNT_HELP,
  parseTokenCount,
  tokenCountInputFromValue,
  validateTokenCountInput,
} from './tokenCountForm';
import {
  useAssetQuery,
  useEnabledAssetsQuery,
  useEnabledChannelOptionsQuery,
} from './queries';
import type { EnabledChannelOption } from './queries';
import type {
  Asset,
  AssetKind,
  AssetMutationResponse,
  AssetSummary,
  CreateAssetRequest,
  Currency,
  ModelDiscoveryResponse,
  ProviderModel,
  ProviderProtocol,
  UpdateAssetRequest,
} from './types';
import {
  isChannelDefinition,
  isModelDefinition,
  isProviderDefinition,
  isRouteDefinition,
} from './types';

// Transport limits are not model capabilities. Keep the legacy API field
// pinned to the gateway ceiling instead of exposing it in model forms.
const MODEL_REQUEST_BYTES = 4_194_304;
const MAX_ROUTE_CANDIDATES = 32;

export interface AssetFormModalProps {
  kind: AssetKind;
  open: boolean;
  mode: 'create' | 'edit';
  asset?: Asset;
  tenantId?: string;
  routeGroupId?: string;
  routePriority?: number | null;
  onClose: () => void;
  onSuccess: (mutation: AssetMutationResponse) => void;
}

interface CandidateFormValue {
  key: string;
  provider_id: string;
  channel_id: string;
  channel_model_id: string;
  weight: number | null;
}

interface AssetFormValues extends RouteScopeFormValue {
  name: string;
  display_name: string;
  max_context_tokens: string;
  pricing: ModelPricingFormValue;
  provider_id: string;
  protocol: ProviderProtocol;
  base_url: string;
  account_label: string;
  plan_label: string;
  providerModels: ProviderModelFormValue[];
  providerModelAdditions: ProviderModel[];
  channelModels: ChannelModelFormValue[];
  model_id: string;
  candidates: CandidateFormValue[];
}

interface CandidateFormError {
  provider_id?: string;
  channel_id?: string;
  channel_model_id?: string;
  weight?: string;
}

interface AssetFormErrors {
  name?: string;
  display_name?: string;
  max_context_tokens?: string;
  pricing: ModelPricingFormErrors;
  provider_id?: string;
  base_url?: string;
  account_label?: string;
  plan_label?: string;
  model_id?: string;
  group_id?: string;
  priority?: string;
  form?: string;
  providerModels: ProviderModelFormErrors;
  channelModels: ChannelModelFormErrors;
  candidates: Record<string, CandidateFormError>;
}

interface FormValidationContext {
  channelProviderModels?: ProviderModel[];
  routeChannels?: EnabledChannelOption[];
}

interface InitialFormState {
  values: AssetFormValues;
  error: string | null;
}

function emptyCandidate(key = 'candidate-0'): CandidateFormValue {
  return {
    key,
    provider_id: '',
    channel_id: '',
    channel_model_id: '',
    weight: null,
  };
}

function emptyValues(): AssetFormValues {
  return {
    name: '',
    display_name: '',
    max_context_tokens: '',
    pricing: emptyModelPricing(),
    provider_id: '',
    protocol: 'openai_compatible',
    base_url: '',
    account_label: '',
    plan_label: '',
    providerModels: [],
    providerModelAdditions: [],
    channelModels: [],
    model_id: '',
    candidates: [emptyCandidate()],
    ...emptyRouteScope(),
  };
}

interface RouteCreatePreset {
  routeGroupId?: string;
  routePriority?: number | null;
}

function initialFormState(
  kind: AssetKind,
  mode: 'create' | 'edit',
  asset?: Asset,
  routePreset?: RouteCreatePreset,
): InitialFormState {
  const values = emptyValues();
  values.name = mode === 'edit' ? (asset?.name ?? '') : '';

  if (mode === 'create') {
    // Presets only apply when creating a Route; editing always uses the definition.
    if (kind === 'route' && routePreset) {
      if (routePreset.routeGroupId) {
        values.route_scope = 'group';
        values.group_id = routePreset.routeGroupId;
        values.priority = routePreset.routePriority ?? 10;
      } else if (routePreset.routePriority != null) {
        values.priority = routePreset.routePriority;
      }
    }
    return { values, error: null };
  }
  if (!asset) return { values, error: '缺少要编辑的资产，请关闭后重试。' };

  const definition = asset.definition;
  if (kind === 'model' && isModelDefinition(definition)) {
    values.display_name = definition.display_name ?? '';
    values.max_context_tokens = tokenCountInputFromValue(
      definition.max_context_tokens,
    );
    values.pricing = modelPricingFromDefinition(definition.pricing);
  } else if (kind === 'provider' && isProviderDefinition(definition)) {
    values.display_name = definition.display_name ?? '';
    values.protocol = definition.protocol;
    values.base_url = definition.base_url;
    values.providerModels = providerModelsFromDefinition(definition.models);
  } else if (kind === 'channel' && isChannelDefinition(definition)) {
    values.provider_id = definition.provider_id;
    values.account_label = definition.account_label ?? '';
    values.plan_label = definition.plan_label ?? '';
    values.channelModels = channelModelsFromDefinition(definition.models);
  } else if (kind === 'route' && isRouteDefinition(definition)) {
    values.model_id = definition.model_id;
    const scope = routeScopeFromDefinition(definition);
    values.route_scope = scope.route_scope;
    values.group_id = scope.group_id;
    values.priority = scope.priority;
    values.candidates = definition.candidates.map((candidate, index) => ({
      key: `candidate-${index}`,
      provider_id: '',
      channel_id: candidate.channel_id,
      channel_model_id: candidate.channel_model_id ?? '',
      weight: candidate.weight,
    }));
    if (values.candidates.length === 0) values.candidates = [emptyCandidate()];
  } else {
    return { values, error: '资产定义与类型不匹配，请关闭后重试。' };
  }

  return { values, error: null };
}

function positiveIntegerError(value: number | null, label: string) {
  if (value === null) return `请输入${label}。`;
  if (!Number.isInteger(value) || value <= 0) return `${label}必须为正整数。`;
  return undefined;
}

const MODEL_ID_PATTERN = /^[a-z][a-z0-9._-]{0,63}$/;

function displayNameError(value: string) {
  return [...value.trim()].length > 100
    ? '显示名称不能超过 100 个字符。'
    : undefined;
}

function nameLabel(kind: AssetKind) {
  if (kind === 'provider') return 'Provider ID';
  if (kind === 'model') return '模型 ID';
  return '名称';
}

function nameHelp(kind: AssetKind, mode: 'create' | 'edit') {
  if (kind === 'provider') return '保存后不可修改，用于唯一标识该 Provider。';
  if (kind === 'model') {
    return '调用方在 /v1/messages 的 model 字段和 /v1/models 的 id 中使用；修改后旧名称立即失效，路由和用户组授权不受影响。';
  }
  return mode === 'edit' ? '保存后不可修改。' : undefined;
}

function validateForm(
  kind: AssetKind,
  mode: 'create' | 'edit',
  values: AssetFormValues,
  asset: Asset | undefined,
  context: FormValidationContext = {},
): AssetFormErrors {
  const errors: AssetFormErrors = {
    candidates: {},
    providerModels: {},
    channelModels: {},
    pricing: {},
  };

  const name = values.name.trim();
  if (mode === 'create' || kind === 'model') {
    if (!name) {
      errors.name = kind === 'model' ? '请输入模型 ID。' : '请输入名称。';
    } else if (kind === 'model' && !MODEL_ID_PATTERN.test(name)) {
      errors.name =
        '模型 ID 必须以小写字母开头，只能包含小写字母、数字、点、下划线和连字符，最长 64 个字符。';
    }
  }

  if (kind === 'model') {
    errors.display_name = displayNameError(values.display_name);
    errors.max_context_tokens = validateTokenCountInput(
      values.max_context_tokens,
      {
        required: '请输入最大上下文 Token 数。',
        invalid: '最大上下文 Token 数必须为正整数。',
        outOfRange: '最大上下文 Token 数不能超过 4294967295。',
      },
    );
    errors.pricing = validateModelPricing(values.pricing);
  }

  if (kind === 'provider') {
    errors.display_name = displayNameError(values.display_name);
    if (!values.base_url.trim()) errors.base_url = '请输入固定 Base URL。';
    if (values.providerModels.length > 500) {
      errors.form = '上游模型目录最多 500 个，请减少选择后再保存。';
    }
    errors.providerModels = validateProviderModels(values.providerModels);
    if (Object.keys(errors.providerModels).length > 0 && !errors.form) {
      errors.form = '请完善模型目录中的必填配置。';
    }
  }

  if (kind === 'channel') {
    const savedChannel =
      mode === 'edit' && asset && isChannelDefinition(asset.definition)
        ? asset.definition
        : undefined;
    if (!values.provider_id) {
      errors.provider_id = '请选择 Provider。';
    }
    const providerChanged =
      savedChannel !== undefined &&
      values.provider_id !== savedChannel.provider_id;
    if (values.account_label.trim().length > 100) {
      errors.account_label = '账号标签不能超过 100 个字符。';
    }
    if (values.plan_label.trim().length > 100) {
      errors.plan_label = '套餐标签不能超过 100 个字符。';
    }
    if (values.channelModels.length > MAX_CHANNEL_MODELS) {
      errors.form = '渠道模型最多 500 个，请减少选择后再保存。';
    }
    errors.channelModels = validateChannelModels(
      values.channelModels,
      context.channelProviderModels,
      savedChannel?.models,
      providerChanged,
    );
    if (Object.keys(errors.channelModels).length > 0 && !errors.form) {
      errors.form = '请完善渠道模型中的必填配置。';
    }
  }

  if (kind === 'route') {
    if (!values.model_id) errors.model_id = '请选择已启用的 Model。';
    const scopeErrors = validateRouteScope(values);
    errors.group_id = scopeErrors.group_id;
    errors.priority = scopeErrors.priority;
    if (values.candidates.length === 0) {
      errors.form = '路由至少需要一个候选渠道。';
    } else if (values.candidates.length > MAX_ROUTE_CANDIDATES) {
      errors.form = '候选渠道最多 32 行。';
    }

    const channelCounts = new Map<string, number>();
    for (const candidate of values.candidates) {
      if (candidate.channel_id) {
        channelCounts.set(
          candidate.channel_id,
          (channelCounts.get(candidate.channel_id) ?? 0) + 1,
        );
      }
    }
    const channelMap = context.routeChannels
      ? new Map(context.routeChannels.map((channel) => [channel.id, channel] as const))
      : undefined;

    for (const candidate of values.candidates) {
      const candidateError: CandidateFormError = {};
      if (!candidate.provider_id && !candidate.channel_id) {
        candidateError.provider_id = '请选择 Provider。';
      }
      const selectedChannel =
        channelMap && candidate.channel_id
          ? channelMap.get(candidate.channel_id)
          : undefined;
      if (!candidate.channel_id) {
        candidateError.channel_id = '请选择渠道。';
      } else if (channelMap && !selectedChannel) {
        candidateError.channel_id = '所选渠道不可用，请重新选择。';
      } else if (
        selectedChannel &&
        candidate.provider_id &&
        selectedChannel.provider_id !== candidate.provider_id
      ) {
        candidateError.channel_id = '所选渠道不属于该 Provider，请重新选择。';
      }
      if (
        candidate.channel_id &&
        (channelCounts.get(candidate.channel_id) ?? 0) > 1
      ) {
        candidateError.channel_id = '候选渠道不能重复。';
      }
      if (!candidate.channel_model_id) {
        candidateError.channel_model_id = '请选择渠道模型。';
      } else if (selectedChannel) {
        const selectedModel = selectedChannel.models.find(
          (model) => model.channel_model_id === candidate.channel_model_id,
        );
        if (!selectedModel || selectedModel.disabled) {
          candidateError.channel_model_id =
            '所选渠道模型不可用，请重新选择。';
        }
      }
      candidateError.weight = positiveIntegerError(candidate.weight, '权重');
      if (
        candidateError.provider_id ||
        candidateError.channel_id ||
        candidateError.channel_model_id ||
        candidateError.weight
      ) {
        errors.candidates[candidate.key] = candidateError;
      }
    }
  }

  return errors;
}

function hasValidationErrors(errors: AssetFormErrors) {
  return (
    Object.entries(errors).some(
      ([key, message]) =>
        key !== 'candidates' &&
        key !== 'providerModels' &&
        key !== 'channelModels' &&
        key !== 'pricing' &&
        Boolean(message),
    ) ||
    Object.keys(errors.candidates).length > 0 ||
    Object.keys(errors.providerModels).length > 0 ||
    Object.keys(errors.channelModels).length > 0 ||
    hasModelPricingErrors(errors.pricing)
  );
}

function isEnabledAsset(asset: AssetSummary, kind: AssetKind) {
  return asset.kind === kind && asset.disabled_at == null;
}

function enabledOptions(items: AssetSummary[] | undefined, kind: AssetKind) {
  return (items ?? [])
    .filter((asset) => isEnabledAsset(asset, kind))
    .map((asset) => ({ value: asset.id, label: asset.name }));
}

interface RouteFieldsProps {
  values: AssetFormValues;
  errors: AssetFormErrors;
  onChange: (values: AssetFormValues) => void;
  canWrite: boolean;
  tenantId?: string;
  channelOptions: EnabledChannelOption[];
  channelOptionsPending: boolean;
  channelOptionsError: unknown;
  onRetryChannelOptions: () => void;
}

function RouteFields({
  values,
  errors,
  onChange,
  canWrite,
  tenantId,
  channelOptions,
  channelOptionsPending,
  channelOptionsError,
  onRetryChannelOptions,
}: RouteFieldsProps) {
  const modelsQuery = useEnabledAssetsQuery('model', true, tenantId);
  const providersQuery = useEnabledAssetsQuery('provider', true, tenantId);
  const groupsQuery = useGroupsQuery(
    canWrite && values.route_scope === 'group',
    tenantId,
  );
  const nextCandidateKey = useRef(values.candidates.length);
  const channelLookup = new Map(
    channelOptions.map((channel) => [channel.id, channel] as const),
  );
  const groupItems = groupsQuery.data?.items ?? [];
  const groupLabels = disambiguateGroupLabels(groupItems);
  const groupOptions = groupItems.map((group) => ({
    value: group.id,
    label: groupLabels.get(group.id) ?? group.name,
  }));
  if (
    values.group_id &&
    !groupOptions.some((option) => option.value === values.group_id)
  ) {
    groupOptions.unshift({
      value: values.group_id,
      label: values.group_id,
    });
  }
  const selectedGroup = groupsQuery.data?.items.find(
    (group) => group.id === values.group_id,
  );
  const missingModelGrant =
    values.route_scope === 'group' &&
    groupMissingModelGrant(selectedGroup, values.model_id);

  const updateCandidate = (
    key: string,
    patch: Partial<Omit<CandidateFormValue, 'key'>>,
  ) => {
    onChange({
      ...values,
      candidates: values.candidates.map((candidate) =>
        candidate.key === key ? { ...candidate, ...patch } : candidate,
      ),
    });
  };

  const moveCandidate = (index: number, offset: -1 | 1) => {
    const target = index + offset;
    if (target < 0 || target >= values.candidates.length) return;
    const candidates = [...values.candidates];
    [candidates[index], candidates[target]] = [
      candidates[target],
      candidates[index],
    ];
    onChange({ ...values, candidates });
  };

  return (
    <>
      <Form.Item
        label="作用域"
        required
        help={
          values.route_scope === 'group'
            ? '用户组路由只对属于该组且组已授权此模型的请求生效。'
            : '默认路由在未命中任何已授权用户组路由时使用；切换为默认路由后会清空优先级。'
        }
      >
        <Radio.Group
          aria-label="作用域"
          value={values.route_scope}
          disabled={!canWrite}
          onChange={(event) => {
            const route_scope = event.target.value as RouteScopeKind;
            onChange({
              ...values,
              route_scope,
              priority: route_scope === 'default' ? null : values.priority,
            });
          }}
          options={[
            { value: 'default', label: '默认路由' },
            { value: 'group', label: '用户组路由' },
          ]}
        />
      </Form.Item>
      {values.route_scope === 'group' ? (
        <>
          <Form.Item
            label="用户组"
            required
            validateStatus={errors.group_id ? 'error' : undefined}
            help={
              errors.group_id ??
              'IdP 组成员来自登录同步，本地组成员在「分组管理」维护；组的模型授权可在组详情或「访问治理」中维护。'
            }
          >
            <Select
              aria-label="用户组"
              placeholder="选择用户组"
              showSearch
              optionFilterProp="label"
              value={values.group_id || undefined}
              disabled={!canWrite}
              loading={groupsQuery.isPending || groupsQuery.isFetching}
              options={groupOptions}
              onChange={(group_id) => onChange({ ...values, group_id })}
            />
          </Form.Item>
          {groupsQuery.isError ? (
            <Alert
              type="error"
              showIcon
              title="无法加载用户组选项"
              description={getErrorMessage(groupsQuery.error)}
              action={
                <Button
                  size="small"
                  onClick={() => void groupsQuery.refetch()}
                >
                  重试
                </Button>
              }
            />
          ) : null}
          <Form.Item
            label="优先级"
            required
            validateStatus={errors.priority ? 'error' : undefined}
            help={
              errors.priority ??
              '1–10000 的整数，数字越小优先级越高；同一模型下启用的组路由优先级不可重复。'
            }
          >
            <InputNumber
              aria-label="优先级"
              value={values.priority}
              step={1}
              disabled={!canWrite}
              placeholder="例如 10"
              onChange={(priority) => onChange({ ...values, priority })}
              style={{ width: '100%' }}
            />
          </Form.Item>
          <Alert
            type="info"
            showIcon
            title="组路由命中后不跨组降级"
            description="多组用户命中多条组路由时只选优先级数字最小的一条；未命中组路由时才使用默认路由。选中组路由后发生候选、凭证或上游故障不会改走其他组或默认路由。"
            style={{ marginBottom: 16 }}
          />
          {missingModelGrant ? (
            <Alert
              type="warning"
              showIcon
              title="所选用户组尚未授权该模型，组路由暂不生效"
              description="运行时必须同时满足组成员关系、组模型授权与启用路由。请先在「访问治理」为该组授权所选 Model，或更换用户组 / Model。"
              style={{ marginBottom: 16 }}
            />
          ) : null}
        </>
      ) : null}
      <Form.Item
        label="已启用的 Model"
        required
        validateStatus={errors.model_id ? 'error' : undefined}
        help={errors.model_id}
      >
        <Select
          aria-label="已启用的 Model"
          placeholder="选择 Model"
          showSearch
          optionFilterProp="label"
          value={values.model_id || undefined}
          loading={modelsQuery.isPending || modelsQuery.isFetching}
          options={enabledOptions(modelsQuery.data?.items, 'model')}
          onChange={(model_id) => onChange({ ...values, model_id })}
        />
      </Form.Item>
      {modelsQuery.isError ? (
        <Alert
          type="error"
          showIcon
          title="无法加载 Model 选项"
          description={getErrorMessage(modelsQuery.error)}
          action={
            <Button size="small" onClick={() => void modelsQuery.refetch()}>
              重试
            </Button>
          }
        />
      ) : null}
      {providersQuery.isError ? (
        <Alert
          type="error"
          showIcon
          title="无法加载 Provider 选项"
          description={getErrorMessage(providersQuery.error)}
          action={
            <Button size="small" onClick={() => void providersQuery.refetch()}>
              重试
            </Button>
          }
        />
      ) : null}
      {channelOptionsError ? (
        <Alert
          type="error"
          showIcon
          title="无法加载渠道选项"
          description={getErrorMessage(channelOptionsError)}
          action={
            <Button size="small" onClick={onRetryChannelOptions}>
              重试
            </Button>
          }
        />
      ) : null}

      <Typography.Text strong>候选渠道（按顺序排列）</Typography.Text>
      <Typography.Text type="secondary">
        权重为正整数且渠道不重复；渠道必须属于所选 Provider，已禁用的渠道或渠道模型不可选。服务端校验仍是最终边界。
      </Typography.Text>
      {values.candidates.map((candidate, index) => {
        const candidateError = errors.candidates[candidate.key];
        const selectedChannel = candidate.channel_id
          ? channelLookup.get(candidate.channel_id)
          : undefined;
        const resolvedProviderId =
          candidate.provider_id || selectedChannel?.provider_id || '';
        const providerChannels = resolvedProviderId
          ? channelOptions.filter(
              (channel) => channel.provider_id === resolvedProviderId,
            )
          : [];
        const channelModels = selectedChannel
          ? selectedChannel.models.filter((model) => !model.disabled)
          : [];
        return (
          <div
            key={candidate.key}
            role="group"
            aria-label={`候选渠道第 ${index + 1} 行`}
            style={{ borderBottom: '1px solid var(--tq-border)', paddingBottom: 12 }}
          >
            <Flex gap="small" align="flex-start" wrap>
              <Form.Item
                label={`Provider ${index + 1}`}
                required
                validateStatus={
                  candidateError?.provider_id ? 'error' : undefined
                }
                help={candidateError?.provider_id}
                style={{ flex: '1 1 220px', minWidth: 200 }}
              >
                <Select
                  aria-label={`候选 Provider ${index + 1}`}
                  placeholder="选择已启用的 Provider"
                  showSearch
                  optionFilterProp="label"
                  value={resolvedProviderId || undefined}
                  loading={providersQuery.isPending || providersQuery.isFetching}
                  options={enabledOptions(providersQuery.data?.items, 'provider')}
                  onChange={(provider_id) =>
                    updateCandidate(candidate.key, {
                      provider_id,
                      channel_id: '',
                      channel_model_id: '',
                    })
                  }
                />
              </Form.Item>
              <Form.Item
                label={`渠道 ${index + 1}`}
                required
                validateStatus={
                  candidateError?.channel_id ? 'error' : undefined
                }
                help={candidateError?.channel_id}
                style={{ flex: '1 1 220px', minWidth: 200 }}
              >
                <Select
                  aria-label={`候选渠道 ${index + 1}`}
                  placeholder={
                    !resolvedProviderId
                      ? '先选择 Provider'
                      : channelOptionsPending
                        ? '正在加载渠道'
                        : '选择已启用的渠道'
                  }
                  showSearch
                  optionFilterProp="label"
                  value={candidate.channel_id || undefined}
                  disabled={!resolvedProviderId || channelOptionsPending}
                  loading={channelOptionsPending}
                  options={providerChannels.map((channel) => ({
                    value: channel.id,
                    label: channel.name,
                  }))}
                  onChange={(channel_id) =>
                    updateCandidate(candidate.key, {
                      provider_id: resolvedProviderId,
                      channel_id,
                      channel_model_id: '',
                    })
                  }
                />
              </Form.Item>
              <Form.Item
                label={`渠道模型 ${index + 1}`}
                required
                validateStatus={
                  candidateError?.channel_model_id ? 'error' : undefined
                }
                help={candidateError?.channel_model_id}
                style={{ flex: '1 1 220px', minWidth: 200 }}
              >
                <Select
                  aria-label={`候选渠道模型 ${index + 1}`}
                  placeholder={
                    !candidate.channel_id
                      ? '先选择渠道'
                      : channelOptionsPending
                        ? '正在加载渠道模型'
                        : channelModels.length === 0
                          ? '该渠道暂无可用渠道模型'
                          : '选择渠道模型'
                  }
                  showSearch
                  optionFilterProp="label"
                  value={candidate.channel_model_id || undefined}
                  disabled={!selectedChannel || channelOptionsPending}
                  loading={channelOptionsPending}
                  options={channelModels.map((model) => ({
                    value: model.channel_model_id,
                    label: model.upstream_model,
                  }))}
                  onChange={(channel_model_id) =>
                    updateCandidate(candidate.key, { channel_model_id })
                  }
                />
              </Form.Item>
              <Form.Item
                label="权重"
                required
                validateStatus={candidateError?.weight ? 'error' : undefined}
                help={candidateError?.weight}
                style={{ width: 130 }}
              >
                <InputNumber
                  aria-label={`候选权重 ${index + 1}`}
                  value={candidate.weight}
                  onChange={(weight) =>
                    updateCandidate(candidate.key, { weight })
                  }
                  style={{ width: '100%' }}
                />
              </Form.Item>
              <Space size={4} style={{ paddingTop: 30 }}>
                <Button
                  size="small"
                  aria-label={`上移候选渠道 ${index + 1}`}
                  disabled={index === 0}
                  onClick={() => moveCandidate(index, -1)}
                >
                  ↑
                </Button>
                <Button
                  size="small"
                  aria-label={`下移候选渠道 ${index + 1}`}
                  disabled={index === values.candidates.length - 1}
                  onClick={() => moveCandidate(index, 1)}
                >
                  ↓
                </Button>
                <Button
                  size="small"
                  danger
                  aria-label={`删除候选渠道 ${index + 1}`}
                  disabled={values.candidates.length === 1}
                  onClick={() =>
                    onChange({
                      ...values,
                      candidates: values.candidates.filter(
                        ({ key }) => key !== candidate.key,
                      ),
                    })
                  }
                >
                  删除
                </Button>
              </Space>
            </Flex>
          </div>
        );
      })}
      <Button
        aria-label="添加候选渠道"
        disabled={values.candidates.length >= MAX_ROUTE_CANDIDATES}
        onClick={() => {
          const key = `candidate-${nextCandidateKey.current}`;
          nextCandidateKey.current += 1;
          onChange({
            ...values,
            candidates: [...values.candidates, emptyCandidate(key)],
          });
        }}
      >
        添加候选渠道
      </Button>
    </>
  );
}

function AssetFormModalSession(props: AssetFormModalProps) {
  const {
    kind,
    open,
    mode,
    asset,
    tenantId,
    routeGroupId,
    routePriority,
    onClose,
    onSuccess,
  } = props;
  const session = useContext(SessionContext);
  const canWrite = session
    ? session.user.roles.includes('platform_admin')
    : true;
  const [initial] = useState(() =>
    initialFormState(kind, mode, asset, {
      routeGroupId,
      routePriority,
    }),
  );
  const [values, setValues] = useState<AssetFormValues>(initial.values);
  const [channelProviderTouched, setChannelProviderTouched] = useState(false);
  const [validated, setValidated] = useState(false);
  const [mutationError, setMutationError] = useState<unknown>(null);
  const [pending, setPending] = useState(false);
  const [discoveryOpen, setDiscoveryOpen] = useState(false);
  const [discoveryPending, setDiscoveryPending] = useState(false);
  const [discoveryResult, setDiscoveryResult] =
    useState<ModelDiscoveryResponse | null>(null);
  const [discoveryError, setDiscoveryError] = useState<unknown>(null);
  const [catalogSummary, setCatalogSummary] = useState<{
    message: string;
    warning: boolean;
  } | null>(null);
  const pendingRef = useRef(false);
  const discoveryRequest = useRef(0);
  const openedAssetId = useRef(asset?.id);
  const formId = useId();

  const providerDetailQuery = useAssetQuery(
    'provider',
    kind === 'channel' ? values.provider_id : '',
  );
  const enabledProvidersQuery = useEnabledAssetsQuery(
    'provider',
    kind === 'channel',
    tenantId,
  );
  const enabledChannelsQuery = useEnabledChannelOptionsQuery(
    kind === 'route',
    tenantId,
  );

  const providerDetail = providerDetailQuery.data;
  const channelProviderDefinition =
    providerDetail && isProviderDefinition(providerDetail.definition)
      ? providerDetail.definition
      : undefined;
  const channelProviderModels = channelProviderDefinition
    ? [
        ...channelProviderDefinition.models,
        ...values.providerModelAdditions.filter(
          (addition) =>
            !channelProviderDefinition.models.some(
              (model) =>
                model.provider_model_id === addition.provider_model_id,
            ),
        ),
      ]
    : undefined;
  const channelProviderLabel = providerDetail
    ? channelProviderDefinition?.display_name ?? providerDetail.name
    : values.provider_id;
  const providerModelsPending =
    kind === 'channel' &&
    Boolean(values.provider_id) &&
    (providerDetailQuery.isPending || providerDetailQuery.isFetching);
  const providerModelsError =
    kind === 'channel' && values.provider_id && providerDetailQuery.isError
      ? providerDetailQuery.error
      : undefined;

  const errors: AssetFormErrors = validated
    ? validateForm(kind, mode, values, asset, {
        channelProviderModels,
        routeChannels: enabledChannelsQuery.data,
      })
    : { candidates: {}, providerModels: {}, channelModels: {}, pricing: {} };
  const config = assetKindConfigs[kind];
  const unknownMutationOutcome =
    mutationError != null &&
    (!(mutationError instanceof ApiError) || mutationError.status === 503);
  const title = mode === 'create' ? config.createLabel : `编辑${config.title}`;
  const channelDefinition =
    kind === 'channel' && asset && isChannelDefinition(asset.definition)
      ? asset.definition
      : undefined;
  const channelProviderChanged =
    mode === 'edit' &&
    channelDefinition !== undefined &&
    values.provider_id !== channelDefinition.provider_id;
  const allowChannelModelRebind = mode === 'edit' && channelProviderTouched;
  const channelProviderOptions = enabledOptions(
    enabledProvidersQuery.data?.items,
    'provider',
  );
  if (
    values.provider_id &&
    !channelProviderOptions.some(
      (option) => option.value === values.provider_id,
    )
  ) {
    channelProviderOptions.unshift({
      value: values.provider_id,
      label: channelProviderLabel,
    });
  }
  const discoveryDisabledReason = (() => {
    if (kind !== 'channel') return undefined;
    if (pending) return '正在保存渠道，请稍候。';
    if (mode === 'create' || !asset || !channelDefinition) {
      return '请先保存并生效渠道，再从编辑表单发现模型。';
    }
    if (asset.disabled_at) return '渠道已禁用，请先保存并启用后再发现模型。';
    if (values.provider_id !== channelDefinition.provider_id) {
      return 'Provider 已修改，请先保存并生效，再发现模型。';
    }
    if (providerDetailQuery.isError) {
      return '无法加载 Provider 模型目录，请稍后重试。';
    }
    if (providerDetailQuery.isPending || providerDetailQuery.isFetching) {
      return '正在加载 Provider 模型目录，请稍候。';
    }
    if (!channelProviderModels) {
      return '无法加载 Provider 模型目录，请稍后重试。';
    }
    return undefined;
  })();

  const updateValues = (nextValues: AssetFormValues) => {
    setValues(nextValues);
    setMutationError(null);
    setCatalogSummary(null);
  };

  const startDiscovery = async () => {
    if (
      kind !== 'channel' ||
      discoveryDisabledReason ||
      discoveryPending ||
      !asset ||
      !channelDefinition ||
      !channelProviderModels
    ) {
      return;
    }
    const request = discoveryRequest.current + 1;
    discoveryRequest.current = request;
    setDiscoveryOpen(true);
    setDiscoveryPending(true);
    setDiscoveryResult(null);
    setDiscoveryError(null);
    try {
      const result = await discoverChannelModels(asset.id);
      if (result.channel_id !== asset.id) {
        throw new Error('发现结果与当前渠道不一致，请重试。');
      }
      if (discoveryRequest.current === request) setDiscoveryResult(result);
    } catch (error) {
      if (discoveryRequest.current === request) setDiscoveryError(error);
    } finally {
      if (discoveryRequest.current === request) setDiscoveryPending(false);
    }
  };

  const closeDiscovery = () => {
    discoveryRequest.current += 1;
    setDiscoveryOpen(false);
    setDiscoveryPending(false);
    setDiscoveryResult(null);
    setDiscoveryError(null);
  };

  const applyDiscovery = (
    selected: Set<string>,
    discoveredItems: ModelDiscoveryResponse['items'],
  ) => {
    if (!discoveryResult) return;
    if (
      !asset ||
      !channelDefinition ||
      !channelProviderModels ||
      discoveryResult.channel_id !== asset.id ||
      values.provider_id !== channelDefinition.provider_id
    ) {
      closeDiscovery();
      setMutationError(
        new Error('渠道 Provider 已变化，请重新打开表单并发现模型。'),
      );
      return;
    }
    const merged = mergeDiscoveredChannelModels(
      values.channelModels,
      discoveredItems,
      selected,
      channelProviderModels,
    );
    const providerModelAdditions = [
      ...values.providerModelAdditions.filter((addition) =>
        merged.models.some(
          (model) => model.provider_model_id === addition.provider_model_id,
        ),
      ),
      ...merged.providerModelAdditions,
    ];
    updateValues({
      ...values,
      channelModels: merged.models,
      providerModelAdditions,
    });
    setCatalogSummary({
      message: `目录已更新：新增 ${merged.added} 个、保留 ${merged.retained} 个、移除 ${merged.removed} 个。${
        merged.providerModelAdditions.length > 0
          ? `其中 ${merged.providerModelAdditions.length} 个新模型将在保存时登记到 Provider 目录。`
          : ''
      }${
        merged.skipped > 0
          ? `有 ${merged.skipped} 个发现项未加入：已绑定同一 Provider 模型、目录已达上限，或发现结果缺少合法的上下文、输出及输入类型元数据。`
          : ''
      }请点击“保存并生效”保存到渠道。`,
      warning: merged.skipped > 0,
    });
    closeDiscovery();
  };

  const submit = async () => {
    if (pendingRef.current || initial.error) return;
    setValidated(true);
    if (
      hasValidationErrors(
        validateForm(kind, mode, values, asset, {
          channelProviderModels,
          routeChannels: enabledChannelsQuery.data,
        }),
      )
    ) {
      return;
    }

    const assetId = openedAssetId.current;
    if (mode === 'edit' && !assetId) {
      setMutationError(new Error('缺少要编辑的资产 ID。'));
      return;
    }

    pendingRef.current = true;
    setPending(true);
    setMutationError(null);
    let mutation: AssetMutationResponse;
    try {
      if (mode === 'create') {
        let body: CreateAssetRequest;
        if (kind === 'model') {
          body = {
            name: values.name.trim(),
            display_name: values.display_name.trim() || null,
            max_context_tokens: parseTokenCount(values.max_context_tokens) as number,
            max_request_bytes: MODEL_REQUEST_BYTES,
            pricing: modelPricingToRequest(values.pricing),
          };
        } else if (kind === 'provider') {
          body = {
            name: values.name.trim(),
            display_name: values.display_name.trim() || null,
            protocol: values.protocol,
            base_url: values.base_url.trim(),
            models: providerModelsToRequest(values.providerModels),
          };
        } else if (kind === 'channel') {
          body = {
            name: values.name.trim(),
            provider_id: values.provider_id,
            account_label: values.account_label.trim() || null,
            plan_label: values.plan_label.trim() || null,
            models: channelModelsToRequest(values.channelModels),
          };
        } else {
          body = {
            name: values.name.trim(),
            model_id: values.model_id,
            ...routeScopeToRequest(values),
            candidates: values.candidates.map((candidate) => ({
              channel_id: candidate.channel_id,
              channel_model_id: candidate.channel_model_id || null,
              weight: candidate.weight as number,
            })),
          };
        }
        mutation = await createAsset(
          kind,
          tenantId ? { ...body, tenant_id: tenantId } : body,
        );
      } else {
        let body: UpdateAssetRequest;
        if (kind === 'model') {
          body = {
            name: values.name.trim(),
            display_name: values.display_name.trim() || null,
            max_context_tokens: parseTokenCount(values.max_context_tokens) as number,
            max_request_bytes: MODEL_REQUEST_BYTES,
            pricing: modelPricingToRequest(values.pricing),
          };
        } else if (kind === 'provider') {
          body = {
            display_name: values.display_name.trim() || null,
            protocol: values.protocol,
            base_url: values.base_url.trim(),
            models: providerModelsToRequest(values.providerModels),
          };
        } else if (kind === 'channel') {
          const providerModelAdditions = values.providerModelAdditions.filter(
            (addition) =>
              values.channelModels.some(
                (model) =>
                  model.provider_model_id === addition.provider_model_id,
              ),
          );
          body = {
            provider_id: values.provider_id,
            account_label: values.account_label.trim() || null,
            plan_label: values.plan_label.trim() || null,
            models: channelModelsToRequest(values.channelModels),
            ...(providerModelAdditions.length > 0
              ? {
                  provider_model_additions: providerModelsToRequest(
                    providerModelsFromDefinition(providerModelAdditions),
                  ),
                }
              : {}),
          };
        } else {
          body = {
            model_id: values.model_id,
            ...routeScopeToRequest(values),
            candidates: values.candidates.map((candidate) => ({
              channel_id: candidate.channel_id,
              channel_model_id: candidate.channel_model_id || null,
              weight: candidate.weight as number,
            })),
          };
        }
        mutation = await updateAsset(kind, assetId as string, body);
      }
    } catch (error) {
      setMutationError(error);
      return;
    } finally {
      pendingRef.current = false;
      setPending(false);
    }

    onSuccess(mutation);
    onClose();
  };

  return (
    <Modal
      open={open}
      title={title}
      width={kind === 'provider' || kind === 'channel' ? 960 : 760}
      keyboard
      destroyOnHidden
      mask={{ closable: !pending }}
      closable={pending ? false : { 'aria-label': '关闭资产表单' }}
      onCancel={() => {
        if (!pendingRef.current) onClose();
      }}
      footer={
        <>
          <Button disabled={pending} onClick={onClose}>
            取消
          </Button>
          <Button
            type="primary"
            htmlType="submit"
            form={formId}
            loading={pending}
            disabled={Boolean(initial.error) || !canWrite}
          >
            保存并生效
          </Button>
        </>
      }
    >
      {open ? (
        <Form
          id={formId}
          layout="vertical"
          onFinish={() => {
            void submit();
          }}
          requiredMark
        >
          {initial.error ? (
            <Alert type="error" showIcon title={initial.error} />
          ) : null}
          {!canWrite ? (
            <Alert
              type="info"
              showIcon
              title="当前为只读模式"
              description="只有 platform_admin 可以编辑或保存资产。"
            />
          ) : null}
          {mutationError ? (
            <Alert
              type="error"
              showIcon
              title="保存失败，输入内容已保留"
              description={
                <Space orientation="vertical" size={4}>
                  <span>{getErrorMessage(mutationError)}</span>
                  {unknownMutationOutcome ? (
                    <span>
                      网络失败或 503 的结果可能未知，请先刷新详情并核对审计，不要盲目重试。
                    </span>
                  ) : null}
                </Space>
              }
            />
          ) : null}
          {errors.form ? (
            <Alert type="error" showIcon title={errors.form} />
          ) : null}

          <Form.Item
            label={nameLabel(kind)}
            required={mode === 'create' || kind === 'model'}
            validateStatus={errors.name ? 'error' : undefined}
            help={errors.name ?? nameHelp(kind, mode)}
          >
            <Input
              aria-label={nameLabel(kind)}
              value={values.name}
              disabled={mode === 'edit' && kind !== 'model'}
              maxLength={200}
              onChange={(event) =>
                updateValues({ ...values, name: event.target.value })
              }
            />
          </Form.Item>

          {kind === 'model' ? (
            <>
              <Form.Item
                label="模型名称"
                validateStatus={errors.display_name ? 'error' : undefined}
                help={
                  errors.display_name ??
                  '用于界面展示，不影响调用；留空时显示模型 ID。'
                }
              >
                <Input
                  aria-label="模型名称"
                  value={values.display_name}
                  maxLength={100}
                  placeholder="例如：默认对话"
                  onChange={(event) =>
                    updateValues({
                      ...values,
                      display_name: event.target.value,
                    })
                  }
                />
              </Form.Item>
              <Form.Item
                label="最大上下文 Token 数"
                required
                validateStatus={
                  errors.max_context_tokens ? 'error' : undefined
                }
                help={errors.max_context_tokens ?? TOKEN_COUNT_HELP}
              >
                <Input
                  aria-label="最大上下文 Token 数"
                  value={values.max_context_tokens}
                  placeholder="例如 1M"
                  onChange={(event) =>
                    updateValues({
                      ...values,
                      max_context_tokens: event.target.value,
                    })
                  }
                  style={{ width: '100%' }}
                />
              </Form.Item>
              <Alert
                type="info"
                showIcon
                title="调用按此定价的币种从对应余额扣费"
                description="单价以主单位计、每百万 Token 计价，最多 6 位小数（例如 2.5 表示 2.5 元每百万 Token）。输出单价必须大于 0；人民币模型只扣 CNY 余额，美元模型只扣 USD 余额。"
              />
              <Form.Item
                label="计价币种"
                required
                validateStatus={errors.pricing.currency ? 'error' : undefined}
                help={errors.pricing.currency}
              >
                <Select<Currency>
                  aria-label="计价币种"
                  value={values.pricing.currency}
                  options={[
                    { value: 'CNY', label: '人民币（CNY）' },
                    { value: 'USD', label: '美元（USD）' },
                  ]}
                  onChange={(currency) =>
                    updateValues({
                      ...values,
                      pricing: { ...values.pricing, currency },
                    })
                  }
                />
              </Form.Item>
              {(
                [
                  ['input', '输入单价（每百万 Token）'],
                  ['output', '输出单价（每百万 Token）'],
                  ['cache_creation_input', '缓存写入单价（每百万 Token）'],
                  ['cache_read_input', '缓存读取单价（每百万 Token）'],
                ] as const
              ).map(([key, label]) => (
                <Form.Item
                  key={key}
                  label={label}
                  required
                  validateStatus={errors.pricing[key] ? 'error' : undefined}
                  help={errors.pricing[key]}
                >
                  <Input
                    aria-label={label}
                    value={values.pricing[key]}
                    inputMode="decimal"
                    onChange={(event) =>
                      updateValues({
                        ...values,
                        pricing: { ...values.pricing, [key]: event.target.value },
                      })
                    }
                  />
                </Form.Item>
              ))}
            </>
          ) : null}

          {kind === 'provider' ? (
            <>
              <Alert
                type="info"
                showIcon
                title="Provider 表示一个固定的上游服务接入点"
                description="同一 Provider 的所有账号渠道共享协议和 Base URL；同一供应商的不同协议、环境或接入地址应分别创建 Provider。上游 API Key 在 Channel 凭证中管理。"
              />
              <Form.Item
                label="显示名称"
                validateStatus={errors.display_name ? 'error' : undefined}
                help={errors.display_name}
              >
                <Input
                  aria-label="显示名称"
                  value={values.display_name}
                  maxLength={100}
                  placeholder="例如 ACME 网关"
                  onChange={(event) =>
                    updateValues({
                      ...values,
                      display_name: event.target.value,
                    })
                  }
                />
              </Form.Item>
              <Form.Item
                label="协议"
                required
                help="该 Provider 下所有 Channel 共用同一协议，保存后立即生效。"
              >
                <Select<ProviderProtocol>
                  aria-label="协议"
                  value={values.protocol}
                  options={[
                    {
                      value: 'anthropic_messages',
                      label: 'Anthropic Messages（原生协议调用）',
                    },
                    {
                      value: 'openai_compatible',
                      label: 'OpenAI Compatible（支持 Messages 转换）',
                    },
                  ]}
                  onChange={(protocol) =>
                    updateValues({ ...values, protocol })
                  }
                />
              </Form.Item>
              <Form.Item
                label="固定 Base URL"
                required
                validateStatus={errors.base_url ? 'error' : undefined}
                help={
                  errors.base_url ??
                  '该 Provider 下所有 Channel 共用此地址；修改 Origin 前，必须先禁用相关 Channel 的启用凭证。'
                }
              >
                <Input
                  aria-label="固定 Base URL"
                  value={values.base_url}
                  autoComplete="off"
                  onChange={(event) =>
                    updateValues({ ...values, base_url: event.target.value })
                  }
                />
              </Form.Item>
              <ProviderModelCatalog
                models={values.providerModels}
                errors={errors.providerModels}
                onChange={(providerModels) =>
                  updateValues({ ...values, providerModels })
                }
              />
            </>
          ) : null}

          {kind === 'channel' ? (
            <>
              <Form.Item
                label="Provider"
                required
                validateStatus={errors.provider_id ? 'error' : undefined}
                help={
                  errors.provider_id ??
                  (mode === 'edit'
                    ? '可切换上游服务；所有渠道模型需重选新 Provider 的模型，channel_model_id 保持不变。'
                    : '选择提供共享协议和 Base URL 的已启用上游服务（Provider）。')
                }
              >
                <Select
                  aria-label="Provider"
                  placeholder="选择已启用的 Provider"
                  showSearch
                  optionFilterProp="label"
                  value={values.provider_id || undefined}
                  loading={
                    enabledProvidersQuery.isPending ||
                    enabledProvidersQuery.isFetching
                  }
                  options={channelProviderOptions}
                  onChange={(provider_id) => {
                    setChannelProviderTouched(true);
                    updateValues({
                      ...values,
                      provider_id,
                      providerModelAdditions: [],
                      channelModels: values.channelModels.map((model) => ({
                        ...model,
                        provider_model_id: '',
                        upstream_model: '',
                      })),
                    });
                  }}
                 />
              </Form.Item>
              {enabledProvidersQuery.isError ? (
                <Alert
                  type="error"
                  showIcon
                  title="无法加载 Provider 选项"
                  description={getErrorMessage(enabledProvidersQuery.error)}
                  action={
                    <Button
                      size="small"
                      onClick={() => void enabledProvidersQuery.refetch()}
                    >
                      重试
                    </Button>
                  }
                />
              ) : null}
              {channelProviderChanged ? (
                <Alert
                  type="warning"
                  showIcon
                  title="切换 Provider 会改变现有路由的实际上游"
                  description="所有 channel_model_id、禁用状态和排序都会保留，请逐行重选新 Provider 的模型。保存后，引用这些渠道模型的路由将使用新 Provider 的协议、Base URL 和实际上游模型；若 Origin 不同，必须先禁用当前 Channel 的启用凭证。"
                />
              ) : null}
              <Form.Item
                label="账号标签"
                validateStatus={errors.account_label ? 'error' : undefined}
                help={errors.account_label}
              >
                <Input
                  aria-label="账号标签"
                  value={values.account_label}
                  maxLength={100}
                  autoComplete="off"
                  placeholder="例如 team-a（仅用于展示与审计）"
                  onChange={(event) =>
                    updateValues({ ...values, account_label: event.target.value })
                  }
                />
              </Form.Item>
              <Form.Item
                label="套餐标签"
                validateStatus={errors.plan_label ? 'error' : undefined}
                help={errors.plan_label}
              >
                <Input
                  aria-label="套餐标签"
                  value={values.plan_label}
                  maxLength={100}
                  autoComplete="off"
                  placeholder="例如 coding-plan（仅用于展示与审计）"
                  onChange={(event) =>
                    updateValues({ ...values, plan_label: event.target.value })
                  }
                />
              </Form.Item>
              {providerDetail?.disabled_at != null ? (
                <Alert
                  type="warning"
                  showIcon
                  title="当前绑定的 Provider 已禁用"
                  description="Provider 禁用时无法保存渠道；请先启用该 Provider。"
                />
              ) : null}
              {providerDetailQuery.isError ? (
                <Alert
                  type="error"
                  showIcon
                  title="无法加载 Provider 模型目录"
                  description={getErrorMessage(providerDetailQuery.error)}
                  action={
                    <Button
                      size="small"
                      onClick={() => void providerDetailQuery.refetch()}
                    >
                      重试
                    </Button>
                  }
                />
              ) : null}
              {catalogSummary ? (
                <Alert
                  type={catalogSummary.warning ? 'warning' : 'success'}
                  showIcon
                  title={catalogSummary.message}
                />
              ) : null}
              <div className="provider-model-catalog">
                <Flex
                  className="provider-catalog-toolbar"
                  align="center"
                  justify="space-between"
                  wrap
                  gap="small"
                >
                  <div>
                    <Typography.Text strong>渠道模型</Typography.Text>
                    <Typography.Text
                      type="secondary"
                      className="provider-catalog-count"
                    >
                      已选 {values.channelModels.length} 个
                    </Typography.Text>
                  </div>
                  <Space wrap>
                    <Button
                      aria-label="添加渠道模型"
                      icon={<PlusOutlined />}
                      disabled={
                        values.channelModels.length >= MAX_CHANNEL_MODELS
                      }
                      onClick={() =>
                        updateValues({
                          ...values,
                          channelModels: [
                            ...values.channelModels,
                            emptyChannelModel(),
                          ],
                        })
                      }
                    >
                      添加渠道模型
                    </Button>
                    <Tooltip
                      title={
                        discoveryDisabledReason ??
                        '从当前已保存渠道发现模型；选择后只更新本地表单，保存时同步登记所需的 Provider 模型。'
                      }
                    >
                      <Button
                        loading={discoveryPending}
                        disabled={
                          Boolean(discoveryDisabledReason) || discoveryPending
                        }
                        onClick={() => void startDiscovery()}
                      >
                        获取可用模型
                      </Button>
                    </Tooltip>
                  </Space>
                </Flex>
                <Typography.Text type="secondary">
                   渠道模型只能绑定 Provider 目录中的模型；发现的新模型会在保存渠道时同事务登记到当前 Provider，元数据不足时可在弹窗中补填。实际上游模型填写在每行。模型发现使用已保存且启用的 Channel、其当前 Provider 的协议/Base URL，以及与当前 Origin 匹配的启用凭证，不会发送未保存的 Provider 切换或 API Key；更新目录只修改本表单，保存后才生效。
                </Typography.Text>
                {values.channelModels.length === 0 ? (
                  <Alert
                    type="info"
                    showIcon
                    title="尚未配置渠道模型"
                    description="可手动添加渠道模型，或在渠道保存并配置与当前 Provider Origin 匹配的启用凭证后获取可用模型。"
                />
                ) : (
                  <ChannelModelEditor
                    models={values.channelModels}
                    errors={errors.channelModels}
                    providerSelected={Boolean(values.provider_id)}
                    providerModels={channelProviderModels}
                    providerModelsPending={providerModelsPending}
                    providerModelsError={providerModelsError}
                    allowSavedModelRebind={allowChannelModelRebind}
                    onChange={(channelModels) =>
                      updateValues({ ...values, channelModels })
                    }
                  />
                )}
              </div>
              <ModelDiscoveryModal
                open={discoveryOpen}
                loading={discoveryPending}
                result={discoveryResult}
                error={discoveryError}
                currentModels={values.channelModels.filter(
                  (model) => model.upstream_model !== '',
                )}
                providerModels={channelProviderModels ?? []}
                onRetry={() => void startDiscovery()}
                onCancel={closeDiscovery}
                onApply={applyDiscovery}
              />
            </>
          ) : null}

          {kind === 'route' ? (
            <RouteFields
              values={values}
              errors={errors}
              onChange={updateValues}
              canWrite={canWrite}
              tenantId={tenantId}
              channelOptions={enabledChannelsQuery.data ?? []}
              channelOptionsPending={
                enabledChannelsQuery.isPending ||
                enabledChannelsQuery.isFetching
              }
              channelOptionsError={
                enabledChannelsQuery.isError ? enabledChannelsQuery.error : null
              }
              onRetryChannelOptions={() => void enabledChannelsQuery.refetch()}
            />
          ) : null}
        </Form>
      ) : null}
    </Modal>
  );
}

export function AssetFormModal(props: AssetFormModalProps) {
  const sessionKey = `${props.open ? 'open' : 'closed'}:${props.kind}:${props.mode}:${props.asset?.id ?? 'new'}:${props.tenantId ?? ''}:${props.routeGroupId ?? ''}:${props.routePriority ?? ''}`;
  return <AssetFormModalSession key={sessionKey} {...props} />;
}
