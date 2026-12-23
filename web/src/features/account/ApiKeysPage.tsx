import { useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  DatePicker,
  Form,
  Input,
  Modal,
  Radio,
  Space,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { useState } from 'react';
import { ApiError, getErrorMessage } from '../../shared/api/errors';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { CopyButton } from './CopyButton';
import { createApiKey, revokeApiKey } from './api';
import { disambiguateGroupLabels } from '../governance/groupLabels';
import { expiryToRfc3339 } from './apiKeyExpiry';
import type { ExpiryValue } from './apiKeyExpiry';
import {
  apiKeysQueryKey,
  useApiKeyPolicyQuery,
  useApiKeysQuery,
  useApiKeyRouteGroupsQuery,
} from './queries';
import type {
  ApiKey,
  CreateApiKeyRequest,
  CreateApiKeyResponse,
} from './types';

function unknownOutcome(error: unknown) {
  return error != null && (!(error instanceof ApiError) || error.status === 503);
}

function WriteErrorAlert({
  title,
  error,
}: {
  title: string;
  error: unknown;
}) {
  const conflict = error instanceof ApiError && error.status === 409;
  return (
    <Alert
      type="error"
      showIcon
      title={conflict ? `${title}：发生冲突` : title}
      description={
        <Space orientation="vertical" size={4}>
          <span>{getErrorMessage(error)}</span>
          {conflict ? (
            <span>请修改标签，或减少现有密钥后再提交。</span>
          ) : null}
          {unknownOutcome(error) ? (
            <span>
              网络失败或 503 的结果可能未知，请先刷新列表核对状态，不要盲目重试。
            </span>
          ) : null}
        </Space>
      }
    />
  );
}

interface CreateApiKeyModalProps {
  onCreated: (response: CreateApiKeyResponse) => void;
  onCancel: () => void;
}

function CreateApiKeyModal({ onCreated, onCancel }: CreateApiKeyModalProps) {
  const [label, setLabel] = useState('');
  const [expiry, setExpiry] = useState<ExpiryValue | null>(null);
  const [routeGroupId, setRouteGroupId] = useState<string | null>(null);
  const [labelError, setLabelError] = useState<string>();
  const [expiryError, setExpiryError] = useState<string>();
  const [error, setError] = useState<unknown>(null);
  const [pending, setPending] = useState(false);
  const routeGroupsQuery = useApiKeyRouteGroupsQuery();
  const routeGroupLabels = disambiguateGroupLabels(
    routeGroupsQuery.data?.items ?? [],
  );

  const submit = async () => {
    if (pending) return;
    const normalizedLabel = label.trim();
    const nextLabelError = normalizedLabel
      ? normalizedLabel.length > 64
        ? '标签不能超过 64 个字符。'
        : undefined
      : '请输入密钥标签。';
    const expiryResult = expiryToRfc3339(expiry);
    const nextExpiryError = expiryResult.error;
    setLabelError(nextLabelError);
    setExpiryError(nextExpiryError);
    if (nextLabelError || nextExpiryError) return;

    const input: CreateApiKeyRequest = {
      label: normalizedLabel,
      expires_at: expiryResult.value,
      route_group_id: routeGroupId,
    };
    setPending(true);
    setError(null);
    try {
      onCreated(await createApiKey(input));
    } catch (caught) {
      setError(caught);
      setPending(false);
    }
  };

  return (
    <Modal
      open
      title="创建访问密钥"
      destroyOnHidden
      keyboard={!pending}
      mask={{ closable: !pending }}
      closable={pending ? false : { 'aria-label': '关闭创建访问密钥弹窗' }}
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
            htmlType="submit"
            form="create-api-key-form"
            loading={pending}
          >
            创建密钥
          </Button>
        </>
      }
    >
      <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
        {error ? (
          <WriteErrorAlert title="创建访问密钥失败" error={error} />
        ) : null}
        <Form
          id="create-api-key-form"
          layout="vertical"
          requiredMark
          onFinish={() => void submit()}
        >
          <Form.Item
            label="密钥标签"
            required
            validateStatus={labelError ? 'error' : undefined}
            help={labelError}
          >
            <Input
              aria-label="密钥标签"
              value={label}
              maxLength={64}
              autoComplete="off"
              placeholder="例如：个人开发机"
              onChange={(event) => setLabel(event.target.value)}
            />
          </Form.Item>
          <Form.Item
            label="过期时间（可选）"
            validateStatus={expiryError ? 'error' : undefined}
            help={expiryError ?? '按浏览器本地时间选择，提交时转换为 RFC3339。'}
          >
            <DatePicker
              aria-label="过期时间（可选）"
              showTime
              allowClear
              value={expiry}
              format="YYYY-MM-DD HH:mm"
              placeholder="选择本地过期时间"
              style={{ width: '100%' }}
              onChange={(value) => setExpiry(value)}
            />
          </Form.Item>
          <Form.Item
            label="高级路由设置"
            help="绑定用户组只收窄授权与路由范围，不增加权限；绑定创建后不可修改，换组需新建 Key（并撤销旧 Key）。"
          >
            <Space orientation="vertical" size="small" style={{ width: '100%' }}>
              <Radio.Group
                aria-label="路由组选择"
                value={routeGroupId ?? ''}
                disabled={pending}
                style={{ display: 'flex', flexDirection: 'column', gap: 8 }}
                onChange={(event) => {
                  const value = String(event.target.value);
                  setRouteGroupId(value === '' ? null : value);
                }}
              >
                <Radio value="">跟随我的用户组规则</Radio>
                {(routeGroupsQuery.data?.items ?? []).map((group) => (
                  <Radio key={group.id} value={group.id}>
                    {routeGroupLabels.get(group.id) ?? group.name}
                  </Radio>
                ))}
              </Radio.Group>
              {routeGroupsQuery.isPending ? (
                <Typography.Text type="secondary">
                  正在加载可选用户组…
                </Typography.Text>
              ) : routeGroupsQuery.isError ? (
                <Alert
                  type="error"
                  showIcon
                  title="无法加载可选用户组"
                  description={getErrorMessage(routeGroupsQuery.error)}
                  action={
                    <Button
                      aria-label="重试"
                      size="small"
                      loading={routeGroupsQuery.isFetching}
                      onClick={() => void routeGroupsQuery.refetch()}
                    >
                      重试
                    </Button>
                  }
                />
              ) : routeGroupsQuery.data.items.length === 0 ? (
                <Typography.Text type="secondary">
                  当前没有可单独绑定的用户组，将跟随我的用户组规则。
                </Typography.Text>
              ) : null}
            </Space>
          </Form.Item>
        </Form>
        <Typography.Text type="secondary">
          完整秘密只在创建成功后显示一次，不会写入浏览器存储或出现在密钥列表中。
        </Typography.Text>
      </Space>
    </Modal>
  );
}

