import { useId, useState } from 'react';
import { useMutation } from '@tanstack/react-query';
import { Alert, Button, Form, Input, Modal, Space } from 'antd';
import { getErrorMessage } from '../../../shared/api/errors';
import { mcpNameError } from '../form';

interface CreateMcpNameModalProps {
  title: string;
  label: string;
  placeholder: string;
  help?: string;
  okText: string;
  create: (name: string) => Promise<unknown>;
  onClose: () => void;
  onCreated: () => void | Promise<void>;
}

interface NameValues {
  name: string;
}

export function CreateMcpNameModal({
  title,
  label,
  placeholder,
  help,
  okText,
  create,
  onClose,
  onCreated,
}: CreateMcpNameModalProps) {
  const [form] = Form.useForm<NameValues>();
  const formId = useId();
  const [formError, setFormError] = useState<string | null>(null);
  const mutation = useMutation({
    mutationFn: create,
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
      title={title}
      width={520}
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
            {okText}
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
        <Form
          form={form}
          id={formId}
          layout="vertical"
          onValuesChange={() => {
            if (formError) setFormError(null);
          }}
          onFinish={(values) => {
            const error = mcpNameError(values.name);
            if (error) {
              setFormError(error);
              form.setFields([{ name: 'name', errors: [error] }]);
              return;
            }
            setFormError(null);
            mutation.reset();
            mutation.mutate(values.name.trim());
          }}
        >
          <Form.Item
            name="name"
            label={label}
            extra={help}
            rules={[
              {
                validator: async (_, value: string | undefined) => {
                  const error = mcpNameError(value ?? '');
                  if (error) throw new Error(error);
                },
              },
            ]}
          >
            <Input aria-label={label} placeholder={placeholder} autoFocus />
          </Form.Item>
        </Form>
      </Space>
    </Modal>
  );
}
