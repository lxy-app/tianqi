import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import {
  Alert,
  Button,
  Card,
  Input,
  Select,
  Space,
  Table,
  Tabs,
  Tag,
} from 'antd';
import type { TableProps } from 'antd';
import { Link, useSearchParams } from 'react-router-dom';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { useSession } from '../auth/session-context';
import { useGroupsQuery } from '../governance/queries';
import { TenantScopeSelect } from '../tenant-scope/TenantScopeSelect';
import { useTenantScope } from '../tenant-scope/useTenantScope';
import { AssetFormModal } from './AssetFormModal';
import { SnapshotStatusCard } from './SnapshotStatusCard';
import {
  assetKindConfigs,
  assetStatusLabels,
  assetStatusOptions,
  isAssetKind,
} from './config';
import {
  invalidateAssetQueries,
  useAllModelsQuery,
  useAssetsQuery,
} from './queries';
import { routeScopeSummaryText } from './routeScopeForm';
import type {
  Asset,
  AssetKind,
  AssetMutationResponse,
  AssetStatus,
  AssetSummary,
} from './types';

const assetStatusColors: Record<AssetStatus, string> = {
  enabled: 'green',
  disabled: 'red',
};

const columns: TableProps<AssetSummary>['columns'] = [
  {
    title: '名称',
    dataIndex: 'name',
    key: 'name',
    render: (name: string, asset) => {
      const showsDisplayName =
        (asset.kind === 'model' || asset.kind === 'provider') &&
        Boolean(asset.display_name);
      return (
        <div className="asset-name-cell">
          <Link to={`/admin/assets/${asset.kind}/${encodeURIComponent(asset.id)}`}>
            {showsDisplayName ? asset.display_name : name}
          </Link>
          {showsDisplayName ? <span>{name}</span> : null}
          {asset.kind === 'channel' && asset.display_name ? (
            <span>账号标签：{asset.display_name}</span>
          ) : null}
          {asset.kind === 'route' ? (
            <span>{routeScopeSummaryText(asset)}</span>
          ) : null}
        </div>
      );
    },
  },
  {
    title: '状态',
    dataIndex: 'status',
    key: 'status',
    width: 110,
    render: (status: AssetStatus) => (
      <Tag color={assetStatusColors[status]}>{assetStatusLabels[status]}</Tag>
    ),
  },
  {
    title: '更新时间',
    dataIndex: 'updated_at',
    key: 'updated_at',
    width: 190,
    render: (value: string) => <DateTimeText value={value} />,
  },
];

interface AssetListViewProps {
  kind: AssetKind;
  canFilterGroups: boolean;
  tenantId?: string;
}

function AssetListView({
  kind,
  canFilterGroups,
  tenantId,
}: AssetListViewProps) {
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [search, setSearch] = useState('');
  const [query, setQuery] = useState('');
  const [status, setStatus] = useState<AssetStatus>();
  const [modelId, setModelId] = useState<string>();
  const [groupId, setGroupId] = useState<string>();
  const config = assetKindConfigs[kind];
  const modelsQuery = useAllModelsQuery(kind === 'route', tenantId);
  const groupsQuery = useGroupsQuery(
    kind === 'route' && canFilterGroups,
    tenantId,
  );
  const { data, isPending, isError, error, isFetching, refetch } =
    useAssetsQuery(kind, {
      page,
      page_size: pageSize,
      query: query || undefined,
      status,
      model_id: kind === 'route' ? modelId : undefined,
      group_id: kind === 'route' && canFilterGroups ? groupId : undefined,
      tenant_id: tenantId,
    });

  if (isPending) {
    return (
      <Card loading title={config.pluralTitle}>
        <p>正在加载{config.pluralTitle}。</p>
      </Card>
    );
  }

  if (isError) {
    return (
      <ApiErrorState
        title={`无法加载${config.pluralTitle}`}
        error={error}
        onRetry={() => void refetch()}
      />
    );
  }

  return (
    <>
      <Space className="list-filters" wrap>
        <Input.Search
          aria-label={`搜索${config.title}`}
          placeholder={`搜索${config.title}名称`}
          allowClear
          value={search}
          onChange={(event) => setSearch(event.target.value)}
          onSearch={(value) => {
            setQuery(value.trim());
            setPage(1);
          }}
          className="user-search"
        />
        <Select<AssetStatus>
          aria-label={`按${config.title}状态筛选`}
          placeholder="全部状态"
          allowClear
          value={status}
          options={assetStatusOptions}
          onChange={(value) => {
            setStatus(value);
            setPage(1);
          }}
          className="status-filter"
        />
        {kind === 'route' ? (
          <>
            <Select
              aria-label="按模型筛选路由"
              placeholder="全部模型"
              allowClear
              showSearch
              optionFilterProp="label"
              value={modelId}
              loading={modelsQuery.isPending || modelsQuery.isFetching}
              options={(modelsQuery.data?.items ?? []).map((model) => ({
                value: model.id,
                label: model.display_name || model.name,
              }))}
              onChange={(value) => {
                setModelId(value);
                setPage(1);
              }}
              className="status-filter"
            />
            {canFilterGroups ? (
              <Select
                aria-label="按用户组筛选路由"
                placeholder="全部用户组"
                allowClear
                showSearch
                optionFilterProp="label"
                value={groupId}
                loading={groupsQuery.isPending || groupsQuery.isFetching}
                options={(groupsQuery.data?.items ?? []).map((group) => ({
                  value: group.id,
                  label: group.name,
                }))}
                onChange={(value) => {
                  setGroupId(value);
                  setPage(1);
                }}
                className="status-filter"
              />
            ) : null}
          </>
        ) : null}
      </Space>

      <Table<AssetSummary>
        rowKey="id"
        columns={columns}
        dataSource={data.items}
        loading={isFetching}
        scroll={{ x: 900 }}
        locale={{
          emptyText:
            query || status || modelId || groupId
              ? `没有符合筛选条件的${config.title}`
              : `暂无${config.pluralTitle}`,
        }}
        pagination={{
          current: data.page,
          pageSize: data.page_size,
          total: data.total,
          showSizeChanger: true,
          showTotal: (total) => `共 ${total} 个${config.title}`,
          onChange: (nextPage, nextPageSize) => {
            setPage(nextPageSize === pageSize ? nextPage : 1);
            setPageSize(nextPageSize);
          },
        }}
      />
    </>
  );
}

