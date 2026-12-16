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
import { AssetFormModal } from './AssetFormModal';
import { SnapshotStatusCard } from './SnapshotStatusCard';
import {
  assetKindConfigs,
  assetStatusLabels,
  assetStatusOptions,
  isAssetKind,
  reviewStateColors,
  reviewStateLabels,
} from './config';
import { invalidateAssetQueries, useAssetsQuery } from './queries';
import type {
  Asset,
  AssetKind,
  AssetMutationResponse,
  AssetStatus,
  AssetSummary,
} from './types';

const assetStatusColors: Record<AssetStatus, string> = {
  draft: 'default',
  published: 'green',
  disabled: 'red',
};

const columns: TableProps<AssetSummary>['columns'] = [
  {
    title: '名称',
    dataIndex: 'name',
    key: 'name',
    render: (name: string, asset) => (
      <div className="asset-name-cell">
        <Link to={`/admin/assets/${asset.kind}/${encodeURIComponent(asset.id)}`}>
          {asset.kind === 'provider' && asset.display_name
            ? asset.display_name
            : name}
        </Link>
        {asset.kind === 'provider' && asset.display_name ? (
          <span>{name}</span>
        ) : null}
      </div>
    ),
  },
  {
    title: '当前版本',
    dataIndex: 'current_version',
    key: 'current_version',
    width: 110,
    render: (version: number | null | undefined) =>
      version == null ? '—' : `v${version}`,
  },
  {
    title: '开放版本',
    key: 'open_version',
    width: 150,
    render: (_, asset) =>
      asset.open_version == null ? (
        '—'
      ) : (
        <Space size={4}>
          <span>v{asset.open_version}</span>
          {asset.open_state && (
            <Tag color={reviewStateColors[asset.open_state]}>
              {reviewStateLabels[asset.open_state]}
            </Tag>
          )}
        </Space>
      ),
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
}

function AssetListView({ kind }: AssetListViewProps) {
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [search, setSearch] = useState('');
  const [query, setQuery] = useState('');
  const [status, setStatus] = useState<AssetStatus>();
  const config = assetKindConfigs[kind];
  const { data, isPending, isError, error, isFetching, refetch } =
    useAssetsQuery(kind, {
      page,
      page_size: pageSize,
      query: query || undefined,
      status,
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
      </Space>

      <Table<AssetSummary>
        rowKey="id"
        columns={columns}
        dataSource={data.items}
        loading={isFetching}
        scroll={{ x: 900 }}
        locale={{
          emptyText:
            query || status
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
  const tab = searchParams.get('tab') ?? '';
  const activeKind: AssetKind = isAssetKind(tab) ? tab : 'model';
  const [createKind, setCreateKind] = useState<AssetKind | null>(null);
  const [createdAsset, setCreatedAsset] = useState<Asset | null>(null);
  const canCreate = user.roles.includes('platform_admin');

  const handleCreateSuccess = async (response: AssetMutationResponse) => {
    setCreateKind(null);
    setCreatedAsset(response.asset);
    await invalidateAssetQueries(
      queryClient,
      response.asset.kind,
      response.asset.id,
    );
  };

  return (
    <div className="assets-page">
      <SnapshotStatusCard />

      {createdAsset && (
        <Alert
          type="success"
          showIcon
          closable
          title="已保存并生效"
          description={`后端已确认发布${assetKindConfigs[createdAsset.kind].title}「${createdAsset.name}」当前版本 v${createdAsset.current_version ?? '—'}。本实例将按通知与周期机制刷新快照。`}
          action={
            <Link
              to={`/admin/assets/${createdAsset.kind}/${encodeURIComponent(createdAsset.id)}`}
            >
              <Button size="small">查看详情</Button>
            </Link>
          }
          onClose={() => setCreatedAsset(null)}
        />
      )}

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

        <Tabs
          activeKey={activeKind}
          onChange={(key) => {
            if (isAssetKind(key)) {
              const next = new URLSearchParams(searchParams);
              next.set('tab', key);
              setSearchParams(next, { replace: true });
            }
          }}
          items={(['model', 'provider', 'route'] as const).map((kind) => ({
            key: kind,
            label: assetKindConfigs[kind].title,
            children: <AssetListView kind={kind} />,
          }))}
        />
      </Card>

      {createKind && (
        <AssetFormModal
          kind={createKind}
          open={true}
          mode="create"
          onClose={() => setCreateKind(null)}
          onSuccess={handleCreateSuccess}
        />
      )}
    </div>
  );
}
