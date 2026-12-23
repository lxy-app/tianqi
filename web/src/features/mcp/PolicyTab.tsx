import { useRef, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  Descriptions,
  Empty,
  Select,
  Space,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { getErrorMessage } from '../../shared/api/errors';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { useGroupsQuery } from '../governance/queries';
import { publishMcpPolicy } from './api';
import {
  policyActionLabels,
  policyActionOptions,
  policyEffectLabels,
  policyEffectOptions,
} from './config';
import {
  policyRuleValidationError,
  toPolicyRule,
  toPolicyRuleDraft,
  toolVersionChoices,
  toolVersionLabel,
} from './form';
import type { PolicyRuleDraft } from './form';
import {
  mcpCurrentPolicyQueryKey,
  useMcpPolicyQuery,
  useMcpServicesQuery,
  useMcpToolsQuery,
} from './queries';
import type {
  McpCurrentPolicy,
  McpPolicyRelease,
  PublishMcpPolicyRequest,
} from './types';

interface PolicyTabProps {
  canWrite: boolean;
  tenantId?: string;
}

interface SelectOption {
  value: string;
  label: string;
}

interface PolicyDraft {
  releaseId: string | null;
  rules: PolicyRuleDraft[];
}

function withCurrentOption(
  options: SelectOption[],
  value: string | null | undefined,
  fallback: (id: string) => string,
): SelectOption[] {
  if (!value || options.some((option) => option.value === value)) {
    return options;
  }
  return [...options, { value, label: fallback(value) }];
}

function releaseRules(release: McpPolicyRelease | null): PolicyRuleDraft[] {
  return (release?.rules ?? []).map((rule, index) =>
    toPolicyRuleDraft(rule, `rule-${index}`),
  );
}

export function PolicyTab({ canWrite, tenantId }: PolicyTabProps) {
  const queryClient = useQueryClient();
  const policyQuery = useMcpPolicyQuery(tenantId);
  const groupsQuery = useGroupsQuery(canWrite, tenantId);
  const servicesQuery = useMcpServicesQuery(tenantId);
  const toolsQuery = useMcpToolsQuery(tenantId);
  const [draft, setDraft] = useState<PolicyDraft | null>(null);
  const [formError, setFormError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const nextRuleKey = useRef(0);
  const mutation = useMutation({
    mutationFn: (body: PublishMcpPolicyRequest) =>
      publishMcpPolicy(body, tenantId),
    retry: false,
    onSuccess: (response, variables) => {
      queryClient.setQueryData<McpCurrentPolicy>(
        mcpCurrentPolicyQueryKey(tenantId),
        response,
      );
      setDraft(null);
      setFormError(null);
      setNotice(
        `策略 Release v${response.release?.version ?? '?'} 已发布，共 ${variables.rules.length} 条规则。`,
      );
    },
  });

  if (policyQuery.isPending) {
    return (
      <Card loading title="MCP 授权策略">
        <p>正在加载当前策略。</p>
      </Card>
    );
  }

  if (policyQuery.isError) {
    return (
      <ApiErrorState
        title="无法加载 MCP 授权策略"
        error={policyQuery.error}
        onRetry={() => void policyQuery.refetch()}
      />
    );
  }

  const release = policyQuery.data.release ?? null;
  const releaseId = release?.id ?? null;
  const baseRows = releaseRules(release);
  const activeDraft = draft?.releaseId === releaseId ? draft : null;
  const rows = activeDraft?.rules ?? baseRows;
  const services = servicesQuery.data?.items ?? [];
  const tools = toolsQuery.data?.items ?? [];
  const groups = groupsQuery.data?.items ?? [];
  const serviceOptions: SelectOption[] = services.map((service) => ({
    value: service.id,
    label: service.name,
  }));
  const groupOptions: SelectOption[] = groups.map((group) => ({
    value: group.id,
    label: group.name,
  }));
  const versionOptions: SelectOption[] = toolVersionChoices(tools).map(
    (choice) => ({ value: choice.value, label: choice.label }),
  );
  const groupLabel = (id: string) =>
    groups.find((group) => group.id === id)?.name ?? `用户组 ${id}`;
  const serviceLabel = (id: string) =>
    services.find((service) => service.id === id)?.name ?? id;
  const versionLabel = (id: string) => toolVersionLabel(tools, id);

  const updateRows = (
    updater: (current: PolicyRuleDraft[]) => PolicyRuleDraft[],
  ) => {
    setDraft((current) => {
      const base =
        current && current.releaseId === releaseId
          ? current
          : { releaseId, rules: baseRows };
      return { ...base, rules: updater(base.rules) };
    });
    setFormError(null);
    setNotice(null);
  };

  const editorOptionsPending =
    canWrite &&
    (groupsQuery.isPending ||
      servicesQuery.isPending ||
      toolsQuery.isPending);
  const editorOptionsError =
    canWrite &&
    (groupsQuery.isError || servicesQuery.isError || toolsQuery.isError);

  const readOnlyColumns: TableProps<PolicyRuleDraft>['columns'] = [
    {
      title: '用户组',
      dataIndex: 'group_id',
      key: 'group_id',
      render: (id: string) => groupLabel(id),
    },
    {
      title: '服务',
      dataIndex: 'service_id',
      key: 'service_id',
      render: (id: string) => serviceLabel(id),
    },
    {
      title: '动作',
      dataIndex: 'action',
      key: 'action',
      render: (action: PolicyRuleDraft['action']) =>
        `${policyActionLabels[action]}（${action}）`,
    },
    {
      title: '工具版本',
      dataIndex: 'tool_version_id',
      key: 'tool_version_id',
      render: (id: string | null | undefined, rule) =>
        rule.action === 'service.use' || !id ? '—' : versionLabel(id),
    },
    {
      title: '效果',
      dataIndex: 'effect',
      key: 'effect',
      width: 100,
      render: (effect: PolicyRuleDraft['effect']) => (
        <Tag color={effect === 'allow' ? 'green' : 'red'}>
          {policyEffectLabels[effect]}
        </Tag>
      ),
    },
  ];

  const editorColumns: TableProps<PolicyRuleDraft>['columns'] = [
    {
      title: '用户组',
      key: 'group_id',
      width: 190,
      render: (_: unknown, rule, index) => (
        <Select
          aria-label={`规则 ${index + 1} 用户组`}
          showSearch
          optionFilterProp="label"
          placeholder="选择用户组"
          value={rule.group_id || undefined}
          options={withCurrentOption(
            groupOptions,
            rule.group_id,
            (id) => `用户组 ${id}（目录中不存在）`,
          )}
          onChange={(value: string) => {
            updateRows((current) =>
              current.map((item) =>
                item.key === rule.key ? { ...item, group_id: value } : item,
              ),
            );
          }}
          style={{ width: '100%' }}
        />
      ),
    },
    {
      title: '服务',
      key: 'service_id',
      width: 190,
      render: (_: unknown, rule, index) => (
        <Select
          aria-label={`规则 ${index + 1} 服务`}
          showSearch
          optionFilterProp="label"
          placeholder="选择服务"
          value={rule.service_id || undefined}
          options={withCurrentOption(
            serviceOptions,
            rule.service_id,
            (id) => `${id}（服务不存在）`,
          )}
          onChange={(value: string) => {
            updateRows((current) =>
              current.map((item) =>
                item.key === rule.key ? { ...item, service_id: value } : item,
              ),
            );
          }}
          style={{ width: '100%' }}
        />
      ),
    },
    {
      title: '动作',
      key: 'action',
      width: 200,
      render: (_: unknown, rule, index) => (
        <Select
          aria-label={`规则 ${index + 1} 动作`}
          value={rule.action}
          options={policyActionOptions}
          onChange={(value: PolicyRuleDraft['action']) => {
            updateRows((current) =>
              current.map((item) =>
                item.key === rule.key
                  ? {
                      ...item,
                      action: value,
                      tool_version_id:
                        value === 'service.use' ? null : item.tool_version_id,
                    }
                  : item,
              ),
            );
          }}
          style={{ width: '100%' }}
        />
      ),
    },
    {
      title: '工具版本',
      key: 'tool_version_id',
      width: 250,
      render: (_: unknown, rule, index) => (
        <Select
          aria-label={`规则 ${index + 1} 工具版本`}
          showSearch
          optionFilterProp="label"
          placeholder={
            rule.action === 'service.use' ? 'service.use 不需要' : '选择工具版本'
          }
          disabled={rule.action === 'service.use'}
          value={
            rule.action === 'service.use'
              ? undefined
              : (rule.tool_version_id ?? undefined)
          }
          options={withCurrentOption(
            versionOptions,
            rule.tool_version_id,
            (id) => `${id}（工具版本不存在）`,
          )}
          onChange={(value: string) => {
            updateRows((current) =>
              current.map((item) =>
                item.key === rule.key
                  ? { ...item, tool_version_id: value }
                  : item,
              ),
            );
          }}
          style={{ width: '100%' }}
        />
      ),
    },
    {
      title: '效果',
      key: 'effect',
      width: 110,
      render: (_: unknown, rule, index) => (
        <Select
          aria-label={`规则 ${index + 1} 效果`}
          value={rule.effect}
          options={policyEffectOptions}
          onChange={(value: PolicyRuleDraft['effect']) => {
            updateRows((current) =>
              current.map((item) =>
                item.key === rule.key ? { ...item, effect: value } : item,
              ),
            );
          }}
          style={{ width: '100%' }}
        />
      ),
    },
    {
      title: '操作',
      key: 'remove',
      width: 80,
      render: (_: unknown, rule, index) => (
        <Button
          size="small"
          type="link"
          aria-label={`移除规则 ${index + 1}`}
          onClick={() =>
            updateRows((current) =>
              current.filter((item) => item.key !== rule.key),
            )
          }
        >
          移除
        </Button>
      ),
    },
  ];

  return (
    <Space orientation="vertical" size="middle" className="full-width">
      {notice ? (
        <Alert
          type="success"
          showIcon
          closable
          title={notice}
          onClose={() => setNotice(null)}
        />
      ) : null}
      <Alert
        type="info"
        showIcon
        title="默认拒绝与工具版本边界"
        description="没有当前策略或没有匹配允许规则时拒绝；显式拒绝优先。service.use 单独控制服务访问，tool.discover 控制 tools/list 可见性，tool.invoke 控制每次 tools/call；工具版本升级不会继承旧版本授权。发布策略创建新的不可变 Release 并原子替换当前策略。"
      />
      {!canWrite ? (
        <Alert
          type="info"
          showIcon
          title="当前为只读模式"
          description="只有 platform_admin 可以发布策略；用户组名称仅 platform_admin 可见，当前以用户组 ID 展示策略规则。"
        />
      ) : null}

      <Card title="当前策略 Release">
        {release == null ? (
          <Alert
            type="warning"
            showIcon
            title="尚未发布任何 MCP 策略"
            description="当前默认拒绝所有服务使用与工具调用。具备 platform_admin 角色时可在下方发布完整策略规则。"
          />
        ) : (
          <Descriptions
            size="small"
            column={{ xs: 1, md: 3 }}
            items={[
              {
                key: 'version',
                label: '版本',
                children: <Tag color="blue">v{release.version}</Tag>,
              },
              {
                key: 'published_at',
                label: '发布时间',
                children: <DateTimeText value={release.published_at} />,
              },
              {
                key: 'rules',
                label: '规则数',
                children: release.rules.length,
              },
              {
                key: 'id',
                label: 'Release ID',
                children: <Typography.Text code>{release.id}</Typography.Text>,
              },
            ]}
          />
        )}
      </Card>

      {!canWrite ? (
        <Card title="策略规则">
          <Table<PolicyRuleDraft>
            rowKey="key"
            size="small"
            columns={readOnlyColumns}
            dataSource={baseRows}
            pagination={false}
            scroll={{ x: 900 }}
            locale={{
              emptyText: (
                <Empty
                  image={Empty.PRESENTED_IMAGE_SIMPLE}
                  description="当前策略没有规则；所有 MCP 调用默认拒绝。"
                />
              ),
            }}
          />
        </Card>
      ) : editorOptionsError ? (
        <ApiErrorState
          title="无法加载策略编辑选项"
          error={
            groupsQuery.error ??
            servicesQuery.error ??
            toolsQuery.error
          }
          onRetry={() => {
            void groupsQuery.refetch();
            void servicesQuery.refetch();
            void toolsQuery.refetch();
          }}
        />
      ) : editorOptionsPending ? (
        <Card loading title="编辑并发布完整策略">
          <p>正在加载用户组、服务和工具版本选项。</p>
        </Card>
      ) : (
        <Card
          title="编辑并发布完整策略"
          extra={
            <Button
              type="primary"
              loading={mutation.isPending}
              onClick={() => {
                const error = policyRuleValidationError(rows);
                if (error) {
                  setFormError(error);
                  return;
                }
                setFormError(null);
                setNotice(null);
                mutation.reset();
                mutation.mutate({ rules: rows.map(toPolicyRule) });
              }}
            >
              发布策略 Release
            </Button>
          }
        >
          <Space orientation="vertical" size="middle" className="full-width">
            {formError || mutation.error ? (
              <Alert
                type="error"
                showIcon
                title="策略发布失败，草稿已保留"
                description={formError ?? getErrorMessage(mutation.error)}
              />
            ) : null}
            {rows.length === 0 ? (
              <Alert
                type="warning"
                showIcon
                title="当前规则列表为空"
                description="发布空策略后，所有 MCP 服务使用与工具调用都会默认拒绝。"
              />
            ) : null}
            <Space wrap>
              <Button
                type="dashed"
                onClick={() => {
                  const key = `new-${nextRuleKey.current}`;
                  nextRuleKey.current += 1;
                  updateRows((current) => [
                    ...current,
                    {
                      key,
                      group_id: '',
                      service_id: '',
                      action: 'service.use',
                      effect: 'allow',
                      tool_version_id: null,
                    },
                  ]);
                }}
              >
                添加规则
              </Button>
              <Typography.Text type="secondary">
                保存会全量替换规则并创建新的不可变 Release；不会原地修改当前 Release。
              </Typography.Text>
            </Space>
            <Table<PolicyRuleDraft>
              rowKey="key"
              size="small"
              columns={editorColumns}
              dataSource={rows}
              pagination={false}
              scroll={{ x: 1120 }}
              locale={{
                emptyText: (
                  <Empty
                    image={Empty.PRESENTED_IMAGE_SIMPLE}
                    description="暂无规则；如需对外开放，请添加至少一条允许规则。"
                  />
                ),
              }}
            />
          </Space>
        </Card>
      )}
    </Space>
  );
}
