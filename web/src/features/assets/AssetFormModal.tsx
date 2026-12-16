import { useId, useRef, useState } from 'react';
import {
  Alert,
  Button,
  Flex,
  Form,
  Input,
  InputNumber,
  Modal,
  Select,
  Space,
  Typography,
} from 'antd';
import { ApiError, getErrorMessage } from '../../shared/api/errors';
import { createAsset, discoverProviderModels, updateAssetDraft } from './api';
import { ModelDiscoveryModal } from './ModelDiscoveryModal';
import { ProviderModelCatalog } from './ProviderModelCatalog';
import {
  mergeDiscoveredProviderModels,
  providerModelsFromDefinition,
  providerModelsToRequest,
  validateProviderModels,
} from './providerModelCatalogForm';
import type {
  ProviderModelFormErrors,
  ProviderModelFormValue,
} from './providerModelCatalogForm';
import { assetKindConfigs } from './config';
import { useAssetQuery, usePublishedAssetsQuery } from './queries';
import type {
  Asset,
  AssetKind,
  AssetMutationResponse,
  AssetSummary,
  AssetVersion,
  CreateAssetRequest,
  ModelDiscoveryResponse,
  ProviderProtocol,
  UpdateAssetDraftRequest,
} from './types';
import {
  isModelDefinition,
  isProviderDefinition,
  isRouteDefinition,
} from './types';

const MAX_REQUEST_BYTES = 4_194_304;
const MAX_ROUTE_CANDIDATES = 32;

export interface AssetFormModalProps {
  kind: AssetKind;
  open: boolean;
  mode: 'create' | 'edit';
  asset?: Asset;
  version?: AssetVersion;
  onClose: () => void;
  onSuccess: (mutation: AssetMutationResponse) => void;
}

interface CandidateFormValue {
  key: string;
  provider_id: string;
  provider_model_id: string;
  weight: number | null;
}

interface AssetFormValues {
  name: string;
  display_name: string;
  max_context_tokens: number | null;
  max_request_bytes: number | null;
  protocol: ProviderProtocol;
  base_url: string;
  credential_ref: string;
  providerModels: ProviderModelFormValue[];
  model_id: string;
  candidates: CandidateFormValue[];
}

interface CandidateFormError {
  provider_id?: string;
  provider_model_id?: string;
  weight?: string;
}

interface AssetFormErrors {
  name?: string;
  display_name?: string;
  max_context_tokens?: string;
  max_request_bytes?: string;
  base_url?: string;
  credential_ref?: string;
  model_id?: string;
  form?: string;
  providerModels: ProviderModelFormErrors;
  candidates: Record<string, CandidateFormError>;
}

interface InitialFormState {
  values: AssetFormValues;
  error: string | null;
}

function emptyCandidate(key = 'candidate-0'): CandidateFormValue {
  return { key, provider_id: '', provider_model_id: '', weight: null };
}

function emptyValues(): AssetFormValues {
  return {
    name: '',
    display_name: '',
    max_context_tokens: null,
    max_request_bytes: null,
    protocol: 'openai_compatible',
    base_url: '',
    credential_ref: '',
    providerModels: [],
    model_id: '',
    candidates: [emptyCandidate()],
  };
}

