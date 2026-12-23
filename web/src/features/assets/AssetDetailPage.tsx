import { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  Descriptions,
  Modal,
  Space,
  Tag,
  Typography,
} from 'antd';
import { Link, useParams } from 'react-router-dom';
import { getErrorMessage } from '../../shared/api/errors';
import { formatAmount } from '../../shared/money';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { NotFoundPage } from '../../shared/components/NotFoundPage';
import { useSession } from '../auth/session-context';
import { useGroupsQuery } from '../governance/queries';
import type { Group } from '../governance/types';
import {
  resolveTenantOptionId,
  useTenantScopeOptionsQuery,
} from '../tenant-scope/useTenantScope';
import { disableAsset } from './api';
import { AssetFormModal } from './AssetFormModal';
import { ChannelCredentialsCard } from './ChannelCredentialsCard';
import { assetKindConfigs, isAssetKind } from './config';
import {
  assetDetailQueryKey,
  invalidateAssetQueries,
  useAssetQuery,
} from './queries';
import {
  groupMissingModelGrant,
  routeGroupLabel,
} from './routeScopeForm';
import type { AssetDefinition, AssetKind } from './types';
import {
  isChannelDefinition,
  isModelDefinition,
  isProviderDefinition,
  isRouteDefinition,
} from './types';

