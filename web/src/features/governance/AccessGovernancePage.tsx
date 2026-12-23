import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  Empty,
  Flex,
  Input,
  Modal,
  Select,
  Space,
  Switch,
  Tag,
  Typography,
} from 'antd';
import { useState } from 'react';
import { getErrorMessage } from '../../shared/api/errors';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { useAllModelsQuery } from '../assets/queries';
import type { AssetSummary } from '../assets/types';
import { useSession } from '../auth/session-context';
import { TenantScopeSelect } from '../tenant-scope/TenantScopeSelect';
import { useTenantScope } from '../tenant-scope/useTenantScope';
import {
  createGroup,
  replaceGroupModels,
  setScopedTenantApiKeyPolicy,
  setTenantApiKeyPolicy,
} from './api';
import {
  groupsQueryKeyFor,
  scopedTenantApiKeyPolicyQueryKey,
  tenantApiKeyPolicyQueryKey,
  useGroupsQuery,
  useScopedTenantApiKeyPolicyQuery,
  useTenantApiKeyPolicyQuery,
} from './queries';
import type { Group, GroupListResponse } from './types';
import { apiKeyPolicyRule } from './policy';
import { GroupRouteCoverage } from './GroupRouteCoverage';

interface GroupDraft {
  base: Group;
  modelIds: string[];
}

interface SaveGroupVariables {
  groupId: string;
  modelIds: string[];
}

function modelLabel(model: AssetSummary) {
  const name = model.display_name || model.name;
  return model.status === 'disabled' ? `${name}（已禁用）` : name;
}

export function AccessGovernancePage() {
  const scope = useTenantScope();
  const tenantLabel = scope.tenantId
    ? (scope.selectedTenant
        ? `${scope.selectedTenant.name}（${scope.selectedTenant.slug}）`
        : scope.tenantId)
    : undefined;

  return (
    <Space orientation="vertical" size="middle" className="full-width">
      <Typography.Title level={3}>访问治理</Typography.Title>
      <TenantScopeSelect />

      <AccessGovernanceScopeContent
        key={scope.scopeKey}
        tenantId={scope.tenantId}
        tenantLabel={tenantLabel}
      />
    </Space>
  );
}

interface AccessGovernanceScopeContentProps {
  tenantId?: string;
  tenantLabel?: string;
}

