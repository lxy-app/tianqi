import { useState } from 'react';
import {
  Alert,
  Button,
  Checkbox,
  Empty,
  Flex,
  Input,
  InputNumber,
  Listy,
  Modal,
  Select,
  Space,
  Spin,
  Tag,
  Typography,
} from 'antd';
import { getErrorMessage } from '../../shared/api/errors';
import type {
  InputModality,
  ModelDiscoveryItem,
  ModelDiscoveryResponse,
  ProviderModel,
  ReasoningLevel,
} from './types';
import { MAX_TOKEN_COUNT } from './tokenCountForm';

export interface DiscoveryCurrentModel {
  upstream_model: string;
  display_name?: string | null;
  max_context_tokens?: number | null;
  max_output_tokens?: number | null;
  input_modalities?: InputModality[];
  reasoning_levels?: readonly { level: ReasoningLevel }[];
}

export interface ModelDiscoveryModalProps {
  open: boolean;
  loading: boolean;
  result: ModelDiscoveryResponse | null;
  error: unknown | null;
  currentModels: DiscoveryCurrentModel[];
  providerModels: ProviderModel[];
  onRetry: () => void;
  onCancel: () => void;
  onApply: (selected: Set<string>, items: ModelDiscoveryItem[]) => void;
}

interface DiscoveryMetadataDraft {
  max_context_tokens: number | null;
  max_output_tokens: number | null;
  input_modalities: InputModality[];
}

function selectedBaseline(currentModels: DiscoveryCurrentModel[]) {
  return new Set(currentModels.map((model) => model.upstream_model));
}

function uniqueByUpstream<T extends { upstream_model: string }>(items: T[]) {
  const seen = new Set<string>();
  return items.filter((item) => {
    if (seen.has(item.upstream_model)) return false;
    seen.add(item.upstream_model);
    return true;
  });
}

function modelSummary(model: DiscoveryCurrentModel) {
  const hasMetadata =
    'max_context_tokens' in model ||
    'max_output_tokens' in model ||
    'input_modalities' in model ||
    'reasoning_levels' in model;
  if (!hasMetadata) return '';
  const context =
    model.max_context_tokens == null
      ? '上下文未知'
      : `上下文 ${model.max_context_tokens.toLocaleString('zh-CN')}`;
  const output =
    model.max_output_tokens == null
      ? '最大输出未知'
      : `最大输出 ${model.max_output_tokens.toLocaleString('zh-CN')}`;
  const modalities =
    model.input_modalities && model.input_modalities.length > 0
      ? model.input_modalities
          .map((modality) => (modality === 'text' ? '文本' : '图片'))
          .join(' + ')
      : '输入类型未知';
  const reasoning =
    model.reasoning_levels && model.reasoning_levels.length > 0
      ? `推理 ${model.reasoning_levels.map((item) => item.level).join(' / ')}`
      : null;
  return [context, output, modalities, reasoning].filter(Boolean).join(' · ');
}

function metadataDraft(model: ModelDiscoveryItem): DiscoveryMetadataDraft {
  return {
    max_context_tokens: model.max_context_tokens ?? null,
    max_output_tokens: model.max_output_tokens ?? null,
    input_modalities: [...model.input_modalities],
  };
}

function metadataValidationError(draft: DiscoveryMetadataDraft) {
  if (
    draft.max_context_tokens == null ||
    !Number.isInteger(draft.max_context_tokens) ||
    draft.max_context_tokens <= 0
  ) {
    return '请填写正整数上下文窗口。';
  }
  if (draft.max_context_tokens > MAX_TOKEN_COUNT) {
    return '上下文窗口不能超过 4294967295。';
  }
  if (
    draft.max_output_tokens == null ||
    !Number.isInteger(draft.max_output_tokens) ||
    draft.max_output_tokens <= 0
  ) {
    return '请填写正整数最大输出。';
  }
  if (draft.max_output_tokens > MAX_TOKEN_COUNT) {
    return '最大输出不能超过 4294967295。';
  }
  if (draft.max_output_tokens > draft.max_context_tokens) {
    return '最大输出不能超过上下文窗口。';
  }
  if (draft.input_modalities.length === 0) {
    return '请至少选择一种输入类型。';
  }
  return null;
}

