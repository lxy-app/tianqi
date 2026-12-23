import {
  Alert,
  Button,
  Card,
  Descriptions,
  Result,
  Space,
  Spin,
  Tabs,
  Tag,
  Typography,
} from 'antd';
import { useState } from 'react';
import { Link, useParams, useSearchParams } from 'react-router-dom';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { ForbiddenPage } from '../../shared/components/ForbiddenPage';
import { useSession } from '../auth/session-context';
import {
  groupSourceText,
  isLocalGroup,
} from '../governance/groupLabels';
import { useGroupsQuery } from '../governance/queries';
import type { Group } from '../governance/types';
import { TenantScopeSelect } from '../tenant-scope/TenantScopeSelect';
import { useTenantScope } from '../tenant-scope/useTenantScope';
import { GroupMembersTab } from './GroupMembersTab';
import { GroupModelsRoutesTab } from './GroupModelsRoutesTab';
import { RenameGroupModal } from './GroupModals';

export function GroupDetailPage() {
  const { user } = useSession();
  const { groupId = '' } = useParams();

  if (!user.roles.includes('platform_admin')) {
    return (
      <ForbiddenPage description="分组详情仅向 platform_admin 开放，当前角色不会发起分组、成员、模型或用户目录管理请求。" />
    );
  }
  return <GroupDetailContent groupId={groupId} />;
}

function GroupDetailContent({ groupId }: { groupId: string }) {
  const scope = useTenantScope();
  const directoryTenantId = scope.tenantId ?? scope.defaultTenant?.id;
  return (
    <Space orientation="vertical" size="middle" className="full-width">
      <TenantScopeSelect />
      <GroupDetailTenantView
        key={scope.scopeKey}
        groupId={groupId}
        tenantId={scope.tenantId}
        directoryTenantId={directoryTenantId}
      />
    </Space>
  );
}

function GroupDetailTenantView({
  groupId,
  tenantId,
  directoryTenantId,
}: {
  groupId: string;
  tenantId?: string;
  directoryTenantId?: string;
}) {
  const groupsQuery = useGroupsQuery(true, tenantId);
  const [renaming, setRenaming] = useState<Group | null>(null);
  const [renameNotice, setRenameNotice] = useState<string | null>(null);
  const [searchParams, setSearchParams] = useSearchParams();
  const tabParam = searchParams.get('tab');
  const activeTab = tabParam === 'models' ? 'models' : 'members';
  const listHref = tenantId
    ? `/admin/groups?tenant_id=${encodeURIComponent(tenantId)}`
    : '/admin/groups';

  if (groupsQuery.isPending) {
    return (
      <Card title="分组详情">
        <div role="status">
          <Space size={8}>
            <Spin size="small" />
            <Typography.Text type="secondary">
              正在加载分组详情…
            </Typography.Text>
          </Space>
        </div>
      </Card>
    );
  }

  if (groupsQuery.isError) {
    return (
      <Space orientation="vertical" size="middle" className="full-width">
        <Link to={listHref}>← 返回分组列表</Link>
        <ApiErrorState
          title="无法加载分组详情"
          error={groupsQuery.error}
          onRetry={() => void groupsQuery.refetch()}
        />
      </Space>
    );
  }

  const group = groupsQuery.data.items.find((item) => item.id === groupId);
  if (!group) {
    return (
      <Result
        status="404"
        title="未找到该分组"
        subTitle="该分组 ID 不存在或已被删除；同名本地组与 IdP 组是不同分组，请从列表按 ID 进入。"
        extra={
          <Link to={listHref}>
            <Button type="primary">返回分组列表</Button>
          </Link>
        }
      />
    );
  }

  const local = isLocalGroup(group);

  return (
    <Space orientation="vertical" size="middle" className="full-width">
      <Link to={listHref}>← 返回分组列表</Link>

      {renameNotice ? (
        <Alert
          type="success"
          showIcon
          closable
          title={renameNotice}
          onClose={() => setRenameNotice(null)}
        />
      ) : null}

      <Card
        title={
          <Space size="small" wrap>
            <span>{group.name}</span>
            <Tag color={local ? 'blue' : 'default'}>
              {groupSourceText(group)}
            </Tag>
          </Space>
        }
        extra={
          local ? (
            <Button size="small" onClick={() => setRenaming(group)}>
              改名
            </Button>
          ) : (
            <Typography.Text type="secondary">IdP 只读</Typography.Text>
          )
        }
      >
        <Descriptions
          size="small"
          column={{ xs: 1, md: 3 }}
          items={[
            {
              key: 'source',
              label: '来源（source）',
              children: (
                <Space size={4}>
                  <span>{group.source}</span>
                  <Typography.Text type="secondary">
                    （{groupSourceText(group)}）
                  </Typography.Text>
                </Space>
              ),
            },
            { key: 'id', label: '组 ID', children: group.id },
            {
              key: 'member_count',
              label: '成员数',
              children: group.member_count,
            },
            {
              key: 'model_count',
              label: '授权模型数',
              children: group.model_ids.length,
            },
            {
              key: 'created_at',
              label: '创建时间',
              children: <DateTimeText value={group.created_at} />,
            },
            {
              key: 'updated_at',
              label: '更新时间',
              children: <DateTimeText value={group.updated_at} />,
            },
          ]}
        />
      </Card>

      {!local ? (
        <Alert
          type="info"
          showIcon
          title="IdP 组只读（名称与成员来源：OIDC / IdP 登录同步）"
          description="IdP 组不支持改名、删除或手工修改成员；下方「模型与渠道」标签页仍可维护该组的模型授权和按模型配置的 Route。"
        />
      ) : null}

      <Card>
        <Tabs
          activeKey={activeTab}
          onChange={(key) => {
            const next = new URLSearchParams(searchParams);
            if (key === 'models') {
              next.set('tab', 'models');
            } else {
              next.delete('tab');
            }
            setSearchParams(next, { replace: true });
          }}
          items={[
            {
              key: 'members',
              label: '成员',
              children: (
                <GroupMembersTab
                  group={group}
                  tenantId={tenantId}
                  directoryTenantId={directoryTenantId}
                />
              ),
            },
            {
              key: 'models',
              label: '模型与渠道',
              children: <GroupModelsRoutesTab group={group} />,
            },
          ]}
        />
      </Card>

      {renaming ? (
        <RenameGroupModal
          key={renaming.id}
          open
          group={renaming}
          tenantId={tenantId}
          onClose={() => setRenaming(null)}
          onRenamed={(saved) => setRenameNotice(`分组已改名为「${saved.name}」`)}
        />
      ) : null}
    </Space>
  );
}