function AccessGovernanceScopeContent({
  tenantId,
  tenantLabel,
}: AccessGovernanceScopeContentProps) {
  const { user } = useSession();
  const canWrite = user.roles.includes('platform_admin');
  const queryClient = useQueryClient();
  const legacyTenantPolicy = useTenantApiKeyPolicyQuery(
    tenantId === undefined,
  );
  const scopedTenantPolicy = useScopedTenantApiKeyPolicyQuery(
    tenantId ?? '',
    tenantId !== undefined,
  );
  const tenantPolicy =
    tenantId === undefined ? legacyTenantPolicy : scopedTenantPolicy;
  const groups = useGroupsQuery(canWrite, tenantId);
  const models = useAllModelsQuery(canWrite, tenantId);
  const [confirmDisable, setConfirmDisable] = useState(false);
  const [drafts, setDrafts] = useState<Record<string, GroupDraft>>({});
  const [savedGroupId, setSavedGroupId] = useState<string | null>(null);
  const [createName, setCreateName] = useState('');
  const [createdGroupName, setCreatedGroupName] = useState<string | null>(null);

  const tenantPolicyCacheKey =
    tenantId === undefined
      ? tenantApiKeyPolicyQueryKey
      : scopedTenantApiKeyPolicyQueryKey(tenantId);

  const tenantMutation = useMutation({
    mutationFn: (enabled: boolean) =>
      tenantId === undefined
        ? setTenantApiKeyPolicy(enabled)
        : setScopedTenantApiKeyPolicy(tenantId, enabled),
    retry: false,
    onSuccess: (policy) => {
      queryClient.setQueryData(tenantPolicyCacheKey, policy);
      setConfirmDisable(false);
    },
  });

  const groupMutation = useMutation({
    mutationFn: ({ groupId, modelIds }: SaveGroupVariables) =>
      replaceGroupModels(groupId, modelIds),
    retry: false,
    onSuccess: (savedGroup) => {
      queryClient.setQueryData<GroupListResponse>(
        groupsQueryKeyFor(tenantId),
        (current) =>
          current
            ? {
                ...current,
                items: current.items.map((group) =>
                  group.id === savedGroup.id ? savedGroup : group,
                ),
              }
            : current,
      );
      setDrafts((current) => {
        const next = { ...current };
        delete next[savedGroup.id];
        return next;
      });
      setSavedGroupId(savedGroup.id);
    },
  });

  const createGroupMutation = useMutation({
    mutationFn: (name: string) => createGroup(name, tenantId),
    retry: false,
    onSuccess: async (created) => {
      setCreateName('');
      setCreatedGroupName(created.name);
      await queryClient.invalidateQueries({
        queryKey: groupsQueryKeyFor(tenantId),
      });
    },
  });

  const trimmedCreateName = createName.trim();
  const createNameInvalid =
    trimmedCreateName.length === 0 || trimmedCreateName.length > 100;

  const modelById = new Map(
    (models.data?.items ?? []).map((model) => [model.id, model]),
  );
  const currentModelLabel = (modelId: string) => {
    const model = modelById.get(modelId);
    return model ? modelLabel(model) : `${modelId}（目录中不存在）`;
  };

  const optionsFor = (selected: string[]) => [
    ...(models.data?.items ?? []).map((model) => ({
      value: model.id,
      label: modelLabel(model),
    })),
    ...selected
      .filter((modelId) => !modelById.has(modelId))
      .map((modelId) => ({
        value: modelId,
        label: currentModelLabel(modelId),
      })),
  ];

  return (
    <>
      <Card
        title="租户访问密钥策略"
        extra={
          tenantId ? (
            <Tag color="blue">目标租户：{tenantLabel ?? tenantId}</Tag>
          ) : (
            <Tag>默认租户（default）</Tag>
          )
        }
      >
        {tenantPolicy.isPending ? (
          <Card loading />
        ) : tenantPolicy.isError ? (
          <ApiErrorState
            title="无法加载租户访问密钥策略"
            error={tenantPolicy.error}
            onRetry={() => void tenantPolicy.refetch()}
          />
        ) : (
          <Space orientation="vertical" size="middle" className="full-width">
            <Alert type="info" showIcon title={apiKeyPolicyRule} />
            {!canWrite ? (
              <Alert
                type="info"
                showIcon
                title="当前为只读模式"
                description="只有 platform_admin 可以修改策略；后端仍是最终授权边界。"
              />
            ) : null}
            {tenantMutation.error ? (
              <Alert
                type="error"
                showIcon
                title="租户策略更新失败"
                description={getErrorMessage(tenantMutation.error)}
              />
            ) : null}
            {tenantMutation.isSuccess ? (
              <Alert
                type="success"
                showIcon
                title="租户策略已由后端确认更新"
              />
            ) : null}
            <Flex justify="space-between" align="center" gap="middle" wrap>
              <Typography.Text strong>允许租户用户创建 API Key</Typography.Text>
              {canWrite ? (
                <Switch
                  aria-label="租户 API Key 策略"
                  checked={tenantPolicy.data.enabled}
                  loading={tenantMutation.isPending}
                  checkedChildren="开启"
                  unCheckedChildren="关闭"
                  onChange={(enabled) => {
                    tenantMutation.reset();
                    if (enabled) {
                      tenantMutation.mutate(true);
                    } else {
                      setConfirmDisable(true);
                    }
                  }}
                />
              ) : (
                <Tag color={tenantPolicy.data.enabled ? 'green' : 'default'}>
                  {tenantPolicy.data.enabled ? '已开启' : '已关闭'}
                </Tag>
              )}
            </Flex>
          </Space>
        )}
      </Card>

      <Card title="用户组模型授权">
        {!canWrite ? (
          <Alert
            type="info"
            showIcon
            title="当前角色不能查看用户组模型授权"
            description="该目录仅向 platform_admin 开放；当前页面只提供租户策略的只读状态，不会发起用户组、模型目录或路由列表请求。"
          />
        ) : groups.isPending || models.isPending ? (
          <Card loading />
        ) : groups.isError ? (
          <ApiErrorState
            title="无法加载用户组"
            error={groups.error}
            onRetry={() => void groups.refetch()}
          />
        ) : models.isError ? (
          <ApiErrorState
            title="无法加载逻辑模型选项"
            error={models.error}
            onRetry={() => void models.refetch()}
          />
        ) : (
          <Space orientation="vertical" size="middle" className="full-width">
            <Card size="small" title="新建本地组">
              <Space orientation="vertical" size="small" className="full-width">
                <Typography.Text type="secondary">
                  在{tenantLabel ? `当前范围「${tenantLabel}」` : '默认租户（default）'}下创建本地用户组，创建后可继续配置模型授权。
                </Typography.Text>
                <Flex gap="small" wrap>
                  <Input
                    aria-label="新建用户组名称"
                    placeholder="例如：研发一组"
                    value={createName}
                    maxLength={120}
                    onChange={(event) => {
                      setCreateName(event.target.value);
                      if (createGroupMutation.error) {
                        createGroupMutation.reset();
                      }
                    }}
                    style={{ maxWidth: 360 }}
                  />
                  <Button
                    type="primary"
                    disabled={createNameInvalid}
                    loading={createGroupMutation.isPending}
                    onClick={() => {
                      if (createNameInvalid) return;
                      createGroupMutation.mutate(trimmedCreateName);
                    }}
                  >
                    创建用户组
                  </Button>
                </Flex>
                {createGroupMutation.error ? (
                  <Alert
                    type="error"
                    showIcon
                    title="创建用户组失败"
                    description={getErrorMessage(createGroupMutation.error)}
                  />
                ) : null}
                {createdGroupName ? (
                  <Alert
                    type="success"
                    showIcon
                    title={`用户组「${createdGroupName}」已创建`}
                  />
                ) : null}
              </Space>
            </Card>
            {groups.data.items.length === 0 ? (
              <Empty
                image={Empty.PRESENTED_IMAGE_SIMPLE}
                description="暂无用户组，无需配置模型授权"
              />
            ) : (
              <Space orientation="vertical" size="middle" className="full-width">
                <Typography.Text type="secondary">
                  保存会全量替换该组的模型授权。禁用模型仍保留在选项中，避免旧授权因不可见而被意外移除。
                </Typography.Text>
                {models.data.items.length === 0 ? (
                  <Alert
                    type="warning"
                    showIcon
                    title="暂无逻辑模型，可查看已有授权，但不能新增模型授权"
                  />
                ) : null}
                {groups.data.items.map((group) => {
                  const draft = drafts[group.id];
                  const selected =
                    draft?.base === group ? draft.modelIds : group.model_ids;
                  const unknownModelIds = group.model_ids.filter(
                    (modelId) => !modelById.has(modelId),
                  );
                  const failed =
                    groupMutation.error &&
                    groupMutation.variables?.groupId === group.id;
                  return (
                    <Card key={group.id} size="small" title={group.name}>
                      <Space
                        orientation="vertical"
                        size="small"
                        className="full-width"
                      >
                        <Typography.Text>
                          当前授权：
                          {group.model_ids.length > 0
                            ? group.model_ids.map(currentModelLabel).join('、')
                            : '无（默认拒绝）'}
                        </Typography.Text>
                        <GroupRouteCoverage
                          groupId={group.id}
                          groupName={group.name}
                          modelIds={group.model_ids}
                          resolveModelLabel={currentModelLabel}
                          enabled={canWrite}
                          tenantId={tenantId}
                        />
                        {unknownModelIds.length > 0 ? (
                          <Alert
                            type="warning"
                            showIcon
                            title="存在目录外的历史模型授权"
                            description="服务端会默认拒绝仍包含未知模型 ID 的全量保存。请核对并显式移除这些历史授权后再保存；禁用模型不受此限制。"
                          />
                        ) : null}
                        {failed ? (
                          <Alert
                            type="error"
                            showIcon
                            title={`${group.name} 授权保存失败，草稿已保留`}
                            description={getErrorMessage(groupMutation.error)}
                          />
                        ) : null}
                        {savedGroupId === group.id ? (
                          <Alert
                            type="success"
                            showIcon
                            title={`${group.name} 授权已由后端确认更新`}
                          />
                        ) : null}
                        {canWrite ? (
                          <Flex gap="small" align="flex-start" wrap>
                            <Select
                              mode="multiple"
                              aria-label={`编辑 ${group.name} 模型授权`}
                              value={selected}
                              options={optionsFor(selected)}
                              placeholder="选择逻辑模型；留空表示不授权"
                              className="full-width"
                              onChange={(modelIds: string[]) => {
                                setSavedGroupId(null);
                                groupMutation.reset();
                                setDrafts((current) => ({
                                  ...current,
                                  [group.id]: { base: group, modelIds },
                                }));
                              }}
                            />
                            <Button
                              type="primary"
                              loading={
                                groupMutation.isPending &&
                                groupMutation.variables?.groupId === group.id
                              }
                              disabled={groupMutation.isPending}
                              onClick={() => {
                                setSavedGroupId(null);
                                groupMutation.mutate({
                                  groupId: group.id,
                                  modelIds: selected,
                                });
                              }}
                            >
                              保存 {group.name} 授权
                            </Button>
                          </Flex>
                        ) : null}
                      </Space>
                    </Card>
                  );
                })}
              </Space>
            )}
          </Space>
        )}
      </Card>

      <Modal
        open={confirmDisable}
        title="确认关闭租户访问密钥策略"
        okText="确认关闭"
        cancelText="取消"
        confirmLoading={tenantMutation.isPending}
        closable={!tenantMutation.isPending}
        mask={{ closable: !tenantMutation.isPending }}
        cancelButtonProps={{ disabled: tenantMutation.isPending }}
        okButtonProps={{ danger: true }}
        onCancel={() => {
          if (!tenantMutation.isPending) setConfirmDisable(false);
        }}
        onOk={() => {
          if (!tenantMutation.isPending) tenantMutation.mutate(false);
        }}
      >
        <Alert
          type="warning"
          showIcon
          title="关闭影响"
          description={apiKeyPolicyRule}
        />
      </Modal>
    </>
  );
}
