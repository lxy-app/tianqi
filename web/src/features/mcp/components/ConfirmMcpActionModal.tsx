import type { ReactNode } from 'react';
import { Alert, Modal, Space } from 'antd';
import { getErrorMessage } from '../../../shared/api/errors';

interface ConfirmMcpActionModalProps {
  open: boolean;
  title: string;
  okText: string;
  danger?: boolean;
  loading: boolean;
  error: unknown;
  description: ReactNode;
  warning: string;
  onCancel: () => void;
  onConfirm: () => void;
}

export function ConfirmMcpActionModal({
  open,
  title,
  okText,
  danger = false,
  loading,
  error,
  description,
  warning,
  onCancel,
  onConfirm,
}: ConfirmMcpActionModalProps) {
  return (
    <Modal
      open={open}
      title={title}
      okText={okText}
      cancelText="取消"
      confirmLoading={loading}
      closable={!loading}
      mask={{ closable: !loading }}
      cancelButtonProps={{ disabled: loading }}
      okButtonProps={{ danger, disabled: loading }}
      onCancel={() => {
        if (!loading) onCancel();
      }}
      onOk={() => {
        if (!loading) onConfirm();
      }}
    >
      <Space orientation="vertical" size="middle" className="full-width">
        {error ? (
          <Alert
            type="error"
            showIcon
            title="操作未完成"
            description={
              <Space orientation="vertical" size={4}>
                <span>{getErrorMessage(error)}</span>
                <span>未自动重试写操作；确认弹窗已保留。</span>
              </Space>
            }
          />
        ) : null}
        <Alert type="info" showIcon title="影响说明" description={description} />
        <Alert type="warning" showIcon title="请确认" description={warning} />
      </Space>
    </Modal>
  );
}
