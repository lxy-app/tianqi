import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import {
  Alert,
  Button,
  Card,
  Empty,
  Form,
  Input,
  Modal,
  Space,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { ApiError, getErrorMessage } from '../../shared/api/errors';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import {
  createChannelCredential,
  disableChannelCredential,
  rotateChannelCredential,
} from './api';
import {
  invalidateChannelCredentialQueries,
  useChannelCredentialsQuery,
} from './queries';
import type { ChannelCredential } from './types';

interface ChannelCredentialsCardProps {
  channelId: string;
  canWrite: boolean;
}

type CredentialAction =
  | { type: 'create' }
  | { type: 'rotate'; credential: ChannelCredential }
  | { type: 'disable'; credential: ChannelCredential };

function credentialLabelError(label: string) {
  const value = label.trim();
  if (!value) return '请输入凭证标签。';
  if (value.length > 64) return '凭证标签不能超过 64 个字符。';
  if (!/^[\x21-\x7e]+$/.test(value)) {
    return '凭证标签只能包含可见 ASCII 字符，不能包含空白。';
  }
  return undefined;
}

function credentialApiKeyError(apiKey: string) {
  if (!apiKey) return '请输入 API Key。';
  if (apiKey.length > 4096) return 'API Key 不能超过 4096 个字符。';
  if (!/^[\x21-\x7e]+$/.test(apiKey)) {
    return 'API Key 只能包含可见 ASCII 字符，不能包含空白或控制字符。';
  }
  return undefined;
}

function unknownOutcome(error: unknown) {
  return error != null && (!(error instanceof ApiError) || error.status === 503);
}

function OperationErrorAlert({
  title,
  error,
}: {
  title: string;
  error: unknown;
}) {
  return (
    <Alert
      type="error"
      showIcon
      title={title}
      description={
        <Space orientation="vertical" size={4}>
          <span>{getErrorMessage(error)}</span>
          {unknownOutcome(error) ? (
            <span>
              网络失败或 503 的结果可能未知，请刷新凭证列表核对状态，不要盲目重试。
            </span>
          ) : null}
        </Space>
      }
    />
  );
}

interface CredentialModalProps {
  channelId: string;
  onDone: (message: string) => void;
  onCancel: () => void;
}

function CreateCredentialModal({
  channelId,
  onDone,
  onCancel,
}: CredentialModalProps) {
  const [label, setLabel] = useState('');
  const [apiKey, setApiKey] = useState('');
  const [labelError, setLabelError] = useState<string | undefined>();
  const [apiKeyError, setApiKeyError] = useState<string | undefined>();
  const [error, setError] = useState<unknown>(null);
  const [pending, setPending] = useState(false);

  const submit = async () => {
    if (pending) return;
    const nextLabelError = credentialLabelError(label);
    const nextApiKeyError = credentialApiKeyError(apiKey);
    setLabelError(nextLabelError);
    setApiKeyError(nextApiKeyError);
    if (nextLabelError || nextApiKeyError) return;
    setPending(true);
    setError(null);
    try {
      const response = await createChannelCredential(channelId, {
        label: label.trim(),
        api_key: apiKey,
      });
      onDone(
        response.changed
          ? '凭证已新增，后端已确认。'
          : '凭证已存在，后端已确认。',
      );
    } catch (caught) {
      setError(caught);
      setPending(false);
    }
  };

  return (
    <Modal
      open
      title="新增凭证"
      destroyOnHidden
      keyboard
      mask={{ closable: !pending }}
      closable={pending ? false : { 'aria-label': '关闭新增凭证弹窗' }}
      onCancel={() => {
        if (!pending) onCancel();
      }}
      footer={
        <>
          <Button disabled={pending} onClick={onCancel}>
            取消
          </Button>
          <Button
            type="primary"
            loading={pending}
            onClick={() => void submit()}
          >
            保存凭证
          </Button>
        </>
      }
    >
      <Space orientation="vertical" size="middle" className="full-width">
        {error ? (
          <OperationErrorAlert title="新增凭证失败" error={error} />
        ) : null}
        <Form layout="vertical" requiredMark>
          <Form.Item
            label="凭证标签"
            required
            validateStatus={labelError ? 'error' : undefined}
            help={labelError}
          >
            <Input
              aria-label="凭证标签"
              value={label}
              maxLength={64}
              autoComplete="off"
              placeholder="例如 seat-01"
              onChange={(event) => setLabel(event.target.value)}
            />
          </Form.Item>
          <Form.Item
            label="API Key"
            required
            validateStatus={apiKeyError ? 'error' : undefined}
            help={apiKeyError}
          >
            <Input.Password
              aria-label="API Key"
              value={apiKey}
              autoComplete="new-password"
              placeholder="输入 API Key（只写，不会回显）"
              onChange={(event) => setApiKey(event.target.value)}
            />
          </Form.Item>
        </Form>
        <Typography.Text type="secondary">
          API Key 只在提交时发送到服务端，加密保存并绑定当前已保存 Provider 的 Base URL Origin；不会写入浏览器存储、URL 或日志，页面也不会显示。
        </Typography.Text>
      </Space>
    </Modal>
  );
}

interface RotateCredentialModalProps extends CredentialModalProps {
  credential: ChannelCredential;
}

function RotateCredentialModal({
  channelId,
  credential,
  onDone,
  onCancel,
}: RotateCredentialModalProps) {
  const [apiKey, setApiKey] = useState('');
  const [apiKeyError, setApiKeyError] = useState<string | undefined>();
  const [error, setError] = useState<unknown>(null);
  const [pending, setPending] = useState(false);

  const submit = async () => {
    if (pending) return;
    const nextApiKeyError = credentialApiKeyError(apiKey);
    setApiKeyError(nextApiKeyError);
    if (nextApiKeyError) return;
    setPending(true);
    setError(null);
    try {
      const response = await rotateChannelCredential(
        channelId,
        credential.id,
        { api_key: apiKey },
      );
      onDone(
        response.changed
          ? '凭证已轮换，后端已确认。'
          : '凭证内容未变化，后端已确认。',
      );
    } catch (caught) {
      setError(caught);
      setPending(false);
    }
  };

  return (
    <Modal
      open
      title="轮换凭证"
      destroyOnHidden
      keyboard
      mask={{ closable: !pending }}
      closable={pending ? false : { 'aria-label': '关闭轮换凭证弹窗' }}
      onCancel={() => {
        if (!pending) onCancel();
      }}
      footer={
        <>
          <Button disabled={pending} onClick={onCancel}>
            取消
          </Button>
          <Button
            type="primary"
            loading={pending}
            onClick={() => void submit()}
          >
            轮换凭证
          </Button>
        </>
      }
    >
      <Space orientation="vertical" size="middle" className="full-width">
        {error ? (
          <OperationErrorAlert title="轮换凭证失败" error={error} />
        ) : null}
        <Typography.Text>
          凭证标签：<Typography.Text strong>{credential.label}</Typography.Text>
        </Typography.Text>
        <Typography.Text type="secondary">
          只写入新的 API Key；凭证标签保持不变，按当前已保存 Provider 的 Origin 重新加密绑定；禁用状态不变，不会重新启用。
        </Typography.Text>
        <Form layout="vertical" requiredMark>
          <Form.Item
            label="新 API Key"
            required
            validateStatus={apiKeyError ? 'error' : undefined}
            help={apiKeyError}
          >
            <Input.Password
              aria-label="新 API Key"
              value={apiKey}
              autoComplete="new-password"
              placeholder="输入新的 API Key（只写，不会回显）"
              onChange={(event) => setApiKey(event.target.value)}
            />
          </Form.Item>
        </Form>
        <Typography.Text type="secondary">
          API Key 不会写入浏览器存储、URL 或日志，页面也不会显示。
        </Typography.Text>
      </Space>
    </Modal>
  );
}

interface DisableCredentialModalProps extends CredentialModalProps {
  credential: ChannelCredential;
}

function DisableCredentialModal({
  channelId,
  credential,
  onDone,
  onCancel,
}: DisableCredentialModalProps) {
  const [error, setError] = useState<unknown>(null);
  const [pending, setPending] = useState(false);

  const submit = async () => {
    if (pending) return;
    setPending(true);
    setError(null);
    try {
      const response = await disableChannelCredential(
        channelId,
        credential.id,
      );
      onDone(
        response.changed
          ? '凭证已禁用，后端已确认。'
          : '凭证已处于禁用状态，后端已确认。',
      );
    } catch (caught) {
      setError(caught);
      setPending(false);
    }
  };

  return (
    <Modal
      open
      title="禁用凭证"
      destroyOnHidden
      keyboard
      mask={{ closable: !pending }}
      closable={pending ? false : { 'aria-label': '关闭禁用凭证弹窗' }}
      onCancel={() => {
        if (!pending) onCancel();
      }}
      footer={
        <>
          <Button disabled={pending} onClick={onCancel}>
            取消
          </Button>
          <Button
            danger
            type="primary"
            loading={pending}
            onClick={() => void submit()}
          >
            确认禁用
          </Button>
        </>
      }
    >
      <Space orientation="vertical" size="middle" className="full-width">
        {error ? (
          <OperationErrorAlert title="禁用凭证失败" error={error} />
        ) : null}
        <Typography.Text>
          确认禁用凭证：
          <Typography.Text strong>{credential.label}</Typography.Text>
        </Typography.Text>
        <Alert
          type="warning"
          showIcon
          title="禁用影响"
          description="禁用后新请求不再使用该凭证；不会删除凭证记录，也不会影响该渠道的其他凭证。"
        />
        <Alert
          type="info"
          showIcon
          title="审计说明"
          description="禁用操作记录 actor、request_id 与凭证标识，不保存或展示密文。"
        />
      </Space>
    </Modal>
  );
}

export function ChannelCredentialsCard({
  channelId,
  canWrite,
}: ChannelCredentialsCardProps) {
  const queryClient = useQueryClient();
  const query = useChannelCredentialsQuery(channelId);
  const [action, setAction] = useState<CredentialAction | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  if (query.isPending) {
    return (
      <Card loading title="渠道凭证">
        <p>正在加载渠道凭证。</p>
      </Card>
    );
  }

  if (query.isError) {
    return (
      <Card title="渠道凭证">
        <ApiErrorState
          title="无法加载渠道凭证"
          error={query.error}
          onRetry={() => void query.refetch()}
        />
      </Card>
    );
  }

  const credentials = query.data.items;
  const complete = (message: string) => {
    setAction(null);
    setNotice(message);
    void invalidateChannelCredentialQueries(queryClient, channelId);
  };
  const columns: TableProps<ChannelCredential>['columns'] = [
    {
      title: '标签',
      dataIndex: 'label',
      key: 'label',
      render: (label: string) => <Typography.Text strong>{label}</Typography.Text>,
    },
    {
      title: '状态',
      dataIndex: 'disabled_at',
      key: 'status',
      width: 110,
      render: (disabledAt: string | null | undefined) =>
        disabledAt ? (
          <Tag color="red">已禁用</Tag>
        ) : (
          <Tag color="green">已启用</Tag>
        ),
    },
    {
      title: '绑定 Origin',
      dataIndex: 'origin',
      key: 'origin',
    },
    {
      title: '更新时间',
      dataIndex: 'updated_at',
      key: 'updated_at',
      width: 190,
      render: (value: string) => <DateTimeText value={value} />,
    },
    ...(canWrite
      ? [
          {
            title: '操作',
            key: 'actions',
            width: 180,
            render: (_: unknown, credential: ChannelCredential) => (
              <Space size={4} wrap>
                <Button
                  size="small"
                  aria-label={`轮换凭证 ${credential.label}`}
                  onClick={() => {
                    setNotice(null);
                    setAction({ type: 'rotate', credential });
                  }}
                >
                  轮换
                </Button>
                {credential.disabled_at == null ? (
                  <Button
                    size="small"
                    danger
                    aria-label={`禁用凭证 ${credential.label}`}
                    onClick={() => {
                      setNotice(null);
                      setAction({ type: 'disable', credential });
                    }}
                  >
                    禁用
                  </Button>
                ) : null}
              </Space>
            ),
          },
        ]
      : []),
  ];

  return (
    <>
      <Card
        title="渠道凭证"
        extra={
          canWrite ? (
            <Button
              type="primary"
              size="small"
              onClick={() => {
                setNotice(null);
                setAction({ type: 'create' });
              }}
            >
              新增凭证
            </Button>
          ) : (
            <Tag>只读</Tag>
          )
        }
      >
        <Space orientation="vertical" size="middle" className="full-width">
          {!canWrite ? (
            <Alert
              type="info"
              showIcon
              title="当前为只读模式"
              description="只有 platform_admin 可以新增、轮换或禁用渠道凭证；其他管理角色只能查看凭证标签、状态与绑定 Origin。"
            />
          ) : null}
          {notice ? (
            <Alert
              type="success"
              showIcon
              title={notice}
              closable
              onClose={() => setNotice(null)}
            />
          ) : null}
          <Typography.Text type="secondary">
            API Key 只写不读；这里只显示标签、状态、绑定 Origin 与更新时间，不展示密文。模型发现和上游调用要求启用凭证的 Origin 与当前 Provider 匹配。
          </Typography.Text>
          {credentials.length === 0 ? (
            <Empty
              image={Empty.PRESENTED_IMAGE_SIMPLE}
              description="该渠道尚未配置凭证"
            >
              <Typography.Text type="secondary">
                请新增至少一个与当前 Provider Origin 匹配的启用凭证。切换为不同 Origin 的 Provider 前，必须先禁用旧 Origin 的启用凭证。
              </Typography.Text>
            </Empty>
          ) : (
            <Table<ChannelCredential>
              rowKey="id"
              size="small"
              pagination={false}
              dataSource={credentials}
              columns={columns}
              scroll={{ x: 720 }}
            />
          )}
        </Space>
      </Card>
      {action?.type === 'create' ? (
        <CreateCredentialModal
          channelId={channelId}
          onDone={complete}
          onCancel={() => setAction(null)}
        />
      ) : null}
      {action?.type === 'rotate' ? (
        <RotateCredentialModal
          channelId={channelId}
          credential={action.credential}
          onDone={complete}
          onCancel={() => setAction(null)}
        />
      ) : null}
      {action?.type === 'disable' ? (
        <DisableCredentialModal
          channelId={channelId}
          credential={action.credential}
          onDone={complete}
          onCancel={() => setAction(null)}
        />
      ) : null}
    </>
  );
}