export function AssetsPage() {
  const { user } = useSession();
  const queryClient = useQueryClient();
  const [searchParams, setSearchParams] = useSearchParams();
  const scope = useTenantScope();
  const tab = searchParams.get('tab') ?? '';
  const activeKind: AssetKind = isAssetKind(tab) ? tab : 'model';
  const [createKind, setCreateKind] = useState<AssetKind | null>(null);
  const [createdAsset, setCreatedAsset] = useState<{
    asset: Asset;
    scopeKey: string;
  } | null>(null);
  const canCreate = user.roles.includes('platform_admin');

  const handleCreateSuccess = async (response: AssetMutationResponse) => {
    setCreateKind(null);
    setCreatedAsset({ asset: response.asset, scopeKey: scope.scopeKey });
    await invalidateAssetQueries(
      queryClient,
      response.asset.kind,
      response.asset.id,
    );
  };

  return (
    <div className="assets-page">
      <SnapshotStatusCard />

      {createdAsset && createdAsset.scopeKey === scope.scopeKey ? (
        <Alert
          type="success"
          showIcon
          closable
          title="已保存并生效"
          description={`${assetKindConfigs[createdAsset.asset.kind].title}「${createdAsset.asset.name}」已保存。本实例将按通知与周期机制刷新快照。`}
          action={
            <Link
              to={`/admin/assets/${createdAsset.asset.kind}/${encodeURIComponent(createdAsset.asset.id)}`}
            >
              <Button size="small">查看详情</Button>
            </Link>
          }
          onClose={() => setCreatedAsset(null)}
        />
      ) : null}

      <Card
        title="资产管理"
        extra={
          canCreate ? (
            <Button type="primary" onClick={() => setCreateKind(activeKind)}>
              {assetKindConfigs[activeKind].createLabel}
            </Button>
          ) : (
            <span className="table-total">当前角色只读</span>
          )
        }
      >
        {!canCreate && (
          <Alert
            type="info"
            showIcon
            title="当前为只读视图"
            description="只有 platform_admin 可以创建资产；当前角色可查看和筛选资产。"
          />
        )}

        <TenantScopeSelect style={{ marginBottom: 16 }} />

        <Tabs
          activeKey={activeKind}
          onChange={(key) => {
            if (isAssetKind(key)) {
              const next = new URLSearchParams(searchParams);
              next.set('tab', key);
              setSearchParams(next, { replace: true });
            }
          }}
          items={(['model', 'provider', 'channel', 'route'] as const).map((kind) => ({
            key: kind,
            label: assetKindConfigs[kind].title,
            children: (
              <AssetListView
                key={`${kind}:${scope.scopeKey}`}
                kind={kind}
                canFilterGroups={canCreate}
                tenantId={scope.tenantId}
              />
            ),
          }))}
        />
      </Card>

      {createKind && (
        <AssetFormModal
          kind={createKind}
          open={true}
          mode="create"
          tenantId={scope.tenantId}
          onClose={() => setCreateKind(null)}
          onSuccess={handleCreateSuccess}
        />
      )}
    </div>
  );
}