interface ModelChoiceRowProps {
  model: ModelDiscoveryItem;
  existing: boolean;
  checked: boolean;
  metadataRequired: boolean;
  metadata: DiscoveryMetadataDraft;
  showMetadataError: boolean;
  onChange: (checked: boolean) => void;
  onMetadataChange: (patch: Partial<DiscoveryMetadataDraft>) => void;
}

function ModelChoiceRow({
  model,
  existing,
  checked,
  metadataRequired,
  metadata,
  showMetadataError,
  onChange,
  onMetadataChange,
}: ModelChoiceRowProps) {
  const metadataError = metadataValidationError(metadata);
  return (
    <div>
      <div className="full-width">
        <Flex align="flex-start" justify="space-between" gap="small">
          <Checkbox
            checked={checked}
            onChange={(event) => onChange(event.target.checked)}
          >
            <Typography.Text strong>{model.upstream_model}</Typography.Text>
          </Checkbox>
          {existing ? <Tag color="blue">已加入</Tag> : null}
          {!existing && metadataRequired ? (
            <Tag color="orange">需补充参数</Tag>
          ) : null}
        </Flex>
        <Space orientation="vertical" size={2} className="full-width">
          {model.display_name ? (
            <Typography.Text>{model.display_name}</Typography.Text>
          ) : null}
          <Typography.Text type="secondary">
            {modelSummary(model)}
          </Typography.Text>
        </Space>
        {checked && metadataRequired ? (
          <Space
            orientation="vertical"
            size={6}
            style={{ marginTop: 12, paddingInlineStart: 24 }}
          >
            <Flex gap="small" wrap>
              <InputNumber
                aria-label={`${model.upstream_model} 上下文窗口`}
                min={1}
                precision={0}
                placeholder="上下文窗口"
                value={metadata.max_context_tokens}
                onChange={(value) =>
                  onMetadataChange({ max_context_tokens: value })
                }
              />
              <InputNumber
                aria-label={`${model.upstream_model} 最大输出`}
                min={1}
                precision={0}
                placeholder="最大输出"
                value={metadata.max_output_tokens}
                onChange={(value) =>
                  onMetadataChange({ max_output_tokens: value })
                }
              />
              <Select
                aria-label={`${model.upstream_model} 输入类型`}
                mode="multiple"
                placeholder="输入类型"
                style={{ minWidth: 180 }}
                value={metadata.input_modalities}
                options={[
                  { value: 'text', label: '文本' },
                  { value: 'image', label: '图片' },
                ]}
                onChange={(inputModalities: InputModality[]) =>
                  onMetadataChange({ input_modalities: inputModalities })
                }
              />
            </Flex>
            {showMetadataError && metadataError ? (
              <Typography.Text type="danger">
                {metadataError}
              </Typography.Text>
            ) : null}
          </Space>
        ) : null}
      </div>
    </div>
  );
}

interface MissingModelChoiceRowProps {
  model: DiscoveryCurrentModel;
  checked: boolean;
  onChange: (checked: boolean) => void;
}

function MissingModelChoiceRow({
  model,
  checked,
  onChange,
}: MissingModelChoiceRowProps) {
  return (
    <div>
      <Checkbox
        checked={checked}
        onChange={(event) => onChange(event.target.checked)}
      >
        <Space size={8} wrap>
          <Typography.Text strong>{model.upstream_model}</Typography.Text>
          {model.display_name ? (
            <Typography.Text type="secondary">
              {model.display_name}
            </Typography.Text>
          ) : null}
        </Space>
      </Checkbox>
      {modelSummary(model) ? (
        <div>
          <Typography.Text type="secondary">
            {modelSummary(model)}
          </Typography.Text>
        </div>
      ) : null}
    </div>
  );
}

