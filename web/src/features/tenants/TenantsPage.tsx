import { useState } from 'react';
import { Alert, Button, Card, Input, Select, Space, Table, Tag, Typography } from 'antd';
import type { TableProps } from 'antd';
import { Link } from 'react-router-dom';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { ForbiddenPage } from '../../shared/components/ForbiddenPage';
import { useSession } from '../auth/session-context';
import { useTenantsQuery } from './queries';
import type { TenantResponse, TenantStatus } from './types';
import { TenantFormModal } from './TenantFormModal';

const statusLabels: Record<TenantStatus, string> = {
  active: '正常',
  disabled: '已禁用',
};

const columns: TableProps<TenantResponse>['columns'] = [
  {
    title: '租户名称',
    dataIndex: 'name',
    key: 'name',
    render: (name: string, tenant) => (
      <Link to={`/admin/tenants/${encodeURIComponent(tenant.id)}`}>
        {name}
      </Link>
    ),
  },
  {
    title: 'Slug',
    dataIndex: 'slug',
    key: 'slug',
    render: (slug: string) => <Typography.Text code>{slug}</Typography.Text>,
  },
  {
    title: '状态',
    dataIndex: 'status',
    key: 'status',
    render: (status: TenantStatus) => (
      <Tag color={status === 'active' ? 'green' : 'red'}>
        {statusLabels[status]}
      </Tag>
    ),
  },
  {
    title: 'API Key 策略',
    dataIndex: 'api_keys_enabled',
    key: 'api_keys_enabled',
    render: (enabled: boolean) => (
      <Tag color={enabled ? 'green' : 'default'}>
        {enabled ? '已开启' : '已关闭'}
      </Tag>
    ),
  },
  {
    title: '用户（活跃/总数）',
    key: 'users',
    render: (_, tenant) =>
      `${tenant.counts.active_user_count} / ${tenant.counts.user_count}`,
  },
  {
    title: '创建时间',
    dataIndex: 'created_at',
    key: 'created_at',
    render: (value: string) => <DateTimeText value={value} />,
  },
  {
    title: '更新时间',
    dataIndex: 'updated_at',
    key: 'updated_at',
    render: (value: string) => <DateTimeText value={value} />,
  },
];

export function TenantsPage() {
  const { user } = useSession();
  if (!user.roles.includes('platform_admin')) {
    return (
      <ForbiddenPage description="租户管理仅向 platform_admin 开放；当前角色不会发起租户列表或创建请求。" />
    );
  }
  return <TenantsPageContent />;
}

function TenantsPageContent() {
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [search, setSearch] = useState('');
  const [query, setQuery] = useState('');
  const [status, setStatus] = useState<TenantStatus>();
  const [createOpen, setCreateOpen] = useState(false);
  const [createdNotice, setCreatedNotice] = useState<string | null>(null);

  const tenantsQuery = useTenantsQuery({
    page,
    page_size: pageSize,
    query: query || undefined,
    status,
  });
  const { data, isPending, isError, error, isFetching, refetch } = tenantsQuery;

  if (isPending) {
    return (
      <Card loading title="租户管理">
        <p>正在加载租户列表。</p>
      </Card>
    );
  }

  if (isError) {
    return (
      <ApiErrorState
        title="无法加载租户列表"
        error={error}
        onRetry={() => void refetch()}
      />
    );
  }

  return (
    <Space orientation="vertical" size="middle" className="full-width">
      {createdNotice ? (
        <Alert
          type="success"
          showIcon
          closable
          title={createdNotice}
          onClose={() => setCreatedNotice(null)}
        />
      ) : null}
      <Card
        title="租户管理"
        extra={
          <Space>
            <span className="table-total">共 {data.total} 个租户</span>
            <Button
              type="primary"
              onClick={() => {
                setCreatedNotice(null);
                setCreateOpen(true);
              }}
            >
              新建租户
            </Button>
          </Space>
        }
      >
        <Space className="list-filters" wrap>
          <Input.Search
            id="tenant-search-input"
            aria-label="搜索租户"
            placeholder="搜索租户名称或 Slug"
            maxLength={200}
            allowClear
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            onSearch={(value) => {
              setQuery(value.trim());
              setPage(1);
            }}
            className="tenant-search"
          />
          <Select<TenantStatus>
            id="tenant-status-filter"
            aria-label="按状态筛选"
            placeholder="全部状态"
            allowClear
            value={status}
            options={[
              { value: 'active', label: statusLabels.active },
              { value: 'disabled', label: statusLabels.disabled },
            ]}
            onChange={(value) => {
              setStatus(value);
              setPage(1);
            }}
            className="status-filter"
          />
        </Space>

        <Table<TenantResponse>
          rowKey="id"
          columns={columns}
          dataSource={data.items}
          loading={isFetching}
          scroll={{ x: 1100 }}
          locale={{
            emptyText:
              query || status ? '没有符合筛选条件的租户' : '暂无租户',
          }}
          pagination={{
            current: data.page,
            pageSize: data.page_size,
            total: data.total,
            showSizeChanger: true,
            showTotal: (total) => `共 ${total} 个租户`,
            onChange: (nextPage, nextPageSize) => {
              setPage(nextPageSize === pageSize ? nextPage : 1);
              setPageSize(nextPageSize);
            },
          }}
        />
      </Card>

      <TenantFormModal
        open={createOpen}
        mode="create"
        onClose={() => setCreateOpen(false)}
        onSaved={(saved) => {
          setCreatedNotice(`租户「${saved.name}」已由后端确认创建。`);
        }}
      />
    </Space>
  );
}
