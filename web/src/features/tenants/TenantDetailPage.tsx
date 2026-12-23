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
  Space,
  Spin,
  Table,
  Tag,
} from 'antd';
import type { TableProps } from 'antd';
import { Link, useParams } from 'react-router-dom';
import { ApiError, getErrorMessage } from '../../shared/api/errors';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { ForbiddenPage } from '../../shared/components/ForbiddenPage';
import { useSession } from '../auth/session-context';
import {
  createIdentityBinding,
  deleteIdentityBinding,
  isUnknownOutcomeError,
  setTenantStatus,
} from './api';
import {
  buildCreateIdentityBindingRequest,
  identityIssuerError,
  identitySubjectError,
} from './form';
import {
  applyTenantToCaches,
  tenantIdentityBindingsQueryKey,
  useIdentityBindingsQuery,
  useTenantQuery,
} from './queries';
import type {
  CreateIdentityBindingRequest,
  IdentityBindingResponse,
  TenantStatus,
} from './types';

import { TenantApiKeyPolicyCard } from './TenantApiKeyPolicyCard';
import { TenantFormModal } from './TenantFormModal';

const statusLabels: Record<TenantStatus, string> = {
  active: '正常',
  disabled: '已禁用',
};

const bindingColumns = (
  onDelete: (bindingId: string) => void,
  deletingId: string | undefined,
): TableProps<IdentityBindingResponse>['columns'] => [
  { title: 'Issuer', dataIndex: 'issuer', key: 'issuer', ellipsis: true },
  {
    title: 'Subject',
    dataIndex: 'subject',
    key: 'subject',
    ellipsis: true,
  },
  {
    title: '绑定时间',
    dataIndex: 'created_at',
    key: 'created_at',
    render: (value: string) => <DateTimeText value={value} />,
  },
  {
    title: '操作',
    key: 'actions',
    width: 100,
    render: (_, binding) => (
      <Popconfirm
        title="确认删除该身份绑定？"
        description="仅解除绑定关系，不影响已存在用户。"
        okText="确认删除"
        cancelText="取消"
        onConfirm={() => onDelete(binding.id)}
      >
        <Button
          type="link"
          size="small"
          danger
          aria-label={`删除绑定 ${binding.subject}`}
          loading={deletingId === binding.id}
        >
          删除
        </Button>
      </Popconfirm>
    ),
  },
];

export function TenantDetailPage() {
  const { user } = useSession();
  if (!user.roles.includes('platform_admin')) {
    return (
      <ForbiddenPage description="租户管理仅向 platform_admin 开放；当前角色不会发起租户详情、策略或身份绑定请求。" />
    );
  }
  return <TenantDetailContent />;
}