function OpenedModelDiscoveryModal({
  loading,
  result,
  error,
  currentModels,
  providerModels,
  onRetry,
  onCancel,
  onApply,
}: ModelDiscoveryModalProps) {
  const [selected, setSelected] = useState<Set<string>>(() =>
    selectedBaseline(currentModels),
  );
  const [query, setQuery] = useState('');
  const [previousResult, setPreviousResult] = useState(result);
  const [metadataDrafts, setMetadataDrafts] = useState<
    Record<string, DiscoveryMetadataDraft>
  >({});
  const [metadataValidated, setMetadataValidated] = useState(false);

  // Reset during rendering so a refreshed result never paints with stale choices.
  if (previousResult !== result) {
    setPreviousResult(result);
    setSelected(selectedBaseline(currentModels));
    setQuery('');
    setMetadataDrafts({});
    setMetadataValidated(false);
  }

  const hasError = error !== null && error !== undefined;
  const currentIds = new Set(
    currentModels.map((model) => model.upstream_model),
  );
  const discoveredItems = uniqueByUpstream(result?.items ?? []);
  const discoveredIds = new Set(
    discoveredItems.map((model) => model.upstream_model),
  );
  const providerUpstreamIds = new Set(
    providerModels.map((model) => model.upstream_model),
  );
  const requiresMetadata = (model: ModelDiscoveryItem) =>
    !currentIds.has(model.upstream_model) &&
    !providerUpstreamIds.has(model.upstream_model) &&
    metadataValidationError(metadataDraft(model)) !== null;
  const missingModels = uniqueByUpstream(currentModels).filter(
    (model) => !discoveredIds.has(model.upstream_model),
  );
  const normalizedQuery = query.trim().toLocaleLowerCase('zh-CN');
  const filteredItems = normalizedQuery
    ? discoveredItems.filter((model) =>
        `${model.upstream_model}\n${model.display_name ?? ''}`
          .toLocaleLowerCase('zh-CN')
          .includes(normalizedQuery),
      )
    : discoveredItems;
  const filteredSelectedCount = filteredItems.filter((model) =>
    selected.has(model.upstream_model),
  ).length;
  const removedCount = currentModels.filter(
    (model) => !selected.has(model.upstream_model),
  ).length;
  const exceedsLimit = selected.size > 500;
  const selectedMetadataRequiredCount = discoveredItems.filter(
    (model) => selected.has(model.upstream_model) && requiresMetadata(model),
  ).length;
  const canApply =
    result !== null && !loading && !hasError && !exceedsLimit;

  const toggleModel = (upstreamModel: string, checked: boolean) => {
    setSelected((current) => {
      const next = new Set(current);
      if (checked) next.add(upstreamModel);
      else next.delete(upstreamModel);
      return next;
    });
  };

  const selectAllFiltered = () => {
    setSelected((current) => {
      const next = new Set(current);
      for (const model of filteredItems) next.add(model.upstream_model);
      return next;
    });
  };

  const applySelection = () => {
    const hasInvalidMetadata = discoveredItems.some((model) => {
      if (!selected.has(model.upstream_model) || !requiresMetadata(model)) {
        return false;
      }
      const draft = metadataDrafts[model.upstream_model] ?? metadataDraft(model);
      return metadataValidationError(draft) !== null;
    });
    if (hasInvalidMetadata) {
      setMetadataValidated(true);
      return;
    }
    const completedItems = discoveredItems.map((model) => {
      const draft = metadataDrafts[model.upstream_model];
      return draft
        ? {
            ...model,
            ...draft,
            input_modalities: [...draft.input_modalities],
          }
        : model;
    });
    onApply(new Set(selected), completedItems);
  };

  return (
    <Modal
      open
      title="选择可用模型"
      width={760}
      destroyOnHidden
      onCancel={onCancel}
      footer={
        <>
          <Button aria-label="取消" onClick={onCancel}>
            取消
          </Button>
          <Button
            type="primary"
            disabled={!canApply}
            onClick={applySelection}
          >
            更新目录
          </Button>
        </>
      }
    >
      {loading ? (
        <Flex
          align="center"
          justify="center"
          style={{ minHeight: 180 }}
          aria-label="正在获取可用模型"
        >
          <Spin />
        </Flex>
      ) : hasError ? (
        <Alert
          type="error"
          showIcon
          title="模型发现失败"
          description={getErrorMessage(error)}
          action={
            <Button aria-label="重试" size="small" onClick={onRetry}>
              重试
            </Button>
          }
        />
      ) : result ? (
        <Space orientation="vertical" size="middle" className="full-width">
          {result.truncated ? (
            <Alert
              type="warning"
              showIcon
              title="发现结果已截断"
              description="上游返回的模型列表可能不完整，请核对后再更新目录；未展示的已有模型默认保留。"
            />
          ) : null}
          {exceedsLimit ? (
            <Alert
              type="warning"
              showIcon
              title="模型目录不能超过 500 个"
              description={`当前已选 ${selected.size} 个，请取消部分模型后再更新目录。`}
            />
          ) : null}
          {selectedMetadataRequiredCount > 0 ? (
            <Alert
              type="info"
              showIcon
              title="请补充新模型参数"
              description={`有 ${selectedMetadataRequiredCount} 个已选模型尚未登记到 Provider，且上游未返回完整参数。填写上下文窗口、最大输出和输入类型后才能加入目录。`}
            />
          ) : null}

          <Flex align="center" justify="space-between" wrap gap="small">
            <Input.Search
              aria-label="搜索当前结果"
              allowClear
              placeholder="搜索模型 ID 或显示名称"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              style={{ maxWidth: 360 }}
            />
            <Button
              disabled={filteredItems.length === 0}
              onClick={selectAllFiltered}
            >
              全选当前结果
            </Button>
          </Flex>
          <Typography.Text aria-live="polite">
            已选 {filteredSelectedCount} / 当前结果 {filteredItems.length}
          </Typography.Text>

          {filteredItems.length === 0 ? (
            <Empty
              image={Empty.PRESENTED_IMAGE_SIMPLE}
              description={
                normalizedQuery ? '没有匹配的模型' : '本次未发现可用模型'
              }
            />
          ) : (
            <Listy
              aria-label="本次发现的模型"
              items={filteredItems}
              rowKey={(model) => model.upstream_model}
              itemRender={(model) => (
                <ModelChoiceRow
                  model={model}
                  existing={currentIds.has(model.upstream_model)}
                  checked={selected.has(model.upstream_model)}
                  metadataRequired={requiresMetadata(model)}
                  metadata={
                    metadataDrafts[model.upstream_model] ?? metadataDraft(model)
                  }
                  showMetadataError={metadataValidated}
                  onChange={(checked) =>
                    toggleModel(model.upstream_model, checked)
                  }
                  onMetadataChange={(patch) =>
                    setMetadataDrafts((current) => ({
                      ...current,
                      [model.upstream_model]: {
                        ...(current[model.upstream_model] ??
                          metadataDraft(model)),
                        ...patch,
                      },
                    }))
                  }
                />
              )}
            />
          )}

          {missingModels.length > 0 ? (
            <section aria-label="本次未发现但已在目录中">
              <Typography.Title level={5}>
                本次未发现但已在目录中
              </Typography.Title>
              <Typography.Paragraph type="secondary">
                这些模型默认保留；取消选择后将在更新目录时移除。
              </Typography.Paragraph>
              <Listy
                items={missingModels}
                rowKey={(model) => model.upstream_model}
                itemRender={(model) => (
                  <MissingModelChoiceRow
                    model={model}
                    checked={selected.has(model.upstream_model)}
                    onChange={(checked) =>
                      toggleModel(model.upstream_model, checked)
                    }
                  />
                )}
              />
            </section>
          ) : null}

          <Typography.Text type={removedCount > 0 ? 'warning' : 'secondary'}>
            将移除 {removedCount} 个已有模型
          </Typography.Text>
          <Typography.Text type="secondary">
            更新目录只修改当前本地表单，保存后才会提交变更。
          </Typography.Text>
        </Space>
      ) : (
        <Empty description="尚未获取模型发现结果" />
      )}
    </Modal>
  );
}

export function ModelDiscoveryModal(props: ModelDiscoveryModalProps) {
  // Mounting a fresh dialog on each opening prevents cancelled choices leaking.
  return props.open ? <OpenedModelDiscoveryModal {...props} /> : null;
}
