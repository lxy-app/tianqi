import { useId, useState } from 'react';
import { useMutation } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Form,
  Input,
  Modal,
  Select,
  Space,
  Typography,
} from 'antd';
import { getErrorMessage } from '../../../shared/api/errors';
import { createMcpServiceVersion } from '../api';
import {
  mcpNameError,
  publishedToolVersionChoices,
} from '../form';
import type { McpService, McpTool } from '../types';

interface CreateServiceVersionModalProps {
  service: McpService;
  tools: McpTool[];
  onClose: () => void;
  onCreated: () => void | Promise<void>;
}

interface ExposureFormValue {
  tool_version_id?: string;
  public_name?: string;
}

interface ServiceVersionValues {
  tools: ExposureFormValue[];
}

export function CreateServiceVersionModal({
  service,
  tools,
  onClose,
  onCreated,
}: CreateServiceVersionModalProps) {
  const [form] = Form.useForm<ServiceVersionValues>();
  const formId = useId();
  const [formError, setFormError] = useState<string | null>(null);
  const choices = publishedToolVersionChoices(tools);
  const mutation = useMutation({
    mutationFn: (values: ServiceVersionValues) =>
      createMcpServiceVersion(service.id, {
        tools: values.tools.map((tool) => ({
          tool_version_id: (tool.tool_version_id ?? '').trim(),
          public_name: (tool.public_name ?? '').trim(),
        })),
      }),
    retry: false,
    onSuccess: async () => {
      form.resetFields();
      await onCreated();
      onClose();
    },
  });
  const pending = mutation.isPending;

  return (
    <Modal
      open
      title={`新增服务版本 · ${service.name}`}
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
            disabled={choices.length === 0}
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
        {choices.length === 0 ? (
          <Alert
            type="warning"
            showIcon
            title="没有可暴露的已发布工具版本"
            description="请先在工具页签发布至少一个版本，并确认对应工具未禁用。"
          />
        ) : null}
        <Alert
          type="info"
          showIcon
          title="服务版本与发布"
          description="一个服务版本只能暴露同一工具身份的一个版本；公开工具名在本版本内必须唯一。创建后仍需显式发布为当前 Release；发布不会自动授予任何调用权限。"
        />
        <Form
          form={form}
          id={formId}
          layout="vertical"
          initialValues={{ tools: [{}] }}
          onValuesChange={() => {
            if (formError) setFormError(null);
          }}
          onFinish={(values) => {
            const rows = values.tools ?? [];
            if (rows.length === 0) {
              setFormError('至少需要暴露一个工具版本。');
              return;
            }
            const seenNames = new Set<string>();
            const seenTools = new Set<string>();
            for (const [index, row] of rows.entries()) {
              const toolVersionId = row.tool_version_id?.trim();
              const publicName = row.public_name?.trim() ?? '';
              if (!toolVersionId) {
                setFormError(`第 ${index + 1} 行必须选择工具版本。`);
                return;
              }
              const nameError = mcpNameError(publicName);
              if (nameError) {
                setFormError(`第 ${index + 1} 行公开工具名无效：${nameError}`);
                return;
              }
              const choice = choices.find(
                (candidate) => candidate.value === toolVersionId,
              );
              if (!choice) {
                setFormError(
                  `第 ${index + 1} 行的工具版本不可用，请重新选择已发布且工具未禁用的版本。`,
                );
                return;
              }
              if (seenNames.has(publicName)) {
                setFormError(`公开工具名「${publicName}」重复。`);
                return;
              }
              if (seenTools.has(choice.tool.id)) {
                setFormError(
                  `工具「${choice.tool.name}」在一个服务版本中只能暴露一次。`,
                );
                return;
              }
              seenNames.add(publicName);
              seenTools.add(choice.tool.id);
            }
            setFormError(null);
            mutation.reset();
            mutation.mutate(values);
          }}
        >
          <Form.List name="tools">
            {(fields, { add, remove }) => (
              <Space orientation="vertical" size="small" className="full-width">
                <Typography.Text type="secondary">
                  仅显示已发布且对应工具未禁用的版本。
                </Typography.Text>
                {fields.map((field, index) => (
                  <Space
                    key={field.key}
                    align="start"
                    wrap
                    className="mcp-exposure-row"
                  >
                    <Form.Item
                      name={[field.name, 'tool_version_id']}
                      rules={[
                        { required: true, message: '请选择工具版本。' },
                      ]}
                    >
                      <Select
                        aria-label={`工具版本 ${index + 1}`}
                        showSearch
                        optionFilterProp="label"
                        placeholder="选择已发布工具版本"
                        options={choices.map((choice) => ({
                          value: choice.value,
                          label: choice.label,
                        }))}
                        onChange={(value: string) => {
                          const choice = choices.find(
                            (candidate) => candidate.value === value,
                          );
                          const currentName = form.getFieldValue([
                            'tools',
                            field.name,
                            'public_name',
                          ]) as string | undefined;
                          if (choice && !currentName?.trim()) {
                            form.setFieldValue(
                              ['tools', field.name, 'public_name'],
                              choice.tool.name,
                            );
                          }
                        }}
                        style={{ width: 330 }}
                      />
                    </Form.Item>
                    <Form.Item
                      name={[field.name, 'public_name']}
                      rules={[
                        {
                          validator: async (
                            _,
                            value: string | undefined,
                          ) => {
                            const error = mcpNameError(value ?? '');
                            if (error) throw new Error(error);
                          },
                        },
                      ]}
                    >
                      <Input
                        aria-label={`公开工具名 ${index + 1}`}
                        placeholder="公开工具名，例如 invoice.query"
                        style={{ width: 260 }}
                      />
                    </Form.Item>
                    <Button
                      aria-label={`移除工具暴露 ${index + 1}`}
                      disabled={fields.length <= 1 || pending}
                      onClick={() => remove(field.name)}
                    >
                      移除
                    </Button>
                  </Space>
                ))}
                <Button
                  type="dashed"
                  disabled={pending}
                  onClick={() => add({})}
                >
                  添加暴露工具
                </Button>
              </Space>
            )}
          </Form.List>
        </Form>
      </Space>
    </Modal>
  );
}