function DefinitionContent({
  definition,
  groups,
  routeGroupName,
  groupsLoadFailed,
}: {
  definition: AssetDefinition;
  groups?: Group[];
  routeGroupName?: string | null;
  groupsLoadFailed?: boolean;
}) {
  if (isProviderDefinition(definition)) {
    return (
      <Descriptions
        size="small"
        column={{ xs: 1, md: 3 }}
        items={[
          {
            key: 'display_name',
            label: '显示名称',
            children: definition.display_name ?? '—',
          },
          {
            key: 'protocol',
            label: '协议',
            children: definition.protocol,
          },
          {
            key: 'base_url',
            label: 'Base URL',
            children: definition.base_url,
          },
          {
            key: 'models',
            label: `上游模型目录（${definition.models.length}）`,
            span: 'filled',
            children:
              definition.models.length === 0 ? (
                <Typography.Text type="secondary">
                  尚未配置上游模型；当前 Provider 不能绑定新渠道模型。
                </Typography.Text>
              ) : (
                <Space orientation="vertical" size={8} className="full-width">
                  {definition.models.map((model, index) => (
                    <div
                      key={model.provider_model_id}
                      className="provider-model-summary"
                    >
                      <Space size={6} wrap>
                        <Typography.Text strong>
                          {index + 1}. {model.display_name ?? model.upstream_model}
                        </Typography.Text>
                        {model.display_name ? (
                          <Tag>{model.upstream_model}</Tag>
                        ) : null}
                        {model.reasoning ? <Tag color="blue">推理</Tag> : null}
                      </Space>
                      <Typography.Text type="secondary">
                        上下文 {model.max_context_tokens.toLocaleString('zh-CN')} ·
                        最大输出 {model.max_output_tokens.toLocaleString('zh-CN')} ·
                        输入 {model.input_modalities.join(' / ')}
                        {model.reasoning
                          ? ` · 档位 ${model.reasoning.levels
                              .map((level) => level.level)
                              .join(' / ')}`
                          : ''}
                      </Typography.Text>
                    </div>
                  ))}
                </Space>
              ),
          },
        ]}
      />
    );
  }

  if (isChannelDefinition(definition)) {
    return (
      <Descriptions
        size="small"
        column={{ xs: 1, md: 3 }}
        items={[
          {
            key: 'provider_id',
            label: 'Provider ID',
            children: definition.provider_id,
          },
          {
            key: 'account_label',
            label: '账号标签',
            children: definition.account_label ?? '—',
          },
          {
            key: 'plan_label',
            label: '套餐标签',
            children: definition.plan_label ?? '—',
          },
          {
            key: 'models',
            label: `渠道模型（${definition.models.length}）`,
            span: 'filled',
            children:
              definition.models.length === 0 ? (
                <Typography.Text type="secondary">
                  尚未配置渠道模型；当前渠道不能绑定新路由。
                </Typography.Text>
              ) : (
                <Space orientation="vertical" size={8} className="full-width">
                  {definition.models.map((model, index) => (
                    <div
                      key={model.channel_model_id}
                      className="provider-model-summary"
                    >
                      <Space size={6} wrap>
                        <Typography.Text strong>
                          {index + 1}. {model.upstream_model}
                        </Typography.Text>
                        {model.disabled ? (
                          <Tag color="red">已禁用</Tag>
                        ) : (
                          <Tag color="green">已启用</Tag>
                        )}
                      </Space>
                      <Typography.Text type="secondary">
                        Provider 模型 {model.provider_model_id} ·
                        channel_model_id {model.channel_model_id}
                      </Typography.Text>
                    </div>
                  ))}
                </Space>
              ),
          },
        ]}
      />
    );
  }

  if (isModelDefinition(definition)) {
    return (
      <Descriptions
        size="small"
        column={{ xs: 1, md: 3 }}
        items={[
          {
            key: 'display_name',
            label: '模型名称',
            children: definition.display_name ?? '—',
          },
          {
            key: 'max_context_tokens',
            label: '最大上下文 Token',
            children: definition.max_context_tokens,
          },
          {
            key: 'pricing_currency',
            label: '计价币种',
            children: definition.pricing.currency,
          },
          {
            key: 'pricing_input',
            label: '输入单价（每百万 Token）',
            children: formatAmount(
              definition.pricing.input_micros_per_million_tokens,
              definition.pricing.currency,
            ),
          },
          {
            key: 'pricing_output',
            label: '输出单价（每百万 Token）',
            children: formatAmount(
              definition.pricing.output_micros_per_million_tokens,
              definition.pricing.currency,
            ),
          },
          {
            key: 'pricing_cache_creation',
            label: '缓存写入单价（每百万 Token）',
            children: formatAmount(
              definition.pricing.cache_creation_input_micros_per_million_tokens,
              definition.pricing.currency,
            ),
          },
          {
            key: 'pricing_cache_read',
            label: '缓存读取单价（每百万 Token）',
            children: formatAmount(
              definition.pricing.cache_read_input_micros_per_million_tokens,
              definition.pricing.currency,
            ),
          },
        ]}
      />
    );
  }

  if (isRouteDefinition(definition)) {
    const isGroupRoute = Boolean(definition.group_id);
    const matchedGroup = definition.group_id
      ? groups?.find((group) => group.id === definition.group_id)
      : undefined;
    const missingGrant =
      isGroupRoute && groupMissingModelGrant(matchedGroup, definition.model_id);
    return (
      <>
        <Descriptions
          size="small"
          column={1}
          items={[
            {
              key: 'model_id',
              label: '模型资产 ID',
              children: definition.model_id,
            },
            {
              key: 'route_scope',
              label: '作用域',
              children: isGroupRoute ? '用户组路由' : '默认路由',
            },
            {
              key: 'group_id',
              label: '用户组',
              children: isGroupRoute
                ? routeGroupName
                  ? `${routeGroupName}（${definition.group_id}）`
                  : routeGroupLabel(definition.group_id, groups)
                : '—',
            },
            {
              key: 'route_priority',
              label: '优先级',
              children: isGroupRoute
                ? (definition.priority ?? '—')
                : '—',
            },
            {
              key: 'candidates',
              label: '渠道候选（按顺序）',
              children:
                definition.candidates.length > 0 ? (
                  <Space orientation="vertical" size={4}>
                    {definition.candidates.map((candidate, index) => (
                      <span key={`${candidate.channel_id}-${index}`}>
                        {index + 1}. 渠道 {candidate.channel_id} · 渠道模型{' '}
                        {candidate.channel_model_id ?? '未绑定'}（权重{' '}
                        {candidate.weight}）
                      </span>
                    ))}
                  </Space>
                ) : (
                  '—'
                ),
            },
          ]}
        />
        {groupsLoadFailed ? (
          <Alert
            type="warning"
            showIcon
            title="无法确认该组的模型授权状态"
            description="用户组目录加载失败；当前仅确认 Route 已保存，不能据此判断它是否会对请求生效。"
            style={{ marginTop: 16 }}
          />
        ) : null}
        {missingGrant ? (
          <Alert
            type="warning"
            showIcon
            title="该组尚未授权此模型，组路由当前不生效"
            description="运行时必须同时满足组成员关系与组模型授权；仅保存组 Route 不会授予模型访问权限。"
            style={{ marginTop: 16 }}
          />
        ) : null}
      </>
    );
  }

  return <Alert type="warning" showIcon title="无法识别此资产定义" />;
}