function TenantDetailContent() {
  const { tenantId = '' } = useParams();
  const queryClient = useQueryClient();
  const detailQuery = useTenantQuery(tenantId);
  const [editOpen, setEditOpen] = useState(false);
  const [confirmTarget, setConfirmTarget] = useState<TenantStatus | null>(
    null,
  );
  const [notice, setNotice] = useState<string | null>(null);

  const statusMutation = useMutation({
    mutationFn: (status: TenantStatus) =>
      setTenantStatus(tenantId, status),
    retry: false,
    onSuccess: ({ tenant: saved }) => {
      applyTenantToCaches(queryClient, saved);
      setConfirmTarget(null);
      setNotice(
        saved.status === 'disabled'
          ? '租户已禁用，新会话和调用已被阻断；历史数据已保留。'
          : '租户已启用。',
      );
    },
  });

  if (detailQuery.isPending) {
    return <Card loading title="租户详情" />;
  }

  if (detailQuery.isError) {
    return (
      <ApiErrorState
        title="无法加载租户详情"
        error={detailQuery.error}
        onRetry={() => void detailQuery.refetch()}
      />
    );
  }

  const tenant = detailQuery.data;
  const modalTargetStatus =
    confirmTarget ?? (tenant.status === 'active' ? 'disabled' : 'active');
  const isDisabling = modalTargetStatus === 'disabled';
  const statusError = statusMutation.error;
  const statusUnknownOutcome =
    statusError != null && isUnknownOutcomeError(statusError);
  const lastAdminConflict =
    statusError instanceof ApiError &&
    statusError.status === 409 &&
    statusError.code === 'last_platform_admin';

  return (
    <div className="detail-page">
      <Space orientation="vertical" size="middle" className="full-width">
        <Link to="/admin/tenants">← 返回租户列表</Link>

        {notice ? (
          <Alert
            type="success"
            showIcon
            closable
            title={notice}
            onClose={() => setNotice(null)}
          />
        ) : null}

        <Card
          title={tenant.name}
          extra={
            <Space wrap>
              <Tag color={tenant.status === 'active' ? 'green' : 'red'}>
                {statusLabels[tenant.status]}
              </Tag>
              <Button
                onClick={() => {
                  statusMutation.reset();
                  setNotice(null);
                  setEditOpen(true);
                }}
              >
                编辑租户
              </Button>
              <Button
                danger={tenant.status === 'active'}
                disabled={statusMutation.isPending}
                onClick={() => {
                  statusMutation.reset();
                  setNotice(null);
                  setConfirmTarget(
                    tenant.status === 'active' ? 'disabled' : 'active',
                  );
                }}
              >
                {tenant.status === 'active' ? '禁用租户' : '启用租户'}
              </Button>
            </Space>
          }
        >
          <Space orientation="vertical" size="middle" className="full-width">
            <Descriptions
              title="基础信息"
              column={{ xs: 1, md: 2 }}
              items={[
                { key: 'id', label: '租户 ID', children: tenant.id },
                { key: 'slug', label: 'Slug', children: tenant.slug },
                {
                  key: 'name',
                  label: '租户名称',
                  children: tenant.name,
                },
                {
                  key: 'status',
                  label: '状态',
                  children: (
                    <Tag
                      color={tenant.status === 'active' ? 'green' : 'red'}
                    >
                      {statusLabels[tenant.status]}
                    </Tag>
                  ),
                },
                {
                  key: 'description',
                  label: '描述',
                  children: tenant.description || '—',
                },
                {
                  key: 'apiKeys',
                  label: 'API Key 开关',
                  children: tenant.api_keys_enabled ? '开启' : '关闭',
                },
                {
                  key: 'created_at',
                  label: '创建时间',
                  children: <DateTimeText value={tenant.created_at} />,
                },
                {
                  key: 'updated_at',
                  label: '更新时间',
                  children: <DateTimeText value={tenant.updated_at} />,
                },
                {
                  key: 'disabled_at',
                  label: '禁用时间',
                  children: <DateTimeText value={tenant.disabled_at} />,
                },
              ]}
            />
          </Space>
        </Card>

        <Card title="租户统计">
          <Descriptions
            column={{ xs: 2, sm: 3, md: 5 }}
            items={[
              {
                key: 'user_count',
                label: '用户总数',
                children: tenant.counts.user_count,
              },
              {
                key: 'active_user_count',
                label: '活跃用户',
                children: tenant.counts.active_user_count,
              },
              {
                key: 'model_count',
                label: '模型数',
                children: tenant.counts.model_count,
              },
              {
                key: 'channel_count',
                label: '渠道数',
                children: tenant.counts.channel_count,
              },
              {
                key: 'mcp_service_count',
                label: 'MCP 服务数',
                children: tenant.counts.mcp_service_count,
              },
            ]}
          />
        </Card>

        <TenantApiKeyPolicyCard tenant={tenant} />

        <IdentityBindingsCard
          key={tenant.id}
          tenantId={tenant.id}
          tenantStatus={tenant.status}
        />

        <TenantFormModal
          open={editOpen}
          mode="edit"
          tenant={tenant}
          onClose={() => setEditOpen(false)}
          onSaved={() => {
            setNotice('租户信息已由后端确认更新。');
          }}
        />

        {confirmTarget !== null ? (
          <Modal
              open
              title={isDisabling ? '确认禁用租户' : '确认启用租户'}
            okText={isDisabling ? '确认禁用' : '确认启用'}
            cancelText="取消"
            confirmLoading={statusMutation.isPending}
            closable={!statusMutation.isPending}
            mask={{ closable: !statusMutation.isPending }}
            cancelButtonProps={{ disabled: statusMutation.isPending }}
            okButtonProps={{ danger: isDisabling, disabled: statusMutation.isPending }}
            onCancel={() => {
              if (!statusMutation.isPending) {
                statusMutation.reset();
                setConfirmTarget(null);
              }
            }}
            onOk={() => {
              if (!statusMutation.isPending) {
                statusMutation.mutate(modalTargetStatus);
              }
            }}
          >
            <Space orientation="vertical" size="middle" className="full-width">
              {statusError ? (
                <Alert
                  type={statusUnknownOutcome ? 'warning' : 'error'}
                  showIcon
                  title={
                    statusUnknownOutcome
                      ? '状态变更结果未知，请先刷新核对'
                      : '租户状态更新失败'
                  }
                  description={
                    <Space orientation="vertical" size={4}>
                      <span>{getErrorMessage(statusError)}</span>
                      {statusUnknownOutcome ? (
                        <>
                          <span>
                            网络失败或 503 时服务端可能已完成操作，系统不会自动重试。请先刷新详情核对当前状态。
                          </span>
                          <div>
                            <Button
                              size="small"
                              onClick={() => void detailQuery.refetch()}
                            >
                              刷新详情核对
                            </Button>
                          </div>
                        </>
                      ) : null}
                      {lastAdminConflict ? (
                        <span>
                          目标租户中存在活跃的 platform_admin，且其他活跃租户中已无可用平台管理员，为保护管理访问后端拒绝禁用；请先确认其他活跃租户有可用平台管理员。
                        </span>
                      ) : null}
                    </Space>
                  }
                />
              ) : null}
              {isDisabling ? (
                <Alert
                  type="warning"
                  showIcon
                  title="禁用影响"
                  description="禁用后，该租户的新会话和调用将被阻断（包括该租户用户与 API Key 的数据面请求）；历史会话记录、用量流水、已有用户和配置数据都会保留，不会被删除。"
                />
              ) : (
                <Alert
                  type="info"
                  showIcon
                  title="启用说明"
                  description="启用后，该租户恢复新会话与调用资格；具体访问仍需满足用户状态、API Key 策略、模型授权与配额规则。"
                />
              )}
                <span>
                  目标租户：{tenant.name}（{tenant.slug}）
                </span>
              </Space>
          </Modal>
        ) : null}
      </Space>
    </div>
  );
}

