import { useRef, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  Descriptions,
  Empty,
  Modal,
  Space,
  Spin,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { Link, useParams } from 'react-router-dom';
import { ApiError, getErrorMessage } from '../../shared/api/errors';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { NotFoundPage } from '../../shared/components/NotFoundPage';
import { useSession } from '../auth/session-context';
import { mutateAssetVersion as mutateAssetVersionRequest } from './api';
import { AssetFormModal } from './AssetFormModal';
import {
  assetKindConfigs,
  assetStatusLabels,
  isAssetKind,
  reviewStateColors,
  reviewStateLabels,
} from './config';
import {
  assetDetailQueryKey,
  invalidateAssetQueries,
  useAssetDiffQuery,
  useAssetQuery,
} from './queries';
import type {
  Asset,
  AssetDiff,
  AssetKind,
  AssetStatus,
  AssetVersion,
  AssetVersionAction,
} from './types';
import { isModelDefinition, isProviderDefinition, isRouteDefinition } from './types';

const actionLabels: Record<AssetVersionAction, string> = {
  publish: '发布',
  disable: '禁用资产',
};

interface PendingAction {
  action: AssetVersionAction;
  version: AssetVersion;
}

interface SuccessState {
  action: AssetVersionAction;
  version: number;
  changed: boolean;
  releaseVersion?: number | null;
}

interface Comparison {
  fromVersion?: number;
  toVersion: number;
}

interface DiffQueryState {
  data?: AssetDiff;
  isPending: boolean;
  isError: boolean;
  error: unknown;
  refetch: () => unknown;
}

function versionLabel(version: number | null | undefined) {
  return version == null ? '初始（无前一版本）' : `v${version}`;
}

function previousComparison(
  versions: AssetVersion[],
  targetVersion: number,
): Comparison {
  const index = versions.findIndex(
    (version) => version.version === targetVersion,
  );
  return {
    fromVersion:
      index > 0 ? versions[index - 1]?.version : undefined,
    toVersion: targetVersion,
  };
}

function actionComparison(
  asset: Asset,
  versions: AssetVersion[],
  pending: PendingAction,
): Comparison {
  if (
    pending.action === 'publish' &&
    asset.current_version != null &&
    asset.current_version !== pending.version.version
  ) {
    return {
      fromVersion: asset.current_version,
      toVersion: pending.version.version,
    };
  }

  return previousComparison(versions, pending.version.version);
}

function ActorTime({ actor, at }: { actor?: string | null; at?: string | null }) {
  return (
    <Space orientation="vertical" size={0}>
      <span>{actor ?? '—'}</span>
      <Typography.Text type="secondary">
        <DateTimeText value={at} />
      </Typography.Text>
    </Space>
  );
}

function VersionDefinition({ version }: { version: AssetVersion }) {
  const { definition } = version;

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
            key: 'credential_ref',
            label: '凭证引用',
            children: definition.credential_ref,
          },
          {
            key: 'models',
            label: `上游模型目录（${definition.models.length}）`,
            span: 'filled',
            children:
              definition.models.length === 0 ? (
                <Typography.Text type="secondary">
                  尚未配置上游模型；当前 Provider 不能绑定新路由。
                </Typography.Text>
              ) : (
                <Space orientation="vertical" size={8} className="full-width">
                  {definition.models.map((model, index) => (
                    <div key={model.provider_model_id} className="provider-model-summary">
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

  if (isModelDefinition(definition)) {
    return (
      <Descriptions
        size="small"
        column={{ xs: 1, md: 3 }}
        items={[
          {
            key: 'capabilities',
            label: '能力',
            children: definition.capabilities.join('、') || '—',
          },
          {
            key: 'max_context_tokens',
            label: '最大上下文 Token',
            children: definition.max_context_tokens,
          },
          {
            key: 'max_request_bytes',
            label: '最大请求字节数',
            children: definition.max_request_bytes,
          },
        ]}
      />
    );
  }

  if (isRouteDefinition(definition)) {
    return (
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
            key: 'candidates',
            label: 'Provider 候选（按顺序）',
            children:
              definition.candidates.length > 0 ? (
                <Space orientation="vertical" size={4}>
                  {definition.candidates.map((candidate, index) => (
                    <span key={`${candidate.provider_id}-${index}`}>
                      {index + 1}. {candidate.provider_id} · 上游模型{' '}
                      {candidate.provider_model_id ?? '未绑定'}（权重{' '}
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
    );
  }

  return <Alert type="warning" showIcon title="无法识别此版本定义" />;
}

function DiffContent({ query }: { query: DiffQueryState }) {
  if (query.isPending) {
    return (
      <Space orientation="vertical" align="center" className="full-width">
        <Spin aria-label="正在加载版本差异" />
        <Typography.Text type="secondary">正在加载版本差异…</Typography.Text>
      </Space>
    );
  }

  if (query.isError) {
    return (
      <ApiErrorState
        title="无法加载版本差异"
        error={query.error}
        onRetry={() => void query.refetch()}
      />
    );
  }

  const diff = query.data;
  if (!diff || diff.changes.length === 0) {
    return <Empty description="两个版本之间没有差异" />;
  }

  return (
    <Space orientation="vertical" size="middle" className="full-width">
      <Descriptions
        size="small"
        column={2}
        items={[
          {
            key: 'from',
            label: 'From',
            children: versionLabel(diff.from_version),
          },
          {
            key: 'to',
            label: 'To',
            children: versionLabel(diff.to_version),
          },
        ]}
      />
      <Table<AssetDiff['changes'][number]>
        rowKey={(change) => change.field}
        columns={[
          { title: '字段（field）', dataIndex: 'field', key: 'field' },
          {
            title: '变更前（before）',
            dataIndex: 'before',
            key: 'before',
            render: (value?: string | null) => value ?? '—',
          },
          {
            title: '变更后（after）',
            dataIndex: 'after',
            key: 'after',
            render: (value?: string | null) => value ?? '—',
          },
        ]}
        dataSource={diff.changes}
        pagination={false}
        scroll={{ x: 720 }}
      />
    </Space>
  );
}

function publishImpact(kind: AssetKind, version: number) {
  const common = `发布后 v${version} 成为当前版本，并生成新的全局 release；本实例按通知与周期机制刷新快照，不代表所有节点已经收敛。`;
  if (kind === 'model') {
    return `${common} 依赖此模型的已启用路由将在快照刷新后解析到新模型版本。`;
  }
  if (kind === 'provider') {
    return `${common} 引用此 Provider 的路由候选将在快照刷新后使用新协议、固定 Base URL 与 credential_ref；不会展示或修改真实凭证。`;
  }
  return `${common} 数据面将在快照刷新后按此版本的候选顺序与权重分流；若存在同模型重复启用路由，后端会拒绝发布。`;
}

function disableImpact(kind: AssetKind, version: number) {
  const common = `禁用当前已发布 v${version} 会生成新的全局 release，不删除历史版本，也不修改版本定义；快照刷新前不宣称已在所有节点生效。`;
  if (kind === 'model') {
    return `${common} 刷新后，此模型及其关联路由不可用。`;
  }
  if (kind === 'provider') {
    return `${common} 刷新后，引用此 Provider 的候选被移除且不重整剩余权重；没有剩余候选时，相关路由不可用。`;
  }
  return `${common} 刷新后，此路由不再参与数据面解析。`;
}

function AssetDetailContent({ kind, id }: { kind: AssetKind; id: string }) {
  const { user } = useSession();
  const queryClient = useQueryClient();
  const { data, isPending, isError, error, refetch } = useAssetQuery(kind, id);
  const [viewDiffVersion, setViewDiffVersion] = useState<number | null>(null);
  const [pendingAction, setPendingAction] = useState<PendingAction | null>(null);
  const [formVersion, setFormVersion] = useState<AssetVersion | null>(null);
  const [success, setSuccess] = useState<SuccessState | null>(null);
  const submittingRef = useRef(false);
  const isAdmin = user.roles.includes('platform_admin');

  const mutation = useMutation({
    mutationFn: ({ action, version }: PendingAction) =>
      mutateAssetVersionRequest(kind, id, action, version.version),
    retry: false,
    onSuccess: async (response, variables) => {
      queryClient.setQueryData(
        assetDetailQueryKey(kind, id),
        response.asset,
      );
      setSuccess({
        action: variables.action,
        version: variables.version.version,
        changed: response.changed,
        releaseVersion: response.release_version,
      });
      setPendingAction(null);
      await invalidateAssetQueries(queryClient, kind, id);
    },
    onSettled: () => {
      submittingRef.current = false;
    },
  });

  const versions = data
    ? [...data.versions].sort((left, right) => left.version - right.version)
    : [];
  const viewComparison =
    data && viewDiffVersion != null
      ? previousComparison(versions, viewDiffVersion)
      : null;
  const viewDiffQuery = useAssetDiffQuery(
    kind,
    id,
    viewComparison?.fromVersion,
    viewComparison?.toVersion,
    viewComparison !== null,
  );
  const requiresActionDiff =
    pendingAction?.action === 'publish' || pendingAction?.action === 'disable';
  const pendingComparison =
    data && pendingAction && requiresActionDiff
      ? actionComparison(data, versions, pendingAction)
      : null;
  const actionDiffQuery = useAssetDiffQuery(
    kind,
    id,
    pendingComparison?.fromVersion,
    pendingComparison?.toVersion,
    pendingComparison !== null,
  );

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
  const openVersion = versions.find((version) => version.state !== 'published');
  const currentVersion = versions.find(
    (version) => version.version === asset.current_version,
  );
  const disabled = asset.disabled_at != null;
  const status: AssetStatus = disabled
    ? 'disabled'
    : openVersion
      ? openVersion.state
      : currentVersion
        ? 'published'
        : 'draft';
  const statusColor =
    status === 'disabled' ? 'red' : status === 'published' ? 'green' : 'default';

  const openConfirmation = (
    action: AssetVersionAction,
    version: AssetVersion,
  ) => {
    mutation.reset();
    setSuccess(null);
    setPendingAction({ action, version });
  };

  const closeConfirmation = () => {
    if (mutation.isPending) return;
    mutation.reset();
    setPendingAction(null);
  };

  const confirmAction = () => {
    if (!pendingAction || mutation.isPending || submittingRef.current) return;
    if (
      requiresActionDiff &&
      (actionDiffQuery.isPending || actionDiffQuery.isError || !actionDiffQuery.data)
    ) {
      return;
    }
    submittingRef.current = true;
    mutation.mutate(pendingAction);
  };

  const columns: TableProps<AssetVersion>['columns'] = [
    {
      title: '版本',
      key: 'version',
      width: 130,
      render: (_, version) => (
        <Space wrap size={4}>
          <strong>v{version.version}</strong>
          {version.version === asset.current_version ? (
            <Tag color="green">当前</Tag>
          ) : null}
          {version.state === 'published' ? <Tag>只读</Tag> : null}
        </Space>
      ),
    },
    {
      title: '状态',
      key: 'state',
      width: 110,
      render: (_, version) => (
        <Tag color={reviewStateColors[version.state]}>
          {reviewStateLabels[version.state]}
        </Tag>
      ),
    },
    {
      title: '发布人 / 时间',
      key: 'published',
      render: (_, version) => (
        <ActorTime actor={version.published_by} at={version.published_at} />
      ),
    },
    {
      title: '操作',
      key: 'actions',
      width: 310,
      render: (_, version) => (
        <Space wrap size={4}>
          <Button
            size="small"
            aria-label={`查看 v${version.version} 差异`}
            onClick={() => setViewDiffVersion(version.version)}
          >
            查看差异
          </Button>
          {isAdmin && version.state === 'draft' ? (
            <>
              <Button
                size="small"
                aria-label={`编辑 v${version.version}`}
                onClick={() => {
                  setSuccess(null);
                  setFormVersion(version);
                }}
              >
                编辑
              </Button>
              <Button
                size="small"
                type="primary"
                aria-label={`发布 v${version.version}`}
                onClick={() => openConfirmation('publish', version)}
              >
                发布历史草稿
              </Button>
            </>
          ) : null}
          {isAdmin && version.state === 'published' && !openVersion ? (
            <Button
              size="small"
              aria-label={`编辑 v${version.version} 并发布新版本`}
              onClick={() => {
                setSuccess(null);
                setFormVersion(version);
              }}
            >
              编辑并发布新版本
            </Button>
          ) : null}
          {isAdmin && version.state === 'published' && openVersion ? (
            <Typography.Text type="secondary">
              已有开放版本，不能再复制
            </Typography.Text>
          ) : null}
          {isAdmin &&
          version.state === 'published' &&
          version.version === asset.current_version &&
          !disabled ? (
            <Button
              size="small"
              danger
              aria-label={`禁用资产 v${version.version}`}
              onClick={() => openConfirmation('disable', version)}
            >
              禁用资产
            </Button>
          ) : null}
        </Space>
      ),
    },
  ];

  const actionDiffBlocked =
    requiresActionDiff &&
    (actionDiffQuery.isPending || actionDiffQuery.isError || !actionDiffQuery.data);
  const unknownOutcome =
    mutation.error != null &&
    (!(mutation.error instanceof ApiError) || mutation.error.status === 503);

  return (
    <div className="detail-page">
      <Space orientation="vertical" size="middle" className="full-width">
        <Link to={`/admin/assets?tab=${kind}`}>← 返回资产列表</Link>

        {!isAdmin ? (
          <Alert
            type="info"
            showIcon
            title="当前为只读模式"
            description="只有 platform_admin 可以编辑或执行版本工作流；写操作仍由后端最终授权。"
          />
        ) : null}
        {disabled ? (
          <Alert
            type="warning"
            showIcon
            title="资产已禁用"
            description="历史版本仍保留且已发布内容不可变；编辑并发布会创建恢复版本并重新启用资产。"
          />
        ) : null}
        {isAdmin && currentVersion ? (
          <Alert
            type="info"
            showIcon
            title="已发布版本为只读不可变版本"
            description="已发布版本不能原地编辑；点击“编辑并发布新版本”会在一个事务中创建并发布新版本。"
          />
        ) : null}
        {success ? (
          <Alert
            type="success"
            showIcon
            title={`${actionLabels[success.action]}：后端已确认`}
            description={
              <Space orientation="vertical" size={4}>
                <span>
                  {success.changed
                    ? `v${success.version} 的状态变更已由后端提交。`
                    : `v${success.version} 已处于目标状态，本次未创建新的资产版本或 release。`}
                </span>
                {success.releaseVersion != null ? (
                  <span>后端返回 release_version：{success.releaseVersion}</span>
                ) : null}
                {success.changed ? (
                  success.action === 'publish' || success.action === 'disable' ? (
                    <span>
                      发布/禁用审计已同事务写入。快照按现有机制刷新，不代表所有节点已经收敛。
                    </span>
                  ) : (
                    <span>审计已同事务写入。</span>
                  )
                ) : (
                  <span>本次为幂等确认，未写入新的变更审计。</span>
                )}
              </Space>
            }
          />
        ) : null}

        <Card
          title={`${config.title}：${asset.name}`}
          extra={
            <Space wrap>
              <Tag color={statusColor}>{assetStatusLabels[status]}</Tag>
              {!isAdmin ? <Tag>只读</Tag> : null}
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
                key: 'current_version',
                label: '当前发布版本',
                children: versionLabel(asset.current_version),
              },
              {
                key: 'open_version',
                label: '开放版本',
                children: openVersion ? versionLabel(openVersion.version) : '无',
              },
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

        <Card title={`全部版本（${versions.length}）`}>
          <Table<AssetVersion>
            rowKey="version"
            columns={columns}
            dataSource={versions}
            pagination={false}
            scroll={{ x: 1200 }}
            expandable={{
              defaultExpandAllRows: true,
              expandedRowRender: (version) => (
                <Card size="small" type="inner" title={`v${version.version} 定义`}>
                  <VersionDefinition version={version} />
                </Card>
              ),
            }}
          />
        </Card>
      </Space>

      <Modal
        open={viewComparison !== null}
        title={
          viewComparison
            ? `版本差异：${versionLabel(viewComparison.fromVersion)} → ${versionLabel(viewComparison.toVersion)}`
            : '版本差异'
        }
        footer={null}
        width={960}
        onCancel={() => setViewDiffVersion(null)}
      >
        {viewComparison ? (
          <DiffContent query={viewDiffQuery} />
        ) : null}
      </Modal>

      <Modal
        open={pendingAction !== null}
        title={pendingAction ? `确认${actionLabels[pendingAction.action]}` : '确认操作'}
        okText={pendingAction ? `确认${actionLabels[pendingAction.action]}` : '确认'}
        cancelText="取消"
        confirmLoading={mutation.isPending}
        closable={!mutation.isPending}
        mask={{ closable: !mutation.isPending }}
        cancelButtonProps={{ disabled: mutation.isPending }}
        okButtonProps={{
          danger: pendingAction?.action === 'disable',
          disabled: mutation.isPending || actionDiffBlocked,
        }}
        width={requiresActionDiff ? 960 : 640}
        onCancel={closeConfirmation}
        onOk={confirmAction}
      >
        {pendingAction ? (
          <Space orientation="vertical" size="middle" className="full-width">
            {mutation.error ? (
              <Alert
                type="error"
                showIcon
                title={`${actionLabels[pendingAction.action]}失败`}
                description={
                  <Space orientation="vertical" size={4}>
                    <span>{getErrorMessage(mutation.error)}</span>
                    <span>未自动重试写操作；确认弹窗已保留。</span>
                    {unknownOutcome ? (
                      <span>
                        网络失败或 503 的结果可能未知，请先刷新详情并核对审计，不要盲目重试。
                      </span>
                    ) : null}
                  </Space>
                }
              />
            ) : null}
            <Alert
              type="info"
              showIcon
              title="审计说明"
              description="发布和禁用操作均记录 actor、request_id、资产版本和结构化差异；不再设置独立人工审核状态。"
            />
            {pendingAction.action === 'publish' ? (
              <Alert
                type="warning"
                showIcon
                title="发布影响"
                description={publishImpact(kind, pendingAction.version.version)}
              />
            ) : null}
            {pendingAction.action === 'disable' ? (
              <Alert
                type="warning"
                showIcon
                title="禁用影响"
                description={disableImpact(kind, pendingAction.version.version)}
              />
            ) : null}
            {requiresActionDiff && pendingComparison ? (
              <Card size="small" title="确认差异">
                <DiffContent query={actionDiffQuery} />
              </Card>
            ) : (
              <Typography.Text>
                将对 {asset.name} 的 v{pendingAction.version.version} 执行
                {actionLabels[pendingAction.action]}，请确认。
              </Typography.Text>
            )}
          </Space>
        ) : null}
      </Modal>

      {isAdmin && formVersion ? (
        <AssetFormModal
          kind={kind}
          open
          mode="edit"
          asset={asset}
          version={formVersion}
          onClose={() => setFormVersion(null)}
          onSuccess={() => {
            setFormVersion(null);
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
