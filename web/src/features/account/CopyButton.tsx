import { CopyOutlined } from '@ant-design/icons';
import { App as AntdApp, Button } from 'antd';
import { useState } from 'react';

interface CopyButtonProps {
  text: string;
  label: string;
  successMessage?: string;
}

export function CopyButton({
  text,
  label,
  successMessage = '已复制',
}: CopyButtonProps) {
  const { message } = AntdApp.useApp();
  const [pending, setPending] = useState(false);

  const copy = async () => {
    if (pending) return;
    setPending(true);
    try {
      if (!navigator.clipboard?.writeText) {
        throw new Error('Clipboard API is unavailable');
      }
      await navigator.clipboard.writeText(text);
      void message.success(successMessage);
    } catch {
      void message.error('复制失败，请手动选择文本复制。');
    } finally {
      setPending(false);
    }
  };

  return (
    <Button
      icon={<CopyOutlined />}
      aria-label={label}
      loading={pending}
      onClick={() => void copy()}
    >
      {label}
    </Button>
  );
}
