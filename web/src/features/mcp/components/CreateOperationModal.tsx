import { useId, useState } from 'react';
import { useMutation } from '@tanstack/react-query';
import { Alert, Button, Form, Input, Modal, Select, Space } from 'antd';
import { getErrorMessage } from '../../../shared/api/errors';
import { createMcpOperation } from '../api';
import {
  mcpNameError,
  mcpOperationPathError,
  mcpQueryParameterError,
} from '../form';
import type { McpRestApi } from '../types';

interface CreateOperationModalProps {
  api: McpRestApi;
  onClose: () => void;
  onCreated: () => void | Promise<void>;
}

interface OperationValues {
  name: string;
  method: 'GET';
  path_template: string;
  query_parameters?: string[];
}

export function CreateOperationModal({
  api,
  onClose,
  onCreated,
}: CreateOperationModalProps) {
  const [form] = Form.useForm<OperationValues>();
  const formId = useId();
  const [formError, setFormError] = useState<string | null>(null);
  const mutation = useMutation({
    mutationFn: (values: OperationValues) =>
      createMcpOperation(api.id, {
        name: values.name.trim(),
        method: 'GET',
        path_template: values.path_template.trim(),
        query_parameters: (values.query_parameters ?? []).map((value) =>
          value.trim(),
        ),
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
      title={`新增 Operation · ${api.name}`}
      width={640}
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
            创建 Operation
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
          title="固定 GET 映射"
          description="Operation 固定为 GET；Path 模板的每个 {参数} 都必须成为工具版本的必填 Schema 属性，Query 参数只能是这里登记的允许列表。"
        />
        <Form
          form={form}
          id={formId}
          layout="vertical"
          initialValues={{ method: 'GET', query_parameters: [] }}
          onValuesChange={() => {
            if (formError) setFormError(null);
          }}
          onFinish={(values) => {
            const nameError = mcpNameError(values.name);
            const pathError = mcpOperationPathError(values.path_template);
            const queryError = mcpQueryParameterError(
              values.query_parameters ?? [],
            );
            if (nameError || pathError || queryError) {
              if (nameError) {
                form.setFields([{ name: 'name', errors: [nameError] }]);
              }
              if (pathError) {
                form.setFields([
                  { name: 'path_template', errors: [pathError] },
                ]);
              }
              if (queryError) {
                form.setFields([
                  { name: 'query_parameters', errors: [queryError] },
                ]);
              }
              setFormError(nameError ?? pathError ?? queryError ?? null);
              return;
            }
            setFormError(null);
            mutation.reset();
            mutation.mutate(values);
          }}
        >
          <Form.Item
            name="name"
            label="Operation 名称"
            rules={[
              {
                validator: async (_, value: string | undefined) => {
                  const error = mcpNameError(value ?? '');
                  if (error) throw new Error(error);
                },
              },
            ]}
          >
            <Input
              aria-label="Operation 名称"
              placeholder="invoice.get"
              autoFocus
            />
          </Form.Item>
          <Form.Item name="method" label="HTTP Method">
            <Select
              aria-label="HTTP Method"
              options={[{ value: 'GET', label: 'GET（只读 MVP 唯一支持的方法）' }]}
              disabled
            />
          </Form.Item>
          <Form.Item
            name="path_template"
            label="Path 模板"
            extra="路径段可以是固定文本或完整的 {参数}；不支持在同一个路径段内混写。"
            rules={[
              {
                validator: async (_, value: string | undefined) => {
                  const error = mcpOperationPathError(value ?? '');
                  if (error) throw new Error(error);
                },
              },
            ]}
          >
            <Input
              aria-label="Path 模板"
              placeholder="/invoices/{id}"
            />
          </Form.Item>
          <Form.Item
            name="query_parameters"
            label="允许的 Query 参数"
            extra="输入后按 Enter 或逗号添加；参数名不能与路径参数重复。"
          >
            <Select
              aria-label="允许的 Query 参数"
              mode="tags"
              tokenSeparators={[',']}
              placeholder="例如 status"
              options={[]}
            />
          </Form.Item>
        </Form>
      </Space>
    </Modal>
  );
}