function OneTimeSecretModal({
  response,
  onConfirmed,
}: {
  response: CreateApiKeyResponse;
  onConfirmed: () => void;
}) {
  return (
    <Modal
      open
      title="访问密钥仅显示一次"
      closable={false}
      keyboard={false}
      mask={{ closable: false }}
      footer={
        <Button type="primary" onClick={onConfirmed}>
          我已保存
        </Button>
      }
    >
      <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
        <Alert
          type="warning"
          showIcon
          title="请立即复制并安全保存"
          description="点击“我已保存”后秘密将从此页面移除，之后无法再次查看。请确认已保存到受控的凭证存储，不要写入代码或 URL。"
        />
        <Typography.Text>密钥标签：{response.api_key.label}</Typography.Text>
        <Input
          aria-label="一次性访问密钥秘密"
          readOnly
          value={response.secret}
          onFocus={(event) => event.target.select()}
        />
        <CopyButton
          text={response.secret}
          label="复制秘密"
          successMessage="秘密已复制，请妥善保存"
        />
      </Space>
    </Modal>
  );
}

function RevokeApiKeyModal({
  apiKey,
  onDone,
  onCancel,
}: {
  apiKey: ApiKey;
  onDone: () => void;
  onCancel: () => void;
}) {
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);

  const revoke = async () => {
    if (pending) return;
    setPending(true);
    setError(null);
    try {
      await revokeApiKey(apiKey.id);
      onDone();
    } catch (caught) {
      setError(caught);
      setPending(false);
    }
  };

  return (
    <Modal
      open
      title="撤销访问密钥"
      destroyOnHidden
      keyboard={!pending}
      mask={{ closable: !pending }}
      closable={pending ? false : { 'aria-label': '关闭撤销访问密钥弹窗' }}
      onCancel={() => {
        if (!pending) onCancel();
      }}
      footer={
        <>
          <Button disabled={pending} onClick={onCancel}>
            取消
          </Button>
          <Button danger type="primary" loading={pending} onClick={() => void revoke()}>
            确认撤销
          </Button>
        </>
      }
    >
      <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
        {error ? (
          <WriteErrorAlert title="撤销访问密钥失败" error={error} />
        ) : null}
        <Typography.Text>
          确认撤销密钥 <Typography.Text strong>{apiKey.label}</Typography.Text>（
          {apiKey.prefix}）？撤销后使用该密钥的新请求将被拒绝。
        </Typography.Text>
      </Space>
    </Modal>
  );
}

function isExpired(apiKey: ApiKey) {
  return apiKey.expires_at != null && Date.parse(apiKey.expires_at) <= Date.now();
}

