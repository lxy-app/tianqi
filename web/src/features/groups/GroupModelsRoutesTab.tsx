import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  Flex,
  Input,
  Modal,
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
import { getErrorMessage } from '../../shared/api/errors';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { AssetFormModal } from '../assets/AssetFormModal';
import { assetStatusLabels } from '../assets/config';
import {
  assetDetailQueryKey,
  invalidateAssetQueries,
  useAllModelsQuery,
  useAssetQuery,
  useAssetsQuery,
} from '../assets/queries';
import type {
  AssetMutationResponse,
  AssetStatus,
  AssetSummary,
} from '../assets/types';
import { replaceGroupModels } from '../governance/api';
import { GroupRouteCoverage } from '../governance/GroupRouteCoverage';
import {
  groupsQueryKeyFor,
  routeCoverageQueryKeyFor,
} from '../governance/queries';
import type {
  Group,
  GroupListResponse,
} from '../governance/types';
import { useSession } from '../auth/session-context';
import { useTenantScope } from '../tenant-scope/useTenantScope';
import { replaceGroupInList } from './groupCache';

function modelDisplayName(model: AssetSummary) {
  return model.display_name || model.name;
}

interface GroupModelGrantsProps {
  group: Group;
  enabled: boolean;
  tenantId?: string;
}

function GroupModelGrants({
  group,
  enabled,
  tenantId,
}: GroupModelGrantsProps) {
  const queryClient = useQueryClient();
  const modelsQuery = useAllModelsQuery(enabled, tenantId);
  const [draft, setDraft] = useState<string[] | null>(null);

  const selected = draft ?? group.model_ids;
  const dirty =
    selected.length !== group.model_ids.length ||
    selected.some((id) => !group.model_ids.includes(id));

  const mutation = useMutation({
    mutationFn: (modelIds: string[]) =>
      replaceGroupModels(group.id, modelIds),
    retry: false,
    onSuccess: (savedGroup) => {
      const updated: Group = { ...group, ...savedGroup };
      queryClient.setQueryData<GroupListResponse>(
        groupsQueryKeyFor(tenantId),
        (current) => replaceGroupInList(current, updated),
      );
      setDraft(null);
    },
  });

  const models = modelsQuery.data?.items ?? [];
  const modelById = new Map(models.map((model) => [model.id, model]));
  const modelText = (modelId: string) => {
    const model = modelById.get(modelId);
    return model ? modelDisplayName(model) : `${modelId}（目录中不存在）`;
  };
  const unknownModelIds = selected.filter((id) => !modelById.has(id));

  const options = [
    ...models.map((model) => ({
      value: model.id,
      label:
        model.status === 'disabled'
          ? `${modelDisplayName(model)}（已禁用）`
          : modelDisplayName(model),
    })),
    ...selected
      .filter((modelId) => !modelById.has(modelId))
      .map((modelId) => ({
        value: modelId,
        label: `${modelId}（目录中不存在）`,
      })),
  ];

  return (
    <Card size="small" title="模型授权（全量替换）">
      <Space orientation="vertical" size="small" className="full-width">
        <Typography.Text type="secondary">
          保存会全量替换该组的模型授权（与成员来源无关，本地组和 IdP 组均可配置）。禁用模型仍保留在选项中，避免旧授权被意外移除。
        </Typography.Text>
        <Typography.Text>
          当前生效授权：
          {group.model_ids.length > 0
            ? group.model_ids.map(modelText).join('、')
            : '无（默认拒绝）'}
        </Typography.Text>

        {modelsQuery.isError ? (
          <ApiErrorState
            title="无法加载逻辑模型选项"
            error={modelsQuery.error}
            onRetry={() => void modelsQuery.refetch()}
          />
        ) : null}
        {modelsQuery.isSuccess && models.length === 0 ? (
          <Alert
            type="warning"
            showIcon
            title="模型目录为空，仅可查看或清空历史授权"
          />
        ) : null}
        {unknownModelIds.length > 0 ? (
          <Alert
            type="warning"
            showIcon
            title="存在目录外的历史模型授权"
            description="服务端会默认拒绝仍包含未知模型 ID 的全量保存。请在下方选择器中移除标记「目录中不存在」的授权后再保存。"
          />
        ) : null}
        {mutation.error ? (
          <Alert
            type="error"
            showIcon
            title="模型授权保存失败，草稿已保留"
            description={getErrorMessage(mutation.error)}
          />
        ) : null}
        {mutation.isSuccess && !dirty ? (
          <Alert
            type="success"
            showIcon
            title="模型授权已由后端确认更新"
          />
        ) : null}

        <Flex gap="small" align="flex-start" wrap>
          <Select
            mode="multiple"
            aria-label="模型授权选择"
            value={selected}
            options={options}
            loading={modelsQuery.isPending || modelsQuery.isFetching}
            placeholder="选择逻辑模型；留空表示不授权（默认拒绝）"
            maxTagCount="responsive"
            className="full-width"
            onChange={(modelIds: string[]) => {
              if (mutation.error || mutation.isSuccess) mutation.reset();
              setDraft(modelIds);
            }}
          />
          <Button
            type="primary"
            loading={mutation.isPending}
            disabled={
              mutation.isPending ||
              modelsQuery.isPending ||
              modelsQuery.isError ||
              !dirty
            }
            onClick={() => mutation.mutate(selected)}
          >
            保存模型授权
          </Button>
        </Flex>

        <GroupRouteCoverage
          groupId={group.id}
          groupName={group.name}
          modelIds={group.model_ids}
          resolveModelLabel={modelText}
          enabled={enabled}
          tenantId={tenantId}
        />
      </Space>
    </Card>
  );
}

