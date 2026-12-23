import { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  Descriptions,
  Flex,
  Form,
  Input,
  Modal,
  Popconfirm,
  Select,
  Space,
  Spin,
  Switch,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { Link, useParams } from 'react-router-dom';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { ApiError, getErrorMessage } from '../../shared/api/errors';
import { formatAmount, parseSignedMicros } from '../../shared/money';
import type { Currency } from '../../shared/money';
import type { Role } from '../auth/types';
import { useSession } from '../auth/session-context';
import {
  apiKeyPolicyRule,
  isApiKeyAccessEnabled,
} from '../governance/policy';
import { useUserTenantApiKeyPolicyQuery } from '../governance/queries';
import {
  adjustUserQuota,
  setUserApiKeyPolicy,
  updateUserRoles,
  updateUserStatus,
} from './api';
import {
  useUserApiKeyPolicyQuery,
  useUserQuotaQuery,
  useUserQuery,
  userApiKeyPolicyQueryKey,
  userDetailQueryKey,
  userListQueryKey,
  userQuotaQueryKey,
} from './queries';
import { UserUsageSection } from './UserUsageSection';
import type {
  AdminQuota,
  AdminUser,
  AuditEvent,
  UserDetailResponse,
} from './types';

const roleLabels: Record<Role, string> = {
  platform_admin: '平台管理员',
  auditor: '审计员',
  viewer: '观察者',
};

const auditColumns: TableProps<AuditEvent>['columns'] = [
  { title: '事件', dataIndex: 'event_type', key: 'event_type' },
  { title: '操作者', dataIndex: 'actor_user_id', key: 'actor_user_id' },
  { title: '结果', dataIndex: 'result', key: 'result' },
  {
    title: '请求 ID',
    dataIndex: 'request_id',
    key: 'request_id',
    ellipsis: true,
  },
  {
    title: '发生时间',
    dataIndex: 'occurred_at',
    key: 'occurred_at',
    render: (value: string) => <DateTimeText value={value} />,
  },
];

interface QuotaOperation {
  currency: Currency;
  deltaMicros: number;
  operationId: string;
}

function isUnknownQuotaOutcome(error: unknown) {
  return !(error instanceof ApiError) || error.status === 503;
}

function UserAccessQuotaSection({
  userId,
  canWrite,
}: {
  userId: string;
  canWrite: boolean;
}) {
  const queryClient = useQueryClient();
  const tenantPolicy = useUserTenantApiKeyPolicyQuery(userId);
  const userPolicy = useUserApiKeyPolicyQuery(userId);
  const quota = useUserQuotaQuery(userId);
  const [quotaModalOpen, setQuotaModalOpen] = useState(false);
  const [currency, setCurrency] = useState<Currency>('CNY');
  const [amount, setAmount] = useState('');
  const [deltaError, setDeltaError] = useState<string | null>(null);
  const [operation, setOperation] = useState<QuotaOperation | null>(null);

  const policyMutation = useMutation({
    mutationFn: (enabled: boolean) => setUserApiKeyPolicy(userId, enabled),
    retry: false,
    onSuccess: (policy) => {
      queryClient.setQueryData(userApiKeyPolicyQueryKey(userId), policy);
    },
  });

  const quotaMutation = useMutation({
    mutationFn: (nextOperation: QuotaOperation) =>
      adjustUserQuota(userId, {
        currency: nextOperation.currency,
        delta_micros: nextOperation.deltaMicros,
        operation_id: nextOperation.operationId,
      }),
    retry: false,
    onSuccess: (nextQuota) => {
      queryClient.setQueryData<AdminQuota>(userQuotaQueryKey(userId), nextQuota);
      setQuotaModalOpen(false);
      setOperation(null);
      setAmount('');
      setDeltaError(null);
      void queryClient.invalidateQueries({
        queryKey: userDetailQueryKey(userId),
      });
    },
  });

  const openQuotaModal = () => {
    policyMutation.reset();
    setQuotaModalOpen(true);
  };

  const submitQuotaAdjustment = () => {
    if (quotaMutation.isPending) return;
    const deltaMicros = parseSignedMicros(amount);
    if (deltaMicros === null) {
      setDeltaError('请输入最多 6 位小数的金额，正数增加，负数扣减。');
      return;
    }
    if (deltaMicros === 0) {
      setDeltaError('调额不能为 0；正数增加，负数扣减。');
      return;
    }
    if (
      operation &&
      (operation.currency !== currency || operation.deltaMicros !== deltaMicros) &&
      isUnknownQuotaOutcome(quotaMutation.error)
    ) {
      setDeltaError(
        '上一次调额结果未知，请保持原币种和金额重试；只有完成对账并明确确认新调额后才能更换操作 ID。',
      );
      return;
    }
    setDeltaError(null);
    const nextOperation =
      operation &&
      operation.currency === currency &&
      operation.deltaMicros === deltaMicros
        ? operation
        : { currency, deltaMicros, operationId: globalThis.crypto.randomUUID() };
    setOperation(nextOperation);
    quotaMutation.mutate(nextOperation);
  };

  const quotaError = quotaMutation.error;
  const unknownQuotaOutcome = quotaError && isUnknownQuotaOutcome(quotaError);
  const quotaConflict =
    quotaError instanceof ApiError && quotaError.status === 409;

  return (
    <>
      <Card
        title="调用访问与额度"
        extra={
          <Space>
            <Button
              size="small"
              loading={quota.isFetching && !quota.isPending}
              onClick={() => void quota.refetch()}
            >
              刷新额度
            </Button>
            {canWrite ? (
              <Button type="primary" size="small" onClick={openQuotaModal}>
                调整额度
              </Button>
            ) : null}
          </Space>
        }
      >
        <Space orientation="vertical" size="middle" className="full-width">
          <Alert type="info" showIcon title={apiKeyPolicyRule} />
          {!canWrite ? (
            <Alert
              type="info"
              showIcon
              title="当前为只读模式"
              description="只有 platform_admin 可以修改用户策略或调整额度；后端仍是最终授权边界。"
            />
          ) : null}

          <section aria-label="API Key 调用访问">
            <Typography.Title level={5}>API Key 调用访问</Typography.Title>
            {userPolicy.isError ? (
              <ApiErrorState
                title="无法加载用户 API Key 策略"
                error={userPolicy.error}
                onRetry={() => void userPolicy.refetch()}
              />
            ) : null}
            {tenantPolicy.isError ? (
              <ApiErrorState
                title="无法加载租户 API Key 策略"
                error={tenantPolicy.error}
                onRetry={() => void tenantPolicy.refetch()}
              />
            ) : null}
            {userPolicy.isPending || tenantPolicy.isPending ? (
              <Spin aria-label="正在加载 API Key 策略" />
            ) : null}
            {policyMutation.error ? (
              <Alert
                type="error"
                showIcon
                title="用户 API Key 策略更新失败"
                description={getErrorMessage(policyMutation.error)}
              />
            ) : null}
            {policyMutation.isSuccess ? (
              <Alert
                type="success"
                showIcon
                title="用户 API Key 策略已由后端确认更新"
              />
            ) : null}
            {userPolicy.data && tenantPolicy.data ? (
              <Descriptions
                column={1}
                items={[
                  {
                    key: 'tenant',
                    label: '租户原始开关',
                    children: (
                      <Tag color={tenantPolicy.data.enabled ? 'green' : 'default'}>
                        {tenantPolicy.data.enabled ? '开启' : '关闭'}
                      </Tag>
                    ),
                  },
                  {
                    key: 'user',
                    label: '用户原始开关',
                    children: canWrite ? (
                      <Switch
                        aria-label="用户 API Key 策略"
                        checked={userPolicy.data.enabled}
                        loading={policyMutation.isPending}
                        checkedChildren="开启"
                        unCheckedChildren="关闭"
                        onChange={(enabled) => {
                          policyMutation.reset();
                          policyMutation.mutate(enabled);
                        }}
                      />
                    ) : (
                      <Tag color={userPolicy.data.enabled ? 'green' : 'default'}>
                        {userPolicy.data.enabled ? '开启' : '关闭'}
                      </Tag>
                    ),
                  },
                  {
                    key: 'effective',
                    label: '有效状态（租户 OR 用户）',
                    children: (
                      <Tag
                        color={
                          isApiKeyAccessEnabled(
                            tenantPolicy.data,
                            userPolicy.data,
                          )
                            ? 'green'
                            : 'red'
                        }
                      >
                        {isApiKeyAccessEnabled(
                          tenantPolicy.data,
                          userPolicy.data,
                        )
                          ? '允许创建与调用'
                          : '禁止创建与调用'}
                      </Tag>
                    ),
                  },
                ]}
              />
            ) : null}
          </section>

          <section aria-label="货币余额">
            <Typography.Title level={5}>货币余额</Typography.Title>
            {quotaMutation.isSuccess ? (
              <Alert
                type="success"
                showIcon
                title="额度已由后端确认调整，余额已更新"
              />
            ) : null}
            {quota.isPending ? (
              <Spin aria-label="正在加载货币余额" />
            ) : quota.isError ? (
              <ApiErrorState
                title="无法加载货币余额"
                error={quota.error}
                onRetry={() => void quota.refetch()}
              />
            ) : (
              <Space orientation="vertical" size="small" className="full-width">
                {quota.data.accounts.map((account) => (
                  <Descriptions
                    key={account.currency}
                    size="small"
                    title={account.currency}
                    column={{ xs: 1, sm: 3 }}
                    items={[
                      {
                        key: 'balance',
                        label: '累计余额',
                        children: formatAmount(
                          account.balance_micros,
                          account.currency,
                        ),
                      },
                      {
                        key: 'reserved',
                        label: '已预留',
                        children: formatAmount(
                          account.reserved_micros,
                          account.currency,
                        ),
                      },
                      {
                        key: 'available',
                        label: '当前可用',
                        children: formatAmount(
                          account.available_micros,
                          account.currency,
                        ),
                      },
                    ]}
                  />
                ))}
              </Space>
            )}
          </section>
        </Space>
      </Card>

      {canWrite ? (
        <Modal
          open={quotaModalOpen}
          title="调整用户余额"
          okText="提交调额"
          cancelText="取消"
          confirmLoading={quotaMutation.isPending}
          closable={!quotaMutation.isPending}
          mask={{ closable: !quotaMutation.isPending }}
          cancelButtonProps={{ disabled: quotaMutation.isPending }}
          onCancel={() => {
            if (!quotaMutation.isPending) setQuotaModalOpen(false);
          }}
          onOk={submitQuotaAdjustment}
        >
          <Space orientation="vertical" size="middle" className="full-width">
            {quotaError ? (
              <Alert
                type={unknownQuotaOutcome ? 'warning' : 'error'}
                showIcon
                title={
                  unknownQuotaOutcome
                    ? '调额结果未知'
                    : quotaConflict
                      ? '调额操作冲突'
                      : '调额失败'
                }
                description={
                  <Space orientation="vertical" size={4}>
                    <span>{getErrorMessage(quotaError)}</span>
                    {unknownQuotaOutcome ? (
                      <>
                        <span>
                          网络失败或 503 时服务端可能已提交。请先刷新余额并核对最近审计；系统不会自动重试。
                        </span>
                        <Button
                          size="small"
                          onClick={() => {
                            void quota.refetch();
                            void queryClient.invalidateQueries({
                              queryKey: userDetailQueryKey(userId),
                            });
                          }}
                        >
                          刷新余额与审计
                        </Button>
                        {operation ? (
                          <Popconfirm
                            title="确认这是新的调额操作"
                            description="仅在已核对上次调额结果后确认；系统会为下一次提交生成新的 operation_id。"
                            okText="已完成对账，确认新调额"
                            cancelText="取消"
                            onConfirm={() => {
                              setOperation(null);
                              quotaMutation.reset();
                              setAmount('');
                              setDeltaError(null);
                            }}
                          >
                            <Button danger size="small">
                              已完成对账，发起新调额
                            </Button>
                          </Popconfirm>
                        ) : null}
                      </>
                    ) : null}
                    {quotaConflict ? (
                      <span>
                        请核对 operation_id 对应的既有操作；不要修改原操作后重放。修改币种或金额会创建新操作，请先确认本次业务意图。
                      </span>
                    ) : null}
                  </Space>
                }
              />
            ) : null}
            <Form layout="vertical">
              <Form.Item label="调额币种" required>
                <Select<Currency>
                  id="quota-adjustment-currency"
                  aria-label="调额币种"
                  value={currency}
                  options={[
                    { value: 'CNY', label: '人民币（CNY）' },
                    { value: 'USD', label: '美元（USD）' },
                  ]}
                  onChange={(value) => setCurrency(value)}
                />
              </Form.Item>
              <Form.Item
                label="调额金额"
                required
                validateStatus={deltaError ? 'error' : undefined}
                help={
                  deltaError ??
                  '以主单位输入，最多 6 位小数；正数增加余额，负数扣减余额。'
                }
              >
                <Input
                  aria-label="调额金额"
                  value={amount}
                  inputMode="decimal"
                  onChange={(event) => setAmount(event.target.value)}
                />
              </Form.Item>
            </Form>
            {operation ? (
              <Typography.Text type="secondary">
                本次操作 ID：{operation.operationId}。相同操作与失败重试保持此 ID。
              </Typography.Text>
            ) : null}
          </Space>
        </Modal>
      ) : null}
    </>
  );
}

export function UserDetailPage() {
  const { userId = '' } = useParams();
  const { user: sessionUser } = useSession();
  const canWrite = sessionUser.roles.includes('platform_admin');
  const queryClient = useQueryClient();
  const { data, isPending, isError, error, refetch } = useUserQuery(userId);
  const [roleDraft, setRoleDraft] = useState<{
    user: AdminUser;
    roles: Role[];
  } | null>(null);

  const applyReturnedUser = (user: AdminUser) => {
    queryClient.setQueryData<UserDetailResponse | undefined>(
      userDetailQueryKey(userId),
      (current) => (current ? { ...current, user } : current),
    );
    void queryClient.invalidateQueries({ queryKey: userListQueryKey });
  };

  const statusMutation = useMutation({
    mutationFn: (status: AdminUser['status']) =>
      updateUserStatus(userId, status),
    onSuccess: ({ user }) => applyReturnedUser(user),
  });
  const rolesMutation = useMutation({
    mutationFn: (nextRoles: Role[]) => updateUserRoles(userId, nextRoles),
    onSuccess: ({ user }) => applyReturnedUser(user),
  });

  if (isPending) {
    return <Card loading title="用户详情" />;
  }

  if (isError) {
    return (
      <ApiErrorState
        title="无法加载用户详情"
        error={error}
        onRetry={() => void refetch()}
      />
    );
  }

  const { user, audit_events: auditEvents } = data;
  const roles = roleDraft?.user === user ? roleDraft.roles : user.roles;
  const nextStatus = user.status === 'active' ? 'disabled' : 'active';
  const mutationError = statusMutation.error ?? rolesMutation.error;

  return (
    <div className="detail-page">
      <Space orientation="vertical" size="middle" className="full-width">
        <Link to="/admin/users">← 返回用户列表</Link>

        {mutationError ? (
          <Alert
            type="error"
            showIcon
            title={statusMutation.error ? '用户状态更新失败' : '角色更新失败'}
            description={getErrorMessage(mutationError)}
          />
        ) : null}
        {statusMutation.isSuccess ? (
          <Alert type="success" showIcon title="用户状态已由后端确认更新" />
        ) : null}
        {rolesMutation.isSuccess ? (
          <Alert type="success" showIcon title="用户角色已由后端确认更新" />
        ) : null}

        <Card
          title={user.display_name || user.email}
          extra={
            <Tag color={user.status === 'active' ? 'green' : 'red'}>
              {user.status === 'active' ? '正常' : '已禁用'}
            </Tag>
          }
        >
          <Descriptions
            column={{ xs: 1, md: 2 }}
            items={[
              { key: 'id', label: '用户 ID', children: user.id },
              { key: 'email', label: '邮箱', children: user.email },
              { key: 'subject', label: 'Subject', children: user.subject },
              { key: 'source', label: '来源', children: user.source },
              { key: 'tenant', label: '租户', children: user.tenant },
              {
                key: 'groups',
                label: '用户组',
                children: user.groups.length > 0 ? user.groups.join('、') : '—',
              },
              {
                key: 'sessions',
                label: '活跃会话数',
                children: user.session_count,
              },
              {
                key: 'login',
                label: '最近登录',
                children: <DateTimeText value={user.last_login_at} />,
              },
            ]}
          />

          <div className="user-actions">
            <Typography.Title level={5}>账号与权限</Typography.Title>
            {canWrite ? (
              <>
                <Space wrap>
                  <Button
                    danger={user.status === 'active'}
                    loading={statusMutation.isPending}
                    disabled={rolesMutation.isPending}
                    onClick={() => {
                      rolesMutation.reset();
                      statusMutation.mutate(nextStatus);
                    }}
                  >
                    {user.status === 'active' ? '禁用用户' : '启用用户'}
                  </Button>
                </Space>
                <div className="role-editor">
                  <label htmlFor="user-roles">角色</label>
                  <Select<Role[]>
                    id="user-roles"
                    mode="multiple"
                    aria-label="编辑角色"
                    value={roles}
                    options={Object.entries(roleLabels).map(
                      ([value, label]) => ({
                        value: value as Role,
                        label,
                      }),
                    )}
                    onChange={(value) => {
                      statusMutation.reset();
                      rolesMutation.reset();
                      setRoleDraft({ user, roles: value });
                    }}
                    className="role-select"
                  />
                  <Button
                    type="primary"
                    loading={rolesMutation.isPending}
                    disabled={statusMutation.isPending}
                    onClick={() => {
                      statusMutation.reset();
                      rolesMutation.mutate(roles);
                    }}
                  >
                    保存角色
                  </Button>
                </div>
              </>
            ) : (
              <Flex gap="small" align="center" wrap>
                <Typography.Text>角色</Typography.Text>
                {user.roles.length > 0
                  ? user.roles.map((role) => (
                      <Tag key={role}>{roleLabels[role]}</Tag>
                    ))
                  : '无管理角色'}
                <Tag>只读</Tag>
              </Flex>
            )}
          </div>
        </Card>

        <UserAccessQuotaSection userId={userId} canWrite={canWrite} />

        <UserUsageSection
          userId={userId}
          canView={sessionUser.roles.some((role) => role === 'platform_admin' || role === 'auditor')}
        />

        <Card title="最近审计事件">
          <Table<AuditEvent>
            rowKey="id"
            columns={auditColumns}
            dataSource={auditEvents}
            locale={{ emptyText: '暂无审计事件' }}
            pagination={false}
            scroll={{ x: 900 }}
            expandable={{
              expandedRowRender: (event) => (
                <pre className="audit-details">
                  {event.details == null
                    ? '无附加详情'
                    : JSON.stringify(event.details, null, 2)}
                </pre>
              ),
              rowExpandable: (event) => event.details != null,
            }}
          />
        </Card>
      </Space>
    </div>
  );
}
