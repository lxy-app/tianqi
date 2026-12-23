import { useId, useState } from 'react';
import { useMutation } from '@tanstack/react-query';
import { Alert, Button, Form, Input, Modal, Space } from 'antd';
import { getErrorMessage } from '../../../shared/api/errors';
import { createMcpRestApi } from '../api';
import { mcpBaseUrlError, mcpNameError } from '../form';

interface CreateRestApiModalProps {
  tenantId?: string;
  onClose: () => void;
  onCreated: () => void | Promise<void>;
}

interface RestApiValues {
  name: string;
  base_url: string;
}

export function CreateRestApiModal({
  tenantId,
  onClose,
  onCreated,
}: CreateRestApiModalProps) {
  const [form] = Form.useForm<RestApiValues>();
  const formId = useId();
  const [formError, setFormError] = useState<string | null>(null);
  const mutation = useMutation({
    mutationFn: createMcpRestApi,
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
      title="新增 MCP REST API"
      width={560}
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
          >
            创建 REST API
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
        <Alert
          type="info"
          showIcon
          title="固定目标"
          description="Base URL 保存后由服务端校验并固定；调用方不能覆盖目标地址，HTTP Method、Header 和 Body 也不由调用方提供。"
        />
        <Form
          form={form}
          id={formId}
          layout="vertical"
          onValuesChange={() => {
            if (formError) setFormError(null);
          }}
          onFinish={(values) => {
            const nameError = mcpNameError(values.name);
            const urlError = mcpBaseUrlError(values.base_url);
            if (nameError || urlError) {
              if (nameError) {
                form.setFields([{ name: 'name', errors: [nameError] }]);
              }
              if (urlError) {
                form.setFields([{ name: 'base_url', errors: [urlError] }]);
              }
              setFormError(nameError ?? urlError ?? null);
              return;
            }
            setFormError(null);
            mutation.reset();
            mutation.mutate({
              name: values.name.trim(),
              base_url: values.base_url.trim(),
              ...(tenantId ? { tenant_id: tenantId } : {}),
            });
          }}
        >
          <Form.Item
            name="name"
            label="REST API 名称"
            extra="用于管理面识别，也会出现在工具版本的目标 Operation 标签中。"
            rules={[
              {
                validator: async (_, value: string | undefined) => {
                  const error = mcpNameError(value ?? '');
                  if (error) throw new Error(error);
                },
              },
            ]}
          >
            <Input aria-label="REST API 名称" placeholder="erp" autoFocus />
          </Form.Item>
          <Form.Item
            name="base_url"
            label="Base URL"
            extra="当前只读 MVP 仅允许无凭证的上游 GET Operation；非回环部署应使用 HTTPS。"
            rules={[
              {
                validator: async (_, value: string | undefined) => {
                  const error = mcpBaseUrlError(value ?? '');
                  if (error) throw new Error(error);
                },
              },
            ]}
          >
            <Input
              aria-label="Base URL"
              placeholder="https://erp.example.com/api"
            />
          </Form.Item>
        </Form>
      </Space>
    </Modal>
  );
}
