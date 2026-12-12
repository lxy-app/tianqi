import { useState } from 'react';
import { Card, Input, Select, Space, Table, Tag } from 'antd';
import type { TableProps } from 'antd';
import { Link } from 'react-router-dom';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import type { Role } from '../auth/types';
import { useUsersQuery } from './queries';
import type { AdminUser, UserStatus } from './types';

const roleLabels: Record<Role, string> = {
  platform_admin: '平台管理员',
  auditor: '审计员',
  viewer: '观察者',
};

const columns: TableProps<AdminUser>['columns'] = [
  {
    title: '用户',
    key: 'user',
    render: (_, user) => (
      <div className="user-identity">
        <Link to={`/admin/users/${encodeURIComponent(user.id)}`}>
          {user.display_name || user.email}
        </Link>
        <span>{user.email}</span>
      </div>
    ),
  },
  { title: 'Subject', dataIndex: 'subject', key: 'subject', ellipsis: true },
  { title: '来源', dataIndex: 'source', key: 'source' },
  { title: '租户', dataIndex: 'tenant', key: 'tenant' },
  {
    title: '状态',
    dataIndex: 'status',
    key: 'status',
    render: (status: UserStatus) => (
      <Tag color={status === 'active' ? 'green' : 'red'}>
        {status === 'active' ? '正常' : '已禁用'}
      </Tag>
    ),
  },
  {
    title: '角色',
    dataIndex: 'roles',
    key: 'roles',
    render: (roles: Role[]) =>
      roles.length > 0
        ? roles.map((role) => <Tag key={role}>{roleLabels[role]}</Tag>)
        : '—',
  },
  {
    title: '会话数',
    dataIndex: 'session_count',
    key: 'session_count',
    width: 90,
  },
  {
    title: '最近登录',
    dataIndex: 'last_login_at',
    key: 'last_login_at',
    render: (value: string | null) => <DateTimeText value={value} />,
  },
];

export function UsersPage() {
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [search, setSearch] = useState('');
  const [query, setQuery] = useState('');
  const [status, setStatus] = useState<UserStatus>();
  const usersQuery = useUsersQuery({
    page,
    page_size: pageSize,
    query: query || undefined,
    status,
  });
  const { data, isPending, isError, error, isFetching, refetch } = usersQuery;

  if (isPending) {
    return (
      <Card loading title="用户管理">
        <p>正在加载用户列表。</p>
      </Card>
    );
  }

  if (isError) {
    return (
      <ApiErrorState
        title="无法加载用户列表"
        error={error}
        onRetry={() => void refetch()}
      />
    );
  }

  return (
    <Card
      title="用户管理"
      extra={
        <span className="table-total">共 {data.total} 个用户</span>
      }
    >
      <Space className="list-filters" wrap>
        <Input.Search
          aria-label="搜索用户"
          placeholder="搜索姓名、邮箱或 Subject"
          allowClear
          value={search}
          onChange={(event) => setSearch(event.target.value)}
          onSearch={(value) => {
            setQuery(value.trim());
            setPage(1);
          }}
          className="user-search"
        />
        <Select<UserStatus>
          aria-label="按状态筛选"
          placeholder="全部状态"
          allowClear
          value={status}
          options={[
            { value: 'active', label: '正常' },
            { value: 'disabled', label: '已禁用' },
          ]}
          onChange={(value) => {
            setStatus(value);
            setPage(1);
          }}
          className="status-filter"
        />
      </Space>

      <Table<AdminUser>
        rowKey="id"
        columns={columns}
        dataSource={data.items}
        loading={isFetching}
        scroll={{ x: 1100 }}
        locale={{
          emptyText:
            query || status ? '没有符合筛选条件的用户' : '暂无用户',
        }}
        pagination={{
          current: data.page,
          pageSize: data.page_size,
          total: data.total,
          showSizeChanger: true,
          showTotal: (total) => `共 ${total} 个用户`,
          onChange: (nextPage, nextPageSize) => {
            setPage(nextPageSize === pageSize ? nextPage : 1);
            setPageSize(nextPageSize);
          },
        }}
      />
    </Card>
  );
}