function GroupRouteEditModal({
  routeId,
  tenantId,
  onClose,
  onSaved,
}: {
  routeId: string;
  tenantId?: string;
  onClose: () => void;
  onSaved: (mutation: AssetMutationResponse) => Promise<void>;
}) {
  const assetQuery = useAssetQuery('route', routeId);

  if (assetQuery.isPending) {
    return (
      <Modal
        open
        title="加载 Route 定义"
        footer={null}
        onCancel={onClose}
      >
        <Space size={8}>
          <Spin size="small" />
          <Typography.Text type="secondary">
            正在加载 Route 定义…
          </Typography.Text>
        </Space>
      </Modal>
    );
  }

  if (assetQuery.isError || !assetQuery.data) {
    return (
      <Modal
        open
        title="无法加载 Route 定义"
        footer={<Button onClick={onClose}>关闭</Button>}
        onCancel={onClose}
      >
        <ApiErrorState
          title="无法加载 Route 详情"
          error={assetQuery.error}
          onRetry={() => void assetQuery.refetch()}
        />
      </Modal>
    );
  }

  return (
    <AssetFormModal
      kind="route"
      open
      mode="edit"
      asset={assetQuery.data}
      tenantId={tenantId}
      onClose={onClose}
      onSuccess={(mutation) => {
        void onSaved(mutation);
      }}
    />
  );
}

