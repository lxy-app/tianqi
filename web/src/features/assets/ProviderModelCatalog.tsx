import {
  ArrowDownOutlined,
  ArrowUpOutlined,
  DeleteOutlined,
  DownOutlined,
  PlusOutlined,
  UpOutlined,
} from '@ant-design/icons';
import {
  Alert,
  Button,
  Checkbox,
  Flex,
  Form,
  Input,
  InputNumber,
  Select,
  Space,
  Switch,
  Tag,
  Tooltip,
  Typography,
} from 'antd';
import { useState } from 'react';
import type { InputModality, ReasoningLevel } from './types';
import type {
  ProviderModelFieldErrors,
  ProviderModelFormErrors,
  ProviderModelFormValue,
} from './providerModelCatalogForm';

const MAX_PROVIDER_MODELS = 500;
const MAX_REASONING_LEVELS = 8;

const reasoningLevelOptions: {
  value: ReasoningLevel;
  label: string;
}[] = [
  { value: 'off', label: 'off（关闭思考）' },
  { value: 'low', label: 'low' },
  { value: 'medium', label: 'medium' },
  { value: 'high', label: 'high' },
  { value: 'max', label: 'max' },
];

function formKey(prefix: string) {
  const suffix =
    typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
      ? crypto.randomUUID()
      : `${Date.now()}-${Math.random().toString(16).slice(2)}`;
  return `${prefix}-${suffix}`;
}

function emptyReasoningLevel(level: ReasoningLevel = 'off') {
  return {
    key: formKey('reasoning'),
    level,
    api_value: '',
  };
}

function emptyProviderModel(): ProviderModelFormValue {
  return {
    key: formKey('provider-model'),
    upstream_model: '',
    display_name: '',
    max_context_tokens: null,
    max_output_tokens: null,
    input_modalities: ['text'],
    reasoning_enabled: false,
    reasoning_levels: [emptyReasoningLevel()],
  };
}

function modelSummary(model: ProviderModelFormValue) {
  const context = model.max_context_tokens;
  const output = model.max_output_tokens;
  const parts = [
    context == null ? '上下文未填' : `${context.toLocaleString('zh-CN')} 上下文`,
    output == null ? '输出未填' : `${output.toLocaleString('zh-CN')} 输出`,
    model.input_modalities.length > 0
      ? model.input_modalities
          .map((modality) => (modality === 'text' ? '文本' : '图片'))
          .join(' + ')
      : '输入类型未填',
  ];
  return parts.join(' · ');
}

function firstModelError(errors?: ProviderModelFieldErrors) {
  return errors ? Object.values(errors)[0] : undefined;
}

interface ProviderModelCatalogProps {
  models: ProviderModelFormValue[];
  errors: ProviderModelFormErrors;
  onChange: (models: ProviderModelFormValue[]) => void;
  onDiscover?: () => void;
  discoveryDisabledReason?: string;
  discoveryPending?: boolean;
}

