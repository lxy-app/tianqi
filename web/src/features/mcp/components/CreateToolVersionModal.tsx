import { useId, useState } from 'react';
import { useMutation } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Form,
  Input,
  InputNumber,
  Modal,
  Select,
  Space,
  Tag,
  Typography,
} from 'antd';
import { getErrorMessage } from '../../../shared/api/errors';
import { createMcpToolVersion } from '../api';
import { riskLevelOptions } from '../config';
import {
  EMPTY_TOOL_SCHEMA_TEXT,
  formatSchemaTemplate,
} from '../form';
import type { OperationChoice } from '../form';
import type { McpRiskLevel, McpTool } from '../types';

interface CreateToolVersionModalProps {
  tool: McpTool;
  operationChoices: OperationChoice[];
  onClose: () => void;
  onCreated: () => void | Promise<void>;
}

interface ToolVersionValues {
  description?: string;
  rest_operation_id: string;
  input_schema: string;
  risk_level: McpRiskLevel;
  timeout_seconds: number;
}

export function CreateToolVersionModal({
  tool,
  operationChoices,
  onClose,
  onCreated,
}: CreateToolVersionModalProps) {
  const [form] = Form.useForm<ToolVersionValues>();
  const formId = useId();
  const [formError, setFormError] = useState<string | null>(null);
  const mutation = useMutation({
    mutationFn: (values: ToolVersionValues) =>
      createMcpToolVersion(tool.id, {
        description: values.description?.trim() || undefined,
        effect: 'read',
        input_schema: JSON.parse(values.input_schema) as unknown,
        rest_operation_id: values.rest_operation_id,
        risk_level: values.risk_level,
        timeout_seconds: values.timeout_seconds,
      }),
    retry: false,
    onSuccess: async () => {
      await onCreated();
      onClose();
    },
  });
  const pending = mutation.isPending;

  return (
    <Modal
      open
      title={`新增工具版本 · ${tool.name}`}
      width={760}
      destroyOnHidden
      closable={!pending}
      mask={{ closable: !pending }}
      onCancel={() => {
        if (!pending) onClose();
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
            disabled={operationChoices.length === 0}
          >
            创建草稿版本
          </Button>
        </>
      }
    >
      <Space orientation="vertical" size="middle" className="full-width">
        {formError || mutation.error ? (
          <Alert
            type="error"
            showIcon
            title="创建失败"
            description={formError ?? getErrorMessage(mutation.error)}
          />
        ) : null}
        {operationChoices.length === 0 ? (
          <Alert
            type="warning"
            showIcon
            title="缺少可绑定的 REST Operation"
            description="请先在 REST API 页签登记 API 和 GET Operation，再创建工具版本。"
          />
        ) : null}
        <Alert
          type="info"
          showIcon
          title="不可变版本"
          description="版本创建后内容不可修改，发布后不可删除；Schema、目标 Operation、风险等级或超时变化都必须创建新版本。当前只读 MVP 固定为 read 且不会向上游注入凭证。"
        />
        <Form
          form={form}
          id={formId}
          layout="vertical"
          initialValues={{
            input_schema: EMPTY_TOOL_SCHEMA_TEXT,
            risk_level: 'low',
            timeout_seconds: 30,
          }}
          onValuesChange={(changed: Partial<ToolVersionValues>) => {
            if (formError) setFormError(null);
            if (changed.rest_operation_id) {
              const choice = operationChoices.find(
                (item) => item.value === changed.rest_operation_id,
              );
              if (choice) {
                form.setFieldValue(
                  'input_schema',
                  formatSchemaTemplate(choice.operation),
                );
              }
            }
          }}
          onFinish={(values) => {
            let inputSchema: unknown;
            try {
              inputSchema = JSON.parse(values.input_schema);
            } catch {
              const error = '输入 Schema 必须是合法 JSON。';
              form.setFields([
                { name: 'input_schema', errors: [error] },
              ]);
              setFormError(error);
              return;
            }
            if (
              typeof inputSchema !== 'object' ||
              inputSchema === null ||
              Array.isArray(inputSchema)
            ) {
              const error = '输入 Schema 必须是 JSON 对象。';
              form.setFields([
                { name: 'input_schema', errors: [error] },
              ]);
              setFormError(error);
              return;
            }
            setFormError(null);
            mutation.reset();
            mutation.mutate(values);
          }}
        >
          <Form.Item
            name="rest_operation_id"
            label="固定 REST Operation"
            rules={[{ required: true, message: '请选择 REST Operation。' }]}
            extra="选择 Operation 后会自动生成匹配路径与 Query 参数的 Schema 模板；切换 Operation 会重新生成模板。"
          >
            <Select
              aria-label="固定 REST Operation"
              showSearch
              optionFilterProp="label"
              placeholder="选择 REST Operation"
              options={operationChoices.map((choice) => ({
                value: choice.value,
                label: choice.label,
              }))}
            />
          </Form.Item>
          <Form.Item name="description" label="描述">
            <Input.TextArea
              aria-label="描述"
              rows={2}
              maxLength={2000}
              showCount
              placeholder="向 MCP Client 展示的工具用途"
            />
          </Form.Item>
          <Space size="middle" wrap align="start">
            <Form.Item name="risk_level" label="风险等级">
              <Select
                aria-label="风险等级"
                options={riskLevelOptions}
                style={{ width: 160 }}
              />
            </Form.Item>
            <Form.Item
              name="timeout_seconds"
              label="超时秒数"
              rules={[
                {
                  type: 'number',
                  min: 1,
                  max: 120,
                  message: '超时秒数必须在 1 到 120 之间。',
                },
              ]}
            >
              <InputNumber
                aria-label="超时秒数"
                min={1}
                max={120}
                precision={0}
              />
            </Form.Item>
            <Form.Item label="副作用">
              <Tag color="blue">read（只读）</Tag>
            </Form.Item>
          </Space>
          <Form.Item
            name="input_schema"
            label="输入 Schema（JSON Schema 安全子集）"
            extra={
              <Typography.Text type="secondary">
                根节点必须为 object 且 additionalProperties=false；属性只支持 string、integer、number、boolean；属性集合必须与固定路径/Query 参数完全一致。
              </Typography.Text>
            }
            rules={[
              {
                validator: async (_, value: string | undefined) => {
                  if (!value?.trim()) throw new Error('请输入输入 Schema。');
                  try {
                    const parsed: unknown = JSON.parse(value);
                    if (
                      typeof parsed !== 'object' ||
                      parsed === null ||
                      Array.isArray(parsed)
                    ) {
                      throw new Error('输入 Schema 必须是 JSON 对象。');
                    }
                  } catch (error) {
                    throw new Error(
                      error instanceof Error
                        ? error.message
                        : '输入 Schema 必须是合法 JSON。',
                    );
                  }
                },
              },
            ]}
          >
            <Input.TextArea
              aria-label="输入 Schema"
              className="mcp-schema-input"
              rows={12}
            />
          </Form.Item>
        </Form>
      </Space>
    </Modal>
  );
}