export function GroupModelsRoutesTab({ group }: { group: Group }) {
  const { user } = useSession();
  const isPlatformAdmin = user.roles.includes('platform_admin');
  const queryClient = useQueryClient();
  const scope = useTenantScope();
  const tenantId = scope.tenantId;
  const modelsQuery = useAllModelsQuery(isPlatformAdmin, tenantId);

  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [searchInput, setSearchInput] = useState('');
  const [query, setQuery] = useState('');
  const [status, setStatus] = useState<AssetStatus>();
  const [modelId, setModelId] = useState<string>();
  const [createRouteOpen, setCreateRouteOpen] = useState(false);
  const [editingRouteId, setEditingRouteId] = useState<string | null>(null);
  const [routeNotice, setRouteNotice] = useState<string | null>(null);

  const routesQuery = useAssetsQuery(
    'route',
    {
      page,
      page_size: pageSize,
      group_id: group.id,
      query: query || undefined,
      status,
      model_id: modelId,
      tenant_id: tenantId,
    },
  );

  const handleRouteSaved = async (result: AssetMutationResponse) => {
    setRouteNotice(
      `Route「${result.asset.name}」已保存并生效，路由列表与覆盖状态已触发刷新。`,
    );
    await Promise.all([
      invalidateAssetQueries(
        queryClient,
        result.asset.kind,
        result.asset.id,
      ),
      queryClient.invalidateQueries({
        queryKey: routeCoverageQueryKeyFor(tenantId),
      }),
      queryClient.invalidateQueries({
        queryKey: assetDetailQueryKey('route', result.asset.id),
      }),
    ]);
  };

  const modelItems = modelsQuery.data?.items ?? [];
  const modelById = new Map(modelItems.map((model) => [model.id, model]));
  const resolveModelLabel = (modelIdToResolve: string) => {
    const model = modelById.get(modelIdToResolve);
    if (!model) return `${modelIdToResolve}（目录外模型）`;
    return model.status === 'disabled'
      ? `${modelDisplayName(model)}（已禁用）`
      : modelDisplayName(model);
  };

  const routeColumns: TableProps<AssetSummary>['columns'] = [
    {
      title: '名称',
      dataIndex: 'name',
      key: 'name',
      render: (name: string, route) => (
        <Link to={`/admin/assets/route/${encodeURIComponent(route.id)}`}>
          {name}
        </Link>
      ),
    },
    {
      title: '模型',
      dataIndex: 'model_id',
      key: 'model_id',
      render: (value: string | null | undefined) =>
        value ? resolveModelLabel(value) : '—',
    },
    {
      title: '优先级',
      dataIndex: 'route_priority',
      key: 'route_priority',
      width: 90,
      render: (value: number | null | undefined) => value ?? '—',
    },
    {
      title: '状态',
      dataIndex: 'status',
      key: 'status',
      width: 100,
      render: (value: AssetStatus) => (
        <Tag color={value === 'enabled' ? 'green' : 'red'}>
          {assetStatusLabels[value]}
        </Tag>
      ),
    },
    {
      title: '更新时间',
      dataIndex: 'updated_at',
      key: 'updated_at',
      width: 210,
      render: (value: string) => <DateTimeText value={value} />,
    },
    {
      title: '操作',
      key: 'actions',
      width: 150,
      render: (_, route) => (
        <Space size="small">
          <Button
            size="small"
            onClick={() => setEditingRouteId(route.id)}
          >
            编辑
          </Button>
          <Link to={`/admin/assets/route/${encodeURIComponent(route.id)}`}>
            详情
          </Link>
        </Space>
      ),
    },
  ];

  return (
    <Space orientation="vertical" size="middle" className="full-width">
      <GroupModelGrants
        group={group}
        enabled={isPlatformAdmin}
        tenantId={tenantId}
      />

      <Card
        size="small"
        title="渠道与 Route 路由"
        extra={
          isPlatformAdmin ? (
            <Button type="primary" onClick={() => setCreateRouteOpen(true)}>
              创建组路由
            </Button>
          ) : null
        }
      >
        <Space orientation="vertical" size="middle" className="full-width">
          <Alert
            type="info"
            showIcon
            title="渠道按模型路由维护，同一渠道可服务多个组和模型"
            description="本组使用的渠道通过按模型配置的 Route 候选（Provider → 渠道 → 渠道模型）生效，不建立独立的组渠道资产。创建 Route 已预选当前组，候选仍按 Provider → Channel → ChannelModel 配置。"
          />

          <Space className="list-filters" wrap>
            <Input.Search
              aria-label="搜索组路由"
              placeholder="搜索 Route 名称"
              allowClear
              value={searchInput}
              onChange={(event) => setSearchInput(event.target.value)}
              onSearch={(value) => {
                setQuery(value.trim());
                setPage(1);
              }}
              style={{ width: 220 }}
            />
            <Select<AssetStatus>
              aria-label="按状态筛选组路由"
              placeholder="全部状态"
              allowClear
              value={status}
              options={[
                { value: 'enabled', label: assetStatusLabels.enabled },
                { value: 'disabled', label: assetStatusLabels.disabled },
              ]}
              onChange={(value) => {
                setStatus(value);
                setPage(1);
              }}
              style={{ minWidth: 140 }}
            />
            <Select
              aria-label="按模型筛选组路由"
              placeholder="全部模型"
              allowClear
              showSearch
              optionFilterProp="label"
              value={modelId}
              loading={modelsQuery.isPending || modelsQuery.isFetching}
              options={modelItems.map((model) => ({
                value: model.id,
                label: modelDisplayName(model),
              }))}
              onChange={(value) => {
                setModelId(value);
                setPage(1);
              }}
              style={{ minWidth: 200 }}
            />
          </Space>

          {routeNotice ? (
            <Alert
              type="success"
              showIcon
              closable
              title={routeNotice}
              onClose={() => setRouteNotice(null)}
            />
          ) : null}

          {routesQuery.isPending ? (
            <div role="status">
              <Space size={8}>
                <Spin size="small" />
                <Typography.Text type="secondary">
                  正在加载该组的 Route 列表…
                </Typography.Text>
              </Space>
            </div>
          ) : routesQuery.isError ? (
            <ApiErrorState
              title="无法加载该组的 Route 列表"
              error={routesQuery.error}
              onRetry={() => void routesQuery.refetch()}
            />
          ) : (
            <Table<AssetSummary>
              rowKey="id"
              size="small"
              columns={routeColumns}
              dataSource={routesQuery.data.items}
              loading={routesQuery.isFetching}
              scroll={{ x: 920 }}
              locale={{
                emptyText:
                  query || status || modelId
                    ? '没有符合筛选条件的组 Route'
                    : '该组暂未配置专属 Route（未命中组 Route 的已授权模型回退到默认 Route）',
              }}
              pagination={{
                current: routesQuery.data.page,
                pageSize: routesQuery.data.page_size,
                total: routesQuery.data.total,
                showSizeChanger: true,
                showTotal: (total) => `共 ${total} 条组 Route`,
                onChange: (nextPage, nextPageSize) => {
                  setPage(nextPageSize === pageSize ? nextPage : 1);
                  setPageSize(nextPageSize);
                },
              }}
            />
          )}
        </Space>
      </Card>

      {createRouteOpen ? (
        <AssetFormModal
          kind="route"
          open
          mode="create"
          routeGroupId={group.id}
          tenantId={tenantId}
          onClose={() => setCreateRouteOpen(false)}
          onSuccess={(mutation) => {
            void handleRouteSaved(mutation);
          }}
        />
      ) : null}

      {editingRouteId ? (
        <GroupRouteEditModal
          routeId={editingRouteId}
          tenantId={tenantId}
          onClose={() => setEditingRouteId(null)}
          onSaved={handleRouteSaved}
        />
      ) : null}
    </Space>
  );
}