function IdentityBindingsCard({
  tenantId,
  tenantStatus,
}: {
  tenantId: string;
  tenantStatus: TenantStatus;
}) {
  const queryClient = useQueryClient();
  const bindingsQuery = useIdentityBindingsQuery(tenantId);
  const [issuer, setIssuer] = useState('');
  const [subject, setSubject] = useState('');
  const [submitted, setSubmitted] = useState(false);

  const addMutation = useMutation({
    mutationFn: (body: CreateIdentityBindingRequest) =>
      createIdentityBinding(tenantId, body),
    retry: false,
    onSuccess: () => {
      setIssuer('');
      setSubject('');
      setSubmitted(false);
      void queryClient.invalidateQueries({
        queryKey: tenantIdentityBindingsQueryKey(tenantId),
      });
    },
  });

  const deleteMutation = useMutation({
    mutationFn: (bindingId: string) =>
      deleteIdentityBinding(tenantId, bindingId),
    retry: false,
    onSuccess: () => {
      void queryClient.invalidateQueries({
        queryKey: tenantIdentityBindingsQueryKey(tenantId),
      });
    },
  });

  const issuerError = identityIssuerError(issuer);
  const subjectError = identitySubjectError(subject);

  const submitAdd = () => {
    if (addMutation.isPending) return;
    setSubmitted(true);
    if (issuerError || subjectError) return;
    addMutation.mutate(
      buildCreateIdentityBindingRequest({ issuer, subject }),
    );
  };

  const refreshBindings = () => {
    void bindingsQuery.refetch();
  };

  const addError = addMutation.error;
  const addUnknownOutcome =
    addError != null && isUnknownOutcomeError(addError);
  const addConflict =
    addError instanceof ApiError && addError.status === 409;

  const deleteError = deleteMutation.error;
  const deleteUnknownOutcome =
    deleteError != null && isUnknownOutcomeError(deleteError);

  return (
    <Card title="身份绑定">
      <Space orientation="vertical" size="middle" className="full-width">
        <Alert
          type="info"
          showIcon
          title="身份绑定不影响已存在用户"
          description="身份绑定将外部签发方（issuer）与主体（subject）预绑定到本租户，用于后续登录时的租户归属解析。添加或删除绑定不会修改、禁用或删除已存在的用户，也不会改变其历史数据；若该身份已属于其他租户的用户或目标租户已禁用，后端会拒绝添加。"
        />
        {tenantStatus === 'disabled' ? (
          <Alert
            type="warning"
            showIcon
            title="目标租户当前已禁用"
            description="禁用状态的租户不接受新增身份绑定；如需添加新的预绑定，请先启用该租户。"
          />
        ) : null}

        <Form layout="vertical">
          <Space orientation="vertical" size="small" className="full-width">
            <Flex gap="middle" wrap>
              <Form.Item
                label="Issuer"
                required
                validateStatus={
                  submitted && issuerError ? 'error' : undefined
                }
                help={
                  submitted && issuerError
                    ? issuerError
                    : 'OIDC 签发方标识，最多 512 个字符。'
                }
                style={{ flex: 1, minWidth: 260 }}
              >
                <Input
                  aria-label="Issuer"
                  value={issuer}
                  placeholder="例如：https://dex.example.com"
                  autoComplete="off"
                  disabled={addMutation.isPending}
                  onChange={(event) => {
                    setIssuer(event.target.value);
                    if (addMutation.error || addMutation.isSuccess) {
                      addMutation.reset();
                    }
                  }}
                />
              </Form.Item>
              <Form.Item
                label="Subject"
                required
                validateStatus={
                  submitted && subjectError ? 'error' : undefined
                }
                help={
                  submitted && subjectError
                    ? subjectError
                    : 'OIDC subject（sub），最多 255 个字符。'
                }
                style={{ flex: 1, minWidth: 240 }}
              >
                <Input
                  aria-label="Subject"
                  value={subject}
                  placeholder="OIDC subject（sub）"
                  autoComplete="off"
                  disabled={addMutation.isPending}
                  onChange={(event) => {
                    setSubject(event.target.value);
                    if (addMutation.error || addMutation.isSuccess) {
                      addMutation.reset();
                    }
                  }}
                />
              </Form.Item>
            </Flex>
            <div>
              <Button
                type="primary"
                loading={addMutation.isPending}
                onClick={submitAdd}
              >
                添加身份绑定
              </Button>
            </div>
          </Space>
        </Form>

        {addError ? (
          <Alert
            type={addUnknownOutcome ? 'warning' : 'error'}
            showIcon
            title={
              addUnknownOutcome
                ? '添加绑定结果未知，请先刷新核对'
                : '添加身份绑定失败，输入已保留'
            }
            description={
              <Space orientation="vertical" size={4}>
                <span>{getErrorMessage(addError)}</span>
                {addUnknownOutcome ? (
                  <>
                    <span>
                      网络失败或 503 时绑定可能已创建；系统不会自动重试，请先刷新绑定列表核对。
                    </span>
                    <div>
                      <Button size="small" onClick={refreshBindings}>
                        刷新绑定列表核对
                      </Button>
                    </div>
                  </>
                ) : null}
                {addConflict ? (
                  <span>
                    该 (issuer, subject) 绑定已存在、该身份已属于其他租户的用户，或目标租户当前已禁用；系统不会通过绑定修改已存在用户的租户归属，请核对后重试。
                  </span>
                ) : null}
              </Space>
            }
          />
        ) : null}
        {addMutation.isSuccess ? (
          <Alert type="success" showIcon title="身份绑定已添加" />
        ) : null}
        {deleteError ? (
          <Alert
            type={deleteUnknownOutcome ? 'warning' : 'error'}
            showIcon
            title={
              deleteUnknownOutcome
                ? '删除绑定结果未知，请先刷新核对'
                : '删除身份绑定失败'
            }
            description={
              <Space orientation="vertical" size={4}>
                <span>{getErrorMessage(deleteError)}</span>
                {deleteUnknownOutcome ? (
                  <>
                    <span>
                      网络失败或 503 时删除可能已生效；系统不会自动重试，请先刷新绑定列表核对。
                    </span>
                    <div>
                      <Button size="small" onClick={refreshBindings}>
                        刷新绑定列表核对
                      </Button>
                    </div>
                  </>
                ) : null}
              </Space>
            }
          />
        ) : null}
        {deleteMutation.isSuccess ? (
          <Alert
            type="success"
            showIcon
            title="身份绑定已删除（不影响已存在用户）"
          />
        ) : null}

        {bindingsQuery.isPending ? (
          <Spin aria-label="正在加载身份绑定" />
        ) : bindingsQuery.isError ? (
          <ApiErrorState
            title="无法加载身份绑定"
            error={bindingsQuery.error}
            onRetry={() => void bindingsQuery.refetch()}
          />
        ) : (
          <Table<IdentityBindingResponse>
            rowKey="id"
            columns={bindingColumns(
              (bindingId) => {
                deleteMutation.reset();
                deleteMutation.mutate(bindingId);
              },
              deleteMutation.isPending
                ? deleteMutation.variables
                : undefined,
            )}
            dataSource={bindingsQuery.data.items}
            pagination={false}
            scroll={{ x: 720 }}
            locale={{ emptyText: '暂无身份绑定' }}
          />
        )}
      </Space>
    </Card>
  );
}
