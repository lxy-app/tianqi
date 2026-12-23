import {
  Alert,
  Button,
  Card,
  Input,
  Select,
  Space,
  Spin,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { useState } from 'react';
import { Link } from 'react-router-dom';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { useSession } from '../auth/session-context';
import { ForbiddenPage } from '../../shared/components/ForbiddenPage';
import {
  groupSourceText,
  isLocalGroup,
} from '../governance/groupLabels';
import { useGroupsQuery } from '../governance/queries';
import type { Group, GroupSource } from '../governance/types';
import { TenantScopeSelect } from '../tenant-scope/TenantScopeSelect';
import { useTenantScope } from '../tenant-scope/useTenantScope';
import {
  CreateGroupModal,
  DeleteGroupModal,
  RenameGroupModal,
} from './GroupModals';

export function GroupsPage() {
  const { user } = useSession();
  if (!user.roles.includes('platform_admin')) {
    return (
      <ForbiddenPage description="分组管理仅向 platform_admin 开放，当前角色不会发起分组、成员或用户目录管理请求。" />
    );
  }
  return <GroupsPageContent />;
}

function GroupsPageContent() {
  const scope = useTenantScope();
  return (
    <Space orientation="vertical" size="middle" className="full-width">
      <TenantScopeSelect />
      <GroupsScopeContent
        key={scope.scopeKey}
        tenantId={scope.tenantId}
      />
    </Space>
  );
}

function GroupsScopeContent({ tenantId }: { tenantId?: string }) {
  const groupsQuery = useGroupsQuery(true, tenantId);
  const [search, setSearch] = useState('');
  const [sourceFilter, setSourceFilter] = useState<GroupSource>();
  const [createOpen, setCreateOpen] = useState(false);
  const [renaming, setRenaming] = useState<Group | null>(null);
  const [deleting, setDeleting] = useState<Group | null>(null);
  const [createdGroup, setCreatedGroup] = useState<Group | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const detailHref = (groupId: string) =>
    tenantId
      ? `/admin/groups/${encodeURIComponent(groupId)}?tenant_id=${encodeURIComponent(tenantId)}`
      : `/admin/groups/${encodeURIComponent(groupId)}`;

  const columns: TableProps<Group>['columns'] = [
    {
      title: '名称',
      dataIndex: 'name',
      key: 'name',
      render: (name: string, group) => (
        <Space orientation="vertical" size={0}>
          <Link to={detailHref(group.id)}>{name}</Link>
          <Typography.Text type="secondary" style={{ fontSize: 12 }}>
            ID：{group.id}
          </Typography.Text>
        </Space>
      ),
    },
    {
      title: '来源',
      dataIndex: 'source',
      key: 'source',
      width: 130,
      render: (_value, group) => (
        <Tag color={isLocalGroup(group) ? 'blue' : 'default'}>
          {groupSourceText(group)}
        </Tag>
      ),
    },
    {
      title: '成员数',
      dataIndex: 'member_count',
      key: 'member_count',
      width: 100,
      render: (_value, group) => group.member_count ?? '—',
    },
    {
      title: '授权模型数',
      key: 'model_count',
      width: 110,
      render: (_, group) => group.model_ids.length,
    },
    {
      title: '更新时间',
      dataIndex: 'updated_at',
      key: 'updated_at',
      width: 220,
      render: (value: string | undefined) => <DateTimeText value={value} />,
    },
    {
      title: '操作',
      key: 'actions',
      width: 210,
      render: (_, group) => (
        <Space size="small" wrap>
          <Link to={detailHref(group.id)}>详情</Link>
          {isLocalGroup(group) ? (
            <>
              <Button
                size="small"
                onClick={() => {
                  setRenaming(group);
                }}
              >
                改名
              </Button>
              <Button
                size="small"
                danger
                onClick={() => {
                  setDeleting(group);
                }}
              >
                删除
              </Button>
            </>
          ) : null}
        </Space>
      ),
    },
  ];

  const items = groupsQuery.data?.items ?? [];
  const normalizedSearch = search.trim().toLowerCase();
  const filteredItems = items.filter((group) => {
    if (sourceFilter && group.source !== sourceFilter) return false;
    if (
      normalizedSearch &&
      !group.name.toLowerCase().includes(normalizedSearch) &&
      !group.id.toLowerCase().includes(normalizedSearch)
    ) {
      return false;
    }
    return true;
  });

  return (
    <Space orientation="vertical" size="middle" className="full-width">
      <Alert
        type="info"
        showIcon
        title="本地组与 IdP 组按来源隔离"
        description="本地组支持创建、改名、成员全量维护与空组删除；IdP 组名称和成员来自 OIDC 登录同步，标记“IdP 只读”且不提供写操作。同名本地组与 IdP 组按组 ID 区分。"
      />

      {createdGroup ? (
        <Alert
          type="success"
          showIcon
          closable
          title={`本地组「${createdGroup.name}」已创建`}
          description={`组 ID：${createdGroup.id}`}
          action={
            <Link to={detailHref(createdGroup.id)}>
              <Button size="small">进入分组详情</Button>
            </Link>
          }
          onClose={() => setCreatedGroup(null)}
        />
      ) : null}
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
        title="分组列表"
        extra={
          <Button type="primary" onClick={() => setCreateOpen(true)}>
            新建本地组
          </Button>
        }
      >
        <Space className="list-filters" wrap>
          <Input.Search
            aria-label="搜索分组"
            placeholder="按名称或组 ID 搜索"
            allowClear
            value={search}
            onChange={(event) => setSearch(event.target.value)}
            onSearch={(value) => setSearch(value.trim())}
          />
          <Select<GroupSource>
            aria-label="按来源筛选"
            placeholder="全部来源"
            allowClear
            value={sourceFilter}
            options={[
              { value: 'local', label: '本地组' },
              { value: 'idp', label: 'IdP 组' },
            ]}
            onChange={(value) => setSourceFilter(value)}
            style={{ minWidth: 160 }}
          />
          <Typography.Text type="secondary">
            共 {items.length} 个分组
          </Typography.Text>
        </Space>

        {groupsQuery.isPending ? (
          <div role="status">
            <Space size={8}>
              <Spin size="small" />
              <Typography.Text type="secondary">
                正在加载分组列表…
              </Typography.Text>
            </Space>
          </div>
        ) : groupsQuery.isError ? (
          <ApiErrorState
            title="无法加载分组列表"
            error={groupsQuery.error}
            onRetry={() => void groupsQuery.refetch()}
          />
        ) : (
          <Table<Group>
            rowKey="id"
            columns={columns}
            dataSource={filteredItems}
            loading={groupsQuery.isFetching}
            scroll={{ x: 960 }}
            locale={{
              emptyText:
                items.length === 0
                  ? '暂无分组，可点击右上角「新建本地组」创建本地组，或等待 IdP 用户登录同步组。'
                  : '没有符合筛选条件的分组',
            }}
            pagination={
              filteredItems.length > 20
                ? {
                    pageSize: 20,
                    showTotal: (total) => `共 ${total} 个分组`,
                  }
                : false
            }
          />
        )}
      </Card>

      {createOpen ? (
        <CreateGroupModal
          open
          tenantId={tenantId}
          onClose={() => setCreateOpen(false)}
          onCreated={(created) => {
            setNotice(null);
            setCreatedGroup(created);
          }}
        />
      ) : null}
      {renaming ? (
        <RenameGroupModal
          key={renaming.id}
          open
          group={renaming}
          tenantId={tenantId}
          onClose={() => setRenaming(null)}
          onRenamed={(saved) => {
            setCreatedGroup(null);
            setNotice(`分组「${saved.name}」已改名`);
          }}
        />
      ) : null}
      {deleting ? (
        <DeleteGroupModal
          key={deleting.id}
          open
          group={deleting}
          tenantId={tenantId}
          onClose={() => setDeleting(null)}
          onDeleted={() => {
            setCreatedGroup(null);
            setNotice('本地组已删除（204）');
          }}
        />
      ) : null}
    </Space>
  );
}