function initialFormState(
  kind: AssetKind,
  mode: 'create' | 'edit',
  asset?: Asset,
  version?: AssetVersion,
): InitialFormState {
  const values = emptyValues();
  values.name = mode === 'edit' ? (asset?.name ?? '') : '';

  if (mode === 'create') return { values, error: null };
  if (!asset) return { values, error: '缺少要编辑的资产，请关闭后重试。' };
  if (!version) return { values, error: '缺少要编辑的版本，请关闭后重试。' };
  if (version.state !== 'draft' && version.state !== 'published') {
    return {
      values,
      error: '只能编辑现有草稿，或从已发布版本复制新草稿。',
    };
  }

  const definition = version.definition;
  if (kind === 'model' && isModelDefinition(definition)) {
    values.max_context_tokens = definition.max_context_tokens;
    values.max_request_bytes = definition.max_request_bytes;
  } else if (kind === 'provider' && isProviderDefinition(definition)) {
    values.protocol = definition.protocol;
    values.base_url = definition.base_url;
    values.credential_ref = definition.credential_ref;
    values.display_name = definition.display_name ?? '';
    values.providerModels = providerModelsFromDefinition(definition.models);
  } else if (kind === 'route' && isRouteDefinition(definition)) {
    values.model_id = definition.model_id;
    values.candidates = definition.candidates.map((candidate, index) => ({
      key: `candidate-${index}`,
      provider_id: candidate.provider_id,
      provider_model_id: candidate.provider_model_id ?? '',
      weight: candidate.weight,
    }));
    if (values.candidates.length === 0) values.candidates = [emptyCandidate()];
  } else {
    return { values, error: '版本定义与资产类型不匹配，请关闭后重试。' };
  }

  return { values, error: null };
}

function positiveIntegerError(value: number | null, label: string) {
  if (value === null) return `请输入${label}。`;
  if (!Number.isInteger(value) || value <= 0) return `${label}必须为正整数。`;
  return undefined;
}