export function ApiKeysPage() {
  const queryClient = useQueryClient();
  const keysQuery = useApiKeysQuery();
  const policyQuery = useApiKeyPolicyQuery();
  const [createOpen, setCreateOpen] = useState(false);
  const [created, setCreated] = useState<CreateApiKeyResponse | null>(null);
  const [revoking, setRevoking] = useState<ApiKey | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  if (keysQuery.isPending) {
    return <Card loading title="访问密钥" />;
  }

  if (keysQuery.isError) {
    return (
      <ApiErrorState
        title="无法加载访问密钥"
        error={keysQuery.error}
        onRetry={() => void keysQuery.refetch()}
      />
    );
  }

  const refreshKeys = () =>
    queryClient.invalidateQueries({ queryKey: apiKeysQueryKey });
  const columns: TableProps<ApiKey>['columns'] = [
    { title: '标签', dataIndex: 'label', key: 'label' },
    {
      title: 'Prefix',
      dataIndex: 'prefix',
      key: 'prefix',
      render: (value: string) => <Typography.Text code>{value}</Typography.Text>,
    },
    {
      title: '关联组',
      key: 'route_group',
      render: (_: unknown, apiKey) =>
        apiKey.route_group_id ? (
          <Typography.Text>
            {apiKey.route_group_name || apiKey.route_group_id}
          </Typography.Text>
        ) : (
          <Typography.Text type="secondary">跟随用户组</Typography.Text>
        ),
    },
    {
      title: '创建时间',
      dataIndex: 'created_at',
      key: 'created_at',
      render: (value: string) => <DateTimeText value={value} />,
    },
    {
      title: '过期时间',
      dataIndex: 'expires_at',
      key: 'expires_at',
      render: (value: string | null | undefined) => <DateTimeText value={value} />,
    },
    {
      title: '最近使用',
      dataIndex: 'last_used_at',
      key: 'last_used_at',
      render: (value: string | null | undefined) => <DateTimeText value={value} />,
    },
    {
      title: '状态',
      key: 'status',
      render: (_: unknown, apiKey) => {
        if (apiKey.revoked_at) {
          return <Tag color="red">已撤销</Tag>;
        }
        if (isExpired(apiKey)) {
          return <Tag color="orange">已过期</Tag>;
        }
        if (
          apiKey.route_group_id &&
          apiKey.route_group_status === 'membership_revoked'
        ) {
          return (
            <Space orientation="vertical" size={4}>
              <Tag color="red">组关系失效</Tag>
              <Typography.Text type="secondary">
                不会自动回退，请新建或撤销该密钥
              </Typography.Text>
            </Space>
          );
        }
        if (
          apiKey.route_group_id &&
          apiKey.route_group_status === 'no_model_grants'
        ) {
          return <Tag color="orange">组暂无模型授权</Tag>;
        }
        return <Tag color="green">有效</Tag>;
      },
    },
    {
      title: '操作',
      key: 'actions',
      render: (_: unknown, apiKey) =>
        apiKey.revoked_at == null ? (
          <Button
            size="small"
            danger
            aria-label={`撤销密钥 ${apiKey.label}`}
            onClick={() => {
              setNotice(null);
              setRevoking(apiKey);
            }}
          >
            撤销
          </Button>
        ) : null,
    },
  ];

  return (
    <>
      <Card
        title="访问密钥"
        extra={
          <Button
            type="primary"
            disabled={policyQuery.data?.enabled !== true}
            onClick={() => {
              setNotice(null);
              setCreateOpen(true);
            }}
          >
            创建访问密钥
          </Button>
        }
      >
        <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
          {policyQuery.isError ? (
            <Alert
              type="error"
              showIcon
              title="无法确认访问密钥创建策略"
              description={getErrorMessage(policyQuery.error)}
              action={
                <Button size="small" onClick={() => void policyQuery.refetch()}>
                  重试
                </Button>
              }
            />
          ) : policyQuery.data?.enabled === false ? (
            <Alert
              type="info"
              showIcon
              title="自助创建访问密钥已关闭"
              description="当前有效策略不允许创建新密钥，请联系管理员开启租户或用户级自助 API Key 策略。现有密钥仍可查看和撤销；两侧策略都关闭后，已有密钥也无法调用。"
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
            列表只显示密钥元数据，不会显示完整秘密。撤销会立即影响后续认证，请确认无应用仍在使用该密钥。
          </Typography.Text>
          <Table<ApiKey>
            rowKey="id"
            columns={columns}
            dataSource={keysQuery.data.items}
            loading={keysQuery.isFetching}
            pagination={false}
            scroll={{ x: 1240 }}
            locale={{ emptyText: '暂无访问密钥' }}
          />
        </Space>
      </Card>
      {createOpen ? (
        <CreateApiKeyModal
          onCancel={() => setCreateOpen(false)}
          onCreated={(response) => {
            setCreateOpen(false);
            setCreated(response);
            void refreshKeys();
          }}
        />
      ) : null}
      {created ? (
        <OneTimeSecretModal
          response={created}
          onConfirmed={() => setCreated(null)}
        />
      ) : null}
      {revoking ? (
        <RevokeApiKeyModal
          apiKey={revoking}
          onCancel={() => setRevoking(null)}
          onDone={() => {
            setRevoking(null);
            setNotice('访问密钥已撤销，后端已确认。');
            void refreshKeys();
          }}
        />
      ) : null}
    </>
  );
}
