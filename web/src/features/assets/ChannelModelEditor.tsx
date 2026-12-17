import {
  ArrowDownOutlined,
  ArrowUpOutlined,
  DeleteOutlined,
} from '@ant-design/icons';
import {
  Button,
  Checkbox,
  Flex,
  Form,
  Input,
  Select,
  Space,
  Tag,
  Typography,
} from 'antd';
import { getErrorMessage } from '../../shared/api/errors';
import type {
  ChannelModelFormErrors,
  ChannelModelFormValue,
} from './channelModelForm';
import type { ProviderModel } from './types';

interface ChannelModelEditorProps {
  models: ChannelModelFormValue[];
  errors: ChannelModelFormErrors;
  providerSelected: boolean;
  providerModels?: ProviderModel[];
  providerModelsPending: boolean;
  providerModelsError?: unknown;
  allowSavedModelRebind: boolean;
  onChange: (models: ChannelModelFormValue[]) => void;
}

export function ChannelModelEditor({
  models,
  errors,
  providerSelected,
  providerModels,
  providerModelsPending,
  providerModelsError,
  allowSavedModelRebind,
  onChange,
}: ChannelModelEditorProps) {
  const catalog = providerModels ?? [];

  const updateModel = (
    key: string,
    patch: Partial<Omit<ChannelModelFormValue, 'key'>>,
  ) => {
    onChange(
      models.map((model) =>
        model.key === key ? { ...model, ...patch } : model,
      ),
    );
  };

  const moveModel = (index: number, offset: -1 | 1) => {
    const target = index + offset;
    if (target < 0 || target >= models.length) return;
    const next = [...models];
    [next[index], next[target]] = [next[target], next[index]];
    onChange(next);
  };

  return (
    <Space orientation="vertical" size="middle" className="full-width">
      {models.map((model, index) => {
        const modelErrors = errors[model.key];
        const locked =
          Boolean(model.channel_model_id) && !allowSavedModelRebind;
        const rebinding =
          Boolean(model.channel_model_id) && allowSavedModelRebind;
        const missing = Boolean(
          providerModels &&
            model.provider_model_id &&
            !catalog.some(
              (providerModel) =>
                providerModel.provider_model_id === model.provider_model_id,
            ),
        );
        const errorSummary = modelErrors
          ? Object.values(modelErrors)[0]
          : undefined;
        const selectDisabled =
          locked ||
          !providerSelected ||
          providerModelsPending ||
          Boolean(providerModelsError) ||
          !providerModels;
        const placeholder = locked
          ? '已保存的 Provider 模型绑定不可修改'
          : !providerSelected
            ? '先选择 Provider'
            : providerModelsPending
              ? '正在加载 Provider 模型'
              : providerModelsError
                ? '无法加载 Provider 模型目录'
                : catalog.length === 0
                  ? '该 Provider 暂无上游模型'
                  : rebinding
                    ? '重新选择 Provider 模型'
                    : '选择 Provider 模型';
        const selectHelp =
          modelErrors?.provider_model_id ??
          (missing && !providerModelsPending
            ? '所选 Provider 模型不在该 Provider 当前目录，请重新选择。'
            : locked
              ? '已有渠道模型不能更换绑定的 Provider 模型；如需更换请删除该行后新增。'
              : providerModelsError
                ? `无法加载 Provider 模型目录：${getErrorMessage(providerModelsError)}`
                : rebinding
                  ? 'channel_model_id 保持不变，请重新选择当前 Provider 的模型。'
                : undefined);

        return (
          <div
            key={model.key}
            role="group"
            aria-label={`渠道模型第 ${index + 1} 行`}
            className={`provider-model-row channel-model-row${errorSummary ? ' provider-model-row--error' : ''}`}
          >
            <div className="provider-model-row__header">
              <div className="provider-model-row__title">
                <Space size={6} wrap>
                  <Typography.Text strong>
                    {model.upstream_model.trim() || '未命名渠道模型'}
                  </Typography.Text>
                  {model.disabled ? (
                    <Tag color="red">已禁用</Tag>
                  ) : (
                    <Tag color="green">已启用</Tag>
                  )}
                  {locked ? <Tag>已保存</Tag> : null}
                </Space>
                <Typography.Text type="secondary">
                  {model.provider_model_id
                    ? `Provider 模型 ${model.provider_model_id}`
                    : '尚未绑定 Provider 模型'}
                </Typography.Text>
                {errorSummary ? (
                  <Typography.Text type="danger">
                    {errorSummary}
                  </Typography.Text>
                ) : null}
              </div>
              <Space size={2}>
                <Button
                  type="text"
                  size="small"
                  aria-label={`上移渠道模型 ${index + 1}`}
                  disabled={index === 0}
                  icon={<ArrowUpOutlined />}
                  onClick={() => moveModel(index, -1)}
                />
                <Button
                  type="text"
                  size="small"
                  aria-label={`下移渠道模型 ${index + 1}`}
                  disabled={index === models.length - 1}
                  icon={<ArrowDownOutlined />}
                  onClick={() => moveModel(index, 1)}
                />
                <Button
                  type="text"
                  danger
                  size="small"
                  aria-label={`删除渠道模型 ${index + 1}`}
                  icon={<DeleteOutlined />}
                  onClick={() =>
                    onChange(
                      models.filter(({ key }) => key !== model.key),
                    )
                  }
                />
              </Space>
            </div>
            <div className="provider-model-row__body">
              <Flex gap="middle" wrap>
                <Form.Item
                  label="Provider 模型"
                  required
                  validateStatus={
                    modelErrors?.provider_model_id ? 'error' : undefined
                  }
                  help={selectHelp}
                  className="provider-model-field"
                >
                  <Select
                    aria-label={`渠道模型 Provider 模型 ${index + 1}`}
                    placeholder={placeholder}
                    showSearch
                    optionFilterProp="label"
                    value={model.provider_model_id || undefined}
                    disabled={selectDisabled}
                    loading={providerModelsPending}
                    options={catalog.map((providerModel) => ({
                      value: providerModel.provider_model_id,
                      label: providerModel.display_name
                        ? `${providerModel.display_name}（${providerModel.upstream_model}）`
                        : providerModel.upstream_model,
                    }))}
                    onChange={(providerModelId) => {
                      const providerModel = catalog.find(
                        (item) =>
                          item.provider_model_id === providerModelId,
                      );
                      updateModel(model.key, {
                        provider_model_id: providerModelId,
                        upstream_model:
                          providerModel?.upstream_model ??
                          model.upstream_model,
                      });
                    }}
                  />
                </Form.Item>
                <Form.Item
                  label="实际上游模型"
                  required
                  validateStatus={
                    modelErrors?.upstream_model ? 'error' : undefined
                  }
                  help={modelErrors?.upstream_model}
                  className="provider-model-field"
                >
                  <Input
                    aria-label={`实际上游模型 ${index + 1}`}
                    value={model.upstream_model}
                    maxLength={256}
                    autoComplete="off"
                    placeholder="实际发送给上游的模型 ID"
                    onChange={(event) =>
                      updateModel(model.key, {
                        upstream_model: event.target.value,
                      })
                    }
                  />
                </Form.Item>
                <Form.Item label="状态" className="provider-model-field">
                  <Checkbox
                    aria-label={`禁用渠道模型 ${index + 1}`}
                    checked={model.disabled}
                    onChange={(event) =>
                      updateModel(model.key, {
                        disabled: event.target.checked,
                      })
                    }
                  >
                    禁用
                  </Checkbox>
                </Form.Item>
              </Flex>
            </div>
          </div>
        );
      })}
    </Space>
  );
}