function disableImpact(kind: AssetKind, definition?: AssetDefinition) {
  if (kind === 'model') {
    return '禁用后，此模型及其关联路由在快照刷新后不可用。';
  }
  if (kind === 'provider') {
    return '禁用后，引用此 Provider 的渠道及其候选在快照刷新后被移除且不重整剩余权重；没有剩余候选时，相关路由不可用。';
  }
  if (kind === 'channel') {
    return '禁用后，该渠道候选从路由中移除，Provider 的其他 Channel 不受影响；快照刷新后不再参与数据面解析，剩余候选不重整权重。';
  }
  if (definition && isRouteDefinition(definition) && definition.group_id) {
    return '禁用后，此组 Route 在快照刷新后退出匹配，后续请求会重新匹配其他已授权组 Route 或默认 Route；这是重新选路，不是故障转移（选中 Route 后的候选、凭证或上游故障仍不会跨组降级）。';
  }
  return '禁用后，此路由在快照刷新后不再参与数据面解析。';
}

function AssetDetailContent({ kind, id }: { kind: AssetKind; id: string }) {
  const { user } = useSession();
  const queryClient = useQueryClient();
  const { data, isPending, isError, error, refetch } = useAssetQuery(kind, id);
  const [editing, setEditing] = useState(false);
  const [disabling, setDisabling] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const isAdmin = user.roles.includes('platform_admin');
  const tenantsQuery = useTenantScopeOptionsQuery(isAdmin);
  const assetTenantRef = data?.tenant;
  const isDefaultTenantAsset = assetTenantRef === 'default';
  const resolvedAssetTenantId = assetTenantRef
    ? resolveTenantOptionId(assetTenantRef, tenantsQuery.data ?? [])
    : undefined;
  const scopedTenantId = isDefaultTenantAsset
    ? undefined
    : resolvedAssetTenantId;
  const groupsQuery = useGroupsQuery(
    kind === 'route' && isAdmin &&
      (isDefaultTenantAsset || Boolean(scopedTenantId)),
    scopedTenantId,
  );

  const mutation = useMutation({
    mutationFn: () => disableAsset(kind, id),
    retry: false,
    onSuccess: async (response) => {
      queryClient.setQueryData(assetDetailQueryKey(kind, id), response.asset);
      setNotice('已禁用，后端已确认。');
      setDisabling(false);
      await invalidateAssetQueries(queryClient, kind, id);
    },
  });

  if (isPending) {
    return <Card loading title="资产详情" />;
  }

  if (isError) {
    return (
      <ApiErrorState
        title="无法加载资产详情"
        error={error}
        onRetry={() => void refetch()}
      />
    );
  }

  const asset = data;
  const config = assetKindConfigs[kind];
  const disabled = asset.disabled_at != null;

  return (
    <div className="detail-page">
      <Space orientation="vertical" size="middle" className="full-width">
        <Link to={`/admin/assets?tab=${kind}`}>← 返回资产列表</Link>

        {!isAdmin ? (
          <Alert
            type="info"
            showIcon
            title="当前为只读模式"
            description="只有 platform_admin 可以编辑或禁用资产；写操作仍由后端最终授权。"
          />
        ) : null}
        {disabled ? (
          <Alert
            type="warning"
            showIcon
            title="资产已禁用"
            description="保存编辑会重新启用资产。"
          />
        ) : null}
        {notice ? (
          <Alert
            type="success"
            showIcon
            title={notice}
            closable
            onClose={() => setNotice(null)}
          />
        ) : null}

        <Card
          title={`${config.title}：${asset.name}`}
          extra={
            <Space wrap>
              <Tag color={disabled ? 'red' : 'green'}>
                {disabled ? '已禁用' : '已启用'}
              </Tag>
              {!isAdmin ? <Tag>只读</Tag> : null}
              {isAdmin ? (
                <>
                  <Button
                    size="small"
                    disabled={!isDefaultTenantAsset && !scopedTenantId}
                    onClick={() => {
                      setNotice(null);
                      setEditing(true);
                    }}
                  >
                    编辑
                  </Button>
                  {!disabled ? (
                    <Button
                      size="small"
                      danger
                      onClick={() => {
                        mutation.reset();
                        setNotice(null);
                        setDisabling(true);
                      }}
                    >
                      禁用资产
                    </Button>
                  ) : null}
                </>
              ) : null}
            </Space>
          }
        >
          <Descriptions
            column={{ xs: 1, md: 2 }}
            items={[
              { key: 'id', label: '资产 ID', children: asset.id },
              { key: 'kind', label: '类型', children: config.title },
              { key: 'tenant', label: '租户', children: asset.tenant },
              {
                key: 'created_at',
                label: '创建时间',
                children: <DateTimeText value={asset.created_at} />,
              },
              {
                key: 'updated_at',
                label: '更新时间',
                children: <DateTimeText value={asset.updated_at} />,
              },
              {
                key: 'disabled_at',
                label: '禁用时间',
                children: <DateTimeText value={asset.disabled_at} />,
              },
            ]}
          />
        </Card>

        <Card title={`${config.title}定义`}>
          <DefinitionContent
            definition={asset.definition}
            groups={groupsQuery.data?.items}
            routeGroupName={asset.route_group_name}
            groupsLoadFailed={groupsQuery.isError}
          />
        </Card>

        {kind === 'channel' ? (
          <ChannelCredentialsCard channelId={id} canWrite={isAdmin} />
        ) : null}
      </Space>

      <Modal
        open={disabling}
        title="确认禁用资产"
        okText="确认禁用"
        cancelText="取消"
        confirmLoading={mutation.isPending}
        closable={!mutation.isPending}
        mask={{ closable: !mutation.isPending }}
        cancelButtonProps={{ disabled: mutation.isPending }}
        okButtonProps={{
          danger: true,
          disabled: mutation.isPending,
        }}
        onCancel={() => {
          if (!mutation.isPending) setDisabling(false);
        }}
        onOk={() => {
          if (!mutation.isPending) mutation.mutate();
        }}
      >
        <Space orientation="vertical" size="middle" className="full-width">
          {mutation.error ? (
            <Alert
              type="error"
              showIcon
              title="禁用失败"
              description={
                <Space orientation="vertical" size={4}>
                  <span>{getErrorMessage(mutation.error)}</span>
                  <span>未自动重试写操作；确认弹窗已保留。</span>
                </Space>
              }
            />
          ) : null}
          <Alert
            type="info"
            showIcon
            title="审计说明"
            description="禁用操作记录 actor、request_id 与资产标识，不删除资产定义。"
          />
          <Alert
            type="warning"
            showIcon
            title="禁用影响"
            description={disableImpact(kind, asset.definition)}
          />
        </Space>
      </Modal>

      {isAdmin && editing ? (
        <AssetFormModal
          kind={kind}
          open
          mode="edit"
          asset={asset}
          tenantId={scopedTenantId}
          onClose={() => setEditing(false)}
          onSuccess={() => {
            setEditing(false);
            setNotice('已保存并生效，后端已确认。');
            void invalidateAssetQueries(queryClient, kind, id);
          }}
        />
      ) : null}
    </div>
  );
}

export function AssetDetailPage() {
  const { kind = '', id = '' } = useParams();
  if (!isAssetKind(kind) || !id) {
    return <NotFoundPage />;
  }
  return <AssetDetailContent kind={kind} id={id} />;
}