function validateForm(
  kind: AssetKind,
  mode: 'create' | 'edit',
  values: AssetFormValues,
): AssetFormErrors {
  const errors: AssetFormErrors = { candidates: {}, providerModels: {} };

  if (mode === 'create' && !values.name.trim()) errors.name = '请输入名称。';

  if (kind === 'model') {
    errors.max_context_tokens = positiveIntegerError(
      values.max_context_tokens,
      '最大上下文 Token 数',
    );
    errors.max_request_bytes = positiveIntegerError(
      values.max_request_bytes,
      '最大请求字节数',
    );
    if (
      values.max_request_bytes !== null &&
      values.max_request_bytes > MAX_REQUEST_BYTES
    ) {
      errors.max_request_bytes = '最大请求字节数不能超过 4194304。';
    }
  }

  if (kind === 'provider') {
    if (values.display_name.trim().length > 100) {
      errors.display_name = '显示名称不能超过 100 个字符。';
    }
    if (!values.base_url.trim()) errors.base_url = '请输入固定 Base URL。';
    if (!values.credential_ref.trim()) {
      errors.credential_ref = '请输入凭证引用。';
    }
    if (values.providerModels.length > 500) {
      errors.form = '上游模型目录最多 500 个，请减少选择后再保存。';
    }
    errors.providerModels = validateProviderModels(values.providerModels);
    if (Object.keys(errors.providerModels).length > 0 && !errors.form) {
      errors.form = '请完善模型目录中的必填配置。';
    }
  }

  if (kind === 'route') {
    if (!values.model_id) errors.model_id = '请选择已发布且启用的 Model。';
    if (values.candidates.length === 0) {
      errors.form = '路由至少需要一个候选 Provider。';
    } else if (values.candidates.length > MAX_ROUTE_CANDIDATES) {
      errors.form = '候选 Provider 最多 32 行。';
    }

    const providerCounts = new Map<string, number>();
    for (const candidate of values.candidates) {
      if (candidate.provider_id) {
        providerCounts.set(
          candidate.provider_id,
          (providerCounts.get(candidate.provider_id) ?? 0) + 1,
        );
      }
    }

    for (const candidate of values.candidates) {
      const candidateError: CandidateFormError = {};
      if (!candidate.provider_id) {
        candidateError.provider_id = '请选择 Provider。';
      } else if ((providerCounts.get(candidate.provider_id) ?? 0) > 1) {
        candidateError.provider_id = '候选 Provider 不能重复。';
      }
      if (!candidate.provider_model_id) {
        candidateError.provider_model_id = '请选择上游模型。';
      }
      candidateError.weight = positiveIntegerError(candidate.weight, '权重');
      if (
        candidateError.provider_id ||
        candidateError.provider_model_id ||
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
        Boolean(message),
    ) ||
    Object.keys(errors.candidates).length > 0 ||
    Object.keys(errors.providerModels).length > 0
  );
}

function isEnabledPublishedAsset(asset: AssetSummary, kind: AssetKind) {
  return (
    asset.kind === kind &&
    asset.disabled_at == null &&
    asset.current_version != null
  );
}

function publishedOptions(
  items: AssetSummary[] | undefined,
  kind: AssetKind,
) {
  return (items ?? [])
    .filter((asset) => isEnabledPublishedAsset(asset, kind))
    .map((asset) => ({ value: asset.id, label: asset.name }));
}

interface ProviderModelOptionsProps {
  index: number;
  providerId: string;
  value: string;
  error?: string;
  onChange: (providerModelId: string) => void;
}

function ProviderModelOptions({
  index,
  providerId,
  value,
  error,
  onChange,
}: ProviderModelOptionsProps) {
  const providerQuery = useAssetQuery('provider', providerId);
  const provider = providerQuery.data;
  const currentVersion = provider?.versions.find(
    (version) =>
      version.version === provider.current_version &&
      version.state === 'published',
  );
  const definition = currentVersion?.definition;
  const models =
    definition && isProviderDefinition(definition) ? definition.models : [];
  const loading = providerQuery.isPending || providerQuery.isFetching;
  const missing = Boolean(
    value && !loading && !models.some((model) => model.provider_model_id === value),
  );

  return (
    <Form.Item
      label="上游模型"
      required
      validateStatus={error || missing ? 'error' : undefined}
      help={
        error ??
        (missing
          ? '所选上游模型不在该 Provider 的当前发布目录，请重新选择。'
          : providerQuery.isError
            ? `无法加载上游模型：${getErrorMessage(providerQuery.error)}`
            : undefined)
      }
      style={{ flex: '1 1 280px', minWidth: 220 }}
    >
      <Select
        aria-label={`候选上游模型 ${index + 1}`}
        placeholder={
          !providerId
            ? '先选择 Provider'
            : loading
              ? '正在加载上游模型'
              : models.length === 0
                ? '该 Provider 暂无已发布上游模型'
                : '选择上游模型'
        }
        showSearch
        optionFilterProp="label"
        value={value || undefined}
        disabled={!providerId || loading}
        loading={loading}
        options={models.map((model) => ({
          value: model.provider_model_id,
          label: model.display_name
            ? `${model.display_name}（${model.upstream_model}）`
            : model.upstream_model,
        }))}
        onChange={onChange}
      />
    </Form.Item>
  );
}

interface RouteFieldsProps {
  values: AssetFormValues;
  errors: AssetFormErrors;
  onChange: (values: AssetFormValues) => void;
}

function RouteFields({ values, errors, onChange }: RouteFieldsProps) {
  const modelsQuery = usePublishedAssetsQuery('model');
  const providersQuery = usePublishedAssetsQuery('provider');
  const nextCandidateKey = useRef(values.candidates.length);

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
        label="已发布启用的 Model"
        required
        validateStatus={errors.model_id ? 'error' : undefined}
        help={errors.model_id}
      >
        <Select
          aria-label="已发布启用的 Model"
          placeholder="选择 Model"
          showSearch
          optionFilterProp="label"
          value={values.model_id || undefined}
          loading={modelsQuery.isPending || modelsQuery.isFetching}
          options={publishedOptions(modelsQuery.data?.items, 'model')}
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

      <Typography.Text strong>候选 Provider（按顺序排列）</Typography.Text>
      <Typography.Text type="secondary">
        权重为正整数且 Provider 不重复；服务端校验仍是最终边界。
      </Typography.Text>
      {values.candidates.map((candidate, index) => {
        const candidateError = errors.candidates[candidate.key];
        return (
          <div
            key={candidate.key}
            role="group"
            aria-label={`候选 Provider 第 ${index + 1} 行`}
            style={{ borderBottom: '1px solid #f0f0f0', paddingBottom: 12 }}
          >
            <Flex gap="small" align="flex-start" wrap>
              <Form.Item
                label={`Provider ${index + 1}`}
                required
                validateStatus={
                  candidateError?.provider_id ? 'error' : undefined
                }
                help={candidateError?.provider_id}
                style={{ flex: '1 1 280px', minWidth: 220 }}
              >
                <Select
                  aria-label={`候选 Provider ${index + 1}`}
                  placeholder="选择已发布且启用的 Provider"
                  showSearch
                  optionFilterProp="label"
                  value={candidate.provider_id || undefined}
                  loading={providersQuery.isPending || providersQuery.isFetching}
                  options={publishedOptions(providersQuery.data?.items, 'provider')}
                  onChange={(provider_id) =>
                    updateCandidate(candidate.key, {
                      provider_id,
                      provider_model_id: '',
                    })
                  }
                />
              </Form.Item>
              <ProviderModelOptions
                index={index}
                providerId={candidate.provider_id}
                value={candidate.provider_model_id}
                error={candidateError?.provider_model_id}
                onChange={(provider_model_id) =>
                  updateCandidate(candidate.key, { provider_model_id })
                }
              />
              <Form.Item
                label="权重"
                required
                validateStatus={candidateError?.weight ? 'error' : undefined}
                help={candidateError?.weight}
                style={{ width: 150 }}
              >
                <InputNumber
                  aria-label={`候选权重 ${index + 1}`}
                  value={candidate.weight}
                  onChange={(weight) => updateCandidate(candidate.key, { weight })}
                  style={{ width: '100%' }}
                />
              </Form.Item>
              <Space size={4} style={{ paddingTop: 30 }}>
                <Button
                  size="small"
                  aria-label={`上移候选 Provider ${index + 1}`}
                  disabled={index === 0}
                  onClick={() => moveCandidate(index, -1)}
                >
                  ↑
                </Button>
                <Button
                  size="small"
                  aria-label={`下移候选 Provider ${index + 1}`}
                  disabled={index === values.candidates.length - 1}
                  onClick={() => moveCandidate(index, 1)}
                >
                  ↓
                </Button>
                <Button
                  size="small"
                  danger
                  aria-label={`删除候选 Provider ${index + 1}`}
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
        aria-label="添加候选 Provider"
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
        添加候选 Provider
      </Button>
    </>
  );
}

function AssetFormModalSession(props: AssetFormModalProps) {
  const { kind, open, mode, asset, version, onClose, onSuccess } = props;
  const [initial] = useState(() => initialFormState(kind, mode, asset, version));
  const [values, setValues] = useState<AssetFormValues>(initial.values);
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
  const openedVersion = useRef(version);
  const formId = useId();
  const errors: AssetFormErrors = validated
    ? validateForm(kind, mode, values)
    : { candidates: {}, providerModels: {} };
  const config = assetKindConfigs[kind];
  const unknownMutationOutcome =
    mutationError != null &&
    (!(mutationError instanceof ApiError) || mutationError.status === 503);
  const title = mode === 'create' ? config.createLabel : `编辑${config.title}`;
  const publishedVersion =
    kind === 'provider' && asset
      ? asset.versions.find(
          (candidate) =>
            candidate.state === 'published' &&
            candidate.version === asset.current_version,
        )
      : undefined;
  const publishedProvider =
    publishedVersion && isProviderDefinition(publishedVersion.definition)
      ? publishedVersion.definition
      : undefined;
  const discoveryDisabledReason = (() => {
    if (kind !== 'provider') return undefined;
    if (pending) return '正在保存 Provider，请稍候。';
    if (mode === 'create' || !asset || !publishedVersion || !publishedProvider) {
      return '请先保存并生效 Provider 连接，再从编辑表单发现模型。';
    }
    if (asset.disabled_at) return 'Provider 已禁用，请编辑并发布恢复后再发现模型。';
    if (
      values.protocol !== publishedProvider.protocol ||
      values.base_url.trim() !== publishedProvider.base_url ||
      values.credential_ref.trim() !== publishedProvider.credential_ref
    ) {
      return '连接信息已修改，请先保存并生效，再按新连接发现模型。';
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
      kind !== 'provider' ||
      discoveryDisabledReason ||
      discoveryPending ||
      !asset ||
      !publishedVersion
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
      const result = await discoverProviderModels(asset.id, publishedVersion.version);
      if (
        result.provider_id !== asset.id ||
        result.connection_version !== publishedVersion.version
      ) {
        throw new Error('发现结果与当前 Provider 连接版本不一致，请重试。');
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

  const applyDiscovery = (selected: Set<string>) => {
    if (!discoveryResult) return;
    if (
      !asset ||
      !publishedVersion ||
      discoveryResult.provider_id !== asset.id ||
      discoveryResult.connection_version !== publishedVersion.version
    ) {
      closeDiscovery();
      setMutationError(new Error('Provider 连接版本已变化，请重新打开表单并发现模型。'));
      return;
    }
    const merged = mergeDiscoveredProviderModels(
      values.providerModels,
      discoveryResult.items,
      selected,
    );
    updateValues({ ...values, providerModels: merged.models });
    setCatalogSummary({
      message: `目录已更新：新增 ${merged.added} 个、保留 ${merged.retained} 个、移除 ${merged.removed} 个。${
        merged.skipped > 0 ? `因 500 个上限未加入 ${merged.skipped} 个。` : ''
      }请点击“保存并生效”发布新版本。`,
      warning: merged.skipped > 0,
    });
    closeDiscovery();
  };

  const submit = async () => {
    if (pendingRef.current || initial.error) return;
    setValidated(true);
    if (hasValidationErrors(validateForm(kind, mode, values))) return;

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
            capabilities: ['text_chat'],
            max_context_tokens: values.max_context_tokens as number,
            max_request_bytes: values.max_request_bytes as number,
          };
        } else if (kind === 'provider') {
          body = {
            name: values.name.trim(),
            display_name: values.display_name.trim() || null,
            protocol: values.protocol,
            base_url: values.base_url.trim(),
            credential_ref: values.credential_ref.trim(),
            models: providerModelsToRequest(values.providerModels),
          };
        } else {
          body = {
            name: values.name.trim(),
            model_id: values.model_id,
            candidates: values.candidates.map((candidate) => ({
              provider_id: candidate.provider_id,
              provider_model_id: candidate.provider_model_id || null,
              weight: candidate.weight as number,
            })),
          };
        }
        mutation = await createAsset(kind, body);
      } else {
        const sourceVersion = openedVersion.current;
        if (!sourceVersion) {
          setMutationError(new Error('缺少要编辑的版本号。'));
          return;
        }
        const expectedVersion = {
          version: sourceVersion.version,
          source_state: sourceVersion.state,
        };
        let body: UpdateAssetDraftRequest;
        if (kind === 'model') {
          body = {
            capabilities: ['text_chat'],
            max_context_tokens: values.max_context_tokens as number,
            max_request_bytes: values.max_request_bytes as number,
            ...expectedVersion,
          };
        } else if (kind === 'provider') {
          body = {
            display_name: values.display_name.trim() || null,
            protocol: values.protocol,
            base_url: values.base_url.trim(),
            credential_ref: values.credential_ref.trim(),
            models: providerModelsToRequest(values.providerModels),
            ...expectedVersion,
          };
        } else {
          body = {
            model_id: values.model_id,
            candidates: values.candidates.map((candidate) => ({
              provider_id: candidate.provider_id,
              provider_model_id: candidate.provider_model_id || null,
              weight: candidate.weight as number,
            })),
            ...expectedVersion,
          };
        }
        mutation = await updateAssetDraft(kind, assetId as string, body);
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
      width={kind === 'provider' ? 960 : 760}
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
            disabled={Boolean(initial.error)}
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
            label={kind === 'provider' ? 'Provider ID' : '名称'}
            required={mode === 'create'}
            validateStatus={errors.name ? 'error' : undefined}
            help={
              errors.name ??
              (kind === 'provider'
                ? '发布后不可修改，用于唯一标识该 Provider。'
                : undefined)
            }
          >
            <Input
              aria-label={kind === 'provider' ? 'Provider ID' : '名称'}
              value={values.name}
              disabled={mode === 'edit'}
              maxLength={200}
              onChange={(event) =>
                updateValues({ ...values, name: event.target.value })
              }
            />
          </Form.Item>

          {kind === 'model' ? (
            <>
              <Form.Item label="能力">
                <Input aria-label="模型能力" value="text_chat" disabled />
              </Form.Item>
              <Form.Item
                label="最大上下文 Token 数"
                required
                validateStatus={
                  errors.max_context_tokens ? 'error' : undefined
                }
                help={errors.max_context_tokens}
              >
                <InputNumber
                  aria-label="最大上下文 Token 数"
                  value={values.max_context_tokens}
                  onChange={(max_context_tokens) =>
                    updateValues({ ...values, max_context_tokens })
                  }
                  style={{ width: '100%' }}
                />
              </Form.Item>
              <Form.Item
                label="最大请求字节数"
                required
                validateStatus={errors.max_request_bytes ? 'error' : undefined}
                help={errors.max_request_bytes}
              >
                <InputNumber
                  aria-label="最大请求字节数"
                  value={values.max_request_bytes}
                  onChange={(max_request_bytes) =>
                    updateValues({ ...values, max_request_bytes })
                  }
                  style={{ width: '100%' }}
                />
              </Form.Item>
            </>
          ) : null}

          {kind === 'provider' ? (
            <>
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
              <Form.Item label="协议" required>
                <Select<ProviderProtocol>
                  aria-label="协议"
                  value={values.protocol}
                  options={[
                    {
                      value: 'anthropic_messages',
                      label: 'Anthropic Messages',
                    },
                    {
                      value: 'openai_compatible',
                      label: 'OpenAI Compatible',
                    },
                  ]}
                  onChange={(protocol) => updateValues({ ...values, protocol })}
                />
              </Form.Item>
              <Form.Item
                label="固定 Base URL"
                required
                validateStatus={errors.base_url ? 'error' : undefined}
                help={errors.base_url}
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
              <Form.Item
                label="凭证引用"
                required
                validateStatus={errors.credential_ref ? 'error' : undefined}
                help={errors.credential_ref}
              >
                <Input
                  aria-label="凭证引用"
                  value={values.credential_ref}
                  autoComplete="off"
                  onChange={(event) =>
                    updateValues({
                      ...values,
                      credential_ref: event.target.value,
                    })
                  }
                />
              </Form.Item>
              <Typography.Text type="secondary">
                此处仅登记不透明凭证引用。API Key 由服务端 provider_credentials
                密钥文件映射提供，不进入浏览器、业务数据库或日志；每次发现会重读文件。
              </Typography.Text>
              {catalogSummary ? (
                <Alert
                  type={catalogSummary.warning ? 'warning' : 'success'}
                  showIcon
                  title={catalogSummary.message}
                />
              ) : null}
              <ProviderModelCatalog
                models={values.providerModels}
                errors={errors.providerModels}
                onChange={(providerModels) =>
                  updateValues({ ...values, providerModels })
                }
                onDiscover={() => void startDiscovery()}
                discoveryDisabledReason={discoveryDisabledReason}
                discoveryPending={discoveryPending}
              />
              <ModelDiscoveryModal
                open={discoveryOpen}
                loading={discoveryPending}
                result={discoveryResult}
                error={discoveryError}
                currentModels={values.providerModels}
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
            />
          ) : null}
        </Form>
      ) : null}
    </Modal>
  );
}

export function AssetFormModal(props: AssetFormModalProps) {
  const sessionKey = `${props.open ? 'open' : 'closed'}:${props.kind}:${props.mode}:${props.asset?.id ?? 'new'}`;
  return <AssetFormModalSession key={sessionKey} {...props} />;
}