export function ProviderModelCatalog({
  models,
  errors,
  onChange,
  onDiscover,
  discoveryDisabledReason,
  discoveryPending = false,
}: ProviderModelCatalogProps) {
  const [expandedKeys, setExpandedKeys] = useState<Set<string>>(
    () => new Set(models.map((model) => model.key)),
  );

  const updateModel = (
    key: string,
    patch: Partial<Omit<ProviderModelFormValue, 'key'>>,
  ) => {
    onChange(
      models.map((model) => {
        if (model.key !== key) return model;
        const next = { ...model, ...patch };
        if (
          patch.upstream_model !== undefined &&
          patch.upstream_model !== model.upstream_model
        ) {
          // An upstream ID change is a new catalog identity, not an in-place
          // mutation of a UUID that may still be referenced by route history.
          next.provider_model_id = undefined;
        }
        return next;
      }),
    );
  };

  const moveModel = (index: number, offset: -1 | 1) => {
    const target = index + offset;
    if (target < 0 || target >= models.length) return;
    const next = [...models];
    [next[index], next[target]] = [next[target], next[index]];
    onChange(next);
  };

  const toggleExpanded = (key: string) => {
    setExpandedKeys((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const addModel = () => {
    if (models.length >= MAX_PROVIDER_MODELS) return;
    const model = emptyProviderModel();
    setExpandedKeys((current) => new Set(current).add(model.key));
    onChange([...models, model]);
  };

  const removeModel = (key: string) => {
    onChange(models.filter((model) => model.key !== key));
  };

  const updateReasoningLevel = (
    modelKey: string,
    levelKey: string,
    patch: { level?: ReasoningLevel; api_value?: string },
  ) => {
    const model = models.find((item) => item.key === modelKey);
    if (!model) return;
    updateModel(modelKey, {
      reasoning_levels: model.reasoning_levels.map((level) =>
        level.key === levelKey ? { ...level, ...patch } : level,
      ),
    });
  };

  const addReasoningLevel = (modelKey: string) => {
    const model = models.find((item) => item.key === modelKey);
    if (!model || model.reasoning_levels.length >= MAX_REASONING_LEVELS) return;
    const used = new Set(model.reasoning_levels.map((level) => level.level));
    const nextLevel =
      reasoningLevelOptions.find((option) => !used.has(option.value))?.value ??
      'low';
    updateModel(modelKey, {
      reasoning_levels: [
        ...model.reasoning_levels,
        emptyReasoningLevel(nextLevel),
      ],
    });
  };

  const removeReasoningLevel = (modelKey: string, levelKey: string) => {
    const model = models.find((item) => item.key === modelKey);
    if (!model || model.reasoning_levels.length <= 1) return;
    updateModel(modelKey, {
      reasoning_levels: model.reasoning_levels.filter(
        (level) => level.key !== levelKey,
      ),
    });
  };

  return (
    <div className="provider-model-catalog">
      <Flex className="provider-catalog-toolbar" align="center" justify="space-between" wrap gap="small">
        <div>
          <Typography.Text strong>模型目录</Typography.Text>
          <Typography.Text type="secondary" className="provider-catalog-count">
            已选 {models.length} 个
          </Typography.Text>
        </div>
        <Space wrap>
          <Button
            aria-label="添加模型"
            icon={<PlusOutlined />}
            disabled={models.length >= MAX_PROVIDER_MODELS}
            onClick={addModel}
          >
            添加模型
          </Button>
          <Tooltip
            title={
              discoveryDisabledReason ??
              '从当前已发布连接发现模型；选择后只更新本地目录。'
            }
          >
            <Button
              loading={discoveryPending}
              disabled={!onDiscover || Boolean(discoveryDisabledReason) || discoveryPending}
              onClick={onDiscover}
            >
              获取可用模型
            </Button>
          </Tooltip>
        </Space>
      </Flex>
      <Typography.Text type="secondary">
        未加入目录的上游模型不会被路由使用。模型目录随 Provider
        新版本一起保存并发布。
      </Typography.Text>

      {models.length === 0 ? (
        <Alert
          type="info"
          showIcon
          title="尚未选择上游模型"
          description="可手动添加模型，或在连接保存并生效后获取可用模型。"
        />
      ) : (
        <Space orientation="vertical" size="middle" className="full-width">
          {models.map((model, index) => {
            const modelErrors = errors[model.key];
            const expanded = expandedKeys.has(model.key);
            const errorSummary = firstModelError(modelErrors);
            return (
              <div
                key={model.key}
                role="group"
                aria-label={`上游模型第 ${index + 1} 行`}
                className={`provider-model-row${errorSummary ? ' provider-model-row--error' : ''}`}
              >
                <div className="provider-model-row__header">
                  <Button
                    type="text"
                    size="small"
                    aria-label={expanded ? '收起模型配置' : '展开模型配置'}
                    aria-expanded={expanded}
                    icon={expanded ? <UpOutlined /> : <DownOutlined />}
                    onClick={() => toggleExpanded(model.key)}
                  />
                  <div className="provider-model-row__title">
                    <Space size={6} wrap>
                      <Typography.Text strong>
                        {model.upstream_model.trim() || '未命名上游模型'}
                      </Typography.Text>
                      {model.display_name.trim() ? (
                        <Tag>{model.display_name.trim()}</Tag>
                      ) : null}
                      {model.reasoning_enabled ? (
                        <Tag color="blue">推理已配置</Tag>
                      ) : null}
                    </Space>
                    <Typography.Text type="secondary">
                      {modelSummary(model)}
                    </Typography.Text>
                    {errorSummary ? (
                      <Typography.Text type="danger">{errorSummary}</Typography.Text>
                    ) : null}
                  </div>
                  <Space size={2}>
                    <Button
                      type="text"
                      size="small"
                      aria-label={`上移模型 ${index + 1}`}
                      disabled={index === 0}
                      icon={<ArrowUpOutlined />}
                      onClick={() => moveModel(index, -1)}
                    />
                    <Button
                      type="text"
                      size="small"
                      aria-label={`下移模型 ${index + 1}`}
                      disabled={index === models.length - 1}
                      icon={<ArrowDownOutlined />}
                      onClick={() => moveModel(index, 1)}
                    />
                    <Button
                      type="text"
                      danger
                      size="small"
                      aria-label={`删除模型 ${index + 1}`}
                      icon={<DeleteOutlined />}
                      onClick={() => removeModel(model.key)}
                    />
                  </Space>
                </div>

                {expanded ? (
                  <div className="provider-model-row__body">
                    <Flex gap="middle" wrap>
                      <Form.Item
                        label="上游模型 ID"
                        required
                        validateStatus={
                          modelErrors?.upstream_model ? 'error' : undefined
                        }
                        help={modelErrors?.upstream_model}
                        className="provider-model-field"
                      >
                        <Input
                          aria-label={`上游模型 ID ${index + 1}`}
                          value={model.upstream_model}
                          maxLength={256}
                          placeholder="例如 k3.1-pro"
                          onChange={(event) =>
                            updateModel(model.key, {
                              upstream_model: event.target.value,
                            })
                          }
                        />
                      </Form.Item>
                      <Form.Item
                        label="目录显示名"
                        className="provider-model-field"
                      >
                        <Input
                          aria-label={`目录显示名 ${index + 1}`}
                          value={model.display_name}
                          maxLength={100}
                          placeholder="例如 K3.1 Pro"
                          onChange={(event) =>
                            updateModel(model.key, {
                              display_name: event.target.value,
                            })
                          }
                        />
                      </Form.Item>
                    </Flex>

                    <Flex gap="middle" wrap>
                      <Form.Item
                        label="上下文窗口"
                        required
                        validateStatus={
                          modelErrors?.max_context_tokens ? 'error' : undefined
                        }
                        help={modelErrors?.max_context_tokens}
                        className="provider-model-field"
                      >
                        <InputNumber
                          aria-label={`上下文窗口 ${index + 1}`}
                          min={1}
                          precision={0}
                          value={model.max_context_tokens}
                          placeholder="例如 1048576"
                          onChange={(value) =>
                            updateModel(model.key, {
                              max_context_tokens: value,
                            })
                          }
                          style={{ width: '100%' }}
                        />
                      </Form.Item>
                      <Form.Item
                        label="最大输出 token"
                        required
                        validateStatus={
                          modelErrors?.max_output_tokens ? 'error' : undefined
                        }
                        help={modelErrors?.max_output_tokens}
                        className="provider-model-field"
                      >
                        <InputNumber
                          aria-label={`最大输出 token ${index + 1}`}
                          min={1}
                          precision={0}
                          value={model.max_output_tokens}
                          placeholder="例如 131072"
                          onChange={(value) =>
                            updateModel(model.key, {
                              max_output_tokens: value,
                            })
                          }
                          style={{ width: '100%' }}
                        />
                      </Form.Item>
                    </Flex>

                    <Form.Item
                      label="输入类型"
                      required
                      validateStatus={
                        modelErrors?.input_modalities ? 'error' : undefined
                      }
                      help={modelErrors?.input_modalities}
                    >
                      <Checkbox.Group<InputModality>
                        aria-label={`输入类型 ${index + 1}`}
                        value={model.input_modalities}
                        options={[
                          { value: 'text', label: '文本' },
                          { value: 'image', label: '图片' },
                        ]}
                        onChange={(values) =>
                          updateModel(model.key, {
                            input_modalities: values,
                          })
                        }
                      />
                    </Form.Item>

                    <Form.Item
                      label={
                        <Space size={6}>
                          <span>推理等级</span>
                          <Tooltip title="档位由网关统一命名，API 参数值由协议适配器翻译。只有在此配置的档位才允许请求。">
                            <Typography.Text type="secondary">?</Typography.Text>
                          </Tooltip>
                        </Space>
                      }
                    >
                      <Switch
                        aria-label={`启用推理等级 ${index + 1}`}
                        checked={model.reasoning_enabled}
                        onChange={(reasoning_enabled) =>
                          updateModel(model.key, { reasoning_enabled })
                        }
                      />
                    </Form.Item>

                    {model.reasoning_enabled ? (
                      <div className="provider-reasoning">
                        <Alert
                          type={modelErrors?.reasoning ? 'error' : 'info'}
                          showIcon
                          title={
                            modelErrors?.reasoning ??
                            'API 参数值只允许协议已支持的档位映射；不要填写 URL、Header 或密钥。'
                          }
                        />
                        {model.reasoning_levels.map((level, levelIndex) => {
                          const used = new Set(
                            model.reasoning_levels.map((item) => item.level),
                          );
                          return (
                            <Flex
                              key={level.key}
                              gap="small"
                              align="center"
                              className="provider-reasoning-row"
                            >
                              <Select<ReasoningLevel>
                                aria-label={`推理档位 ${index + 1}-${levelIndex + 1}`}
                                value={level.level}
                                options={reasoningLevelOptions.map((option) => ({
                                  ...option,
                                  disabled:
                                    option.value !== level.level &&
                                    used.has(option.value),
                                }))}
                                onChange={(nextLevel) =>
                                  updateReasoningLevel(model.key, level.key, {
                                    level: nextLevel,
                                  })
                                }
                                className="provider-reasoning-level"
                              />
                              <Input
                                aria-label={`推理 API 参数值 ${index + 1}-${levelIndex + 1}`}
                                value={level.api_value}
                                placeholder={
                                  level.level === 'off'
                                    ? '可留空，表示关闭思考'
                                    : '例如 low'
                                }
                                onChange={(event) =>
                                  updateReasoningLevel(model.key, level.key, {
                                    api_value: event.target.value,
                                  })
                                }
                              />
                              <Button
                                type="text"
                                danger
                                aria-label={`删除推理档位 ${index + 1}-${levelIndex + 1}`}
                                disabled={model.reasoning_levels.length <= 1}
                                icon={<DeleteOutlined />}
                                onClick={() =>
                                  removeReasoningLevel(model.key, level.key)
                                }
                              />
                            </Flex>
                          );
                        })}
                        <Button
                          size="small"
                          icon={<PlusOutlined />}
                          disabled={
                            model.reasoning_levels.length >= MAX_REASONING_LEVELS
                          }
                          onClick={() => addReasoningLevel(model.key)}
                        >
                          添加档位
                        </Button>
                      </div>
                    ) : null}
                  </div>
                ) : null}
              </div>
            );
          })}
        </Space>
      )}
    </div>
  );
}
