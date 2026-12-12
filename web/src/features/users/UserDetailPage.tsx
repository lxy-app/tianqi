import { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  Descriptions,
  Select,
  Space,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { Link, useParams } from 'react-router-dom';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { getErrorMessage } from '../../shared/api/errors';
import type { Role } from '../auth/types';
import { updateUserRoles, updateUserStatus } from './api';
import {
  useUserQuery,
  userDetailQueryKey,
  userListQueryKey,
} from './queries';
import type { AdminUser, AuditEvent, UserDetailResponse } from './types';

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

export function UserDetailPage() {
  const { userId = '' } = useParams();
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
                options={Object.entries(roleLabels).map(([value, label]) => ({
                  value: value as Role,
                  label,
                }))}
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
          </div>
        </Card>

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
