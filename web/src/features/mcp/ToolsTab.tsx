import { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import {
  Alert,
  Button,
  Card,
  Descriptions,
  Empty,
  Space,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import {
  disableMcpTool,
  enableMcpTool,
  publishMcpToolVersion,
  createMcpTool,
} from './api';
import { ConfirmMcpActionModal } from './components/ConfirmMcpActionModal';
import { CreateMcpNameModal } from './components/CreateMcpNameModal';
import { CreateToolVersionModal } from './components/CreateToolVersionModal';
import { riskLevelLabels, toolEffectLabels } from './config';
import { operationChoices } from './form';
import {
  invalidateMcpQueries,
  useMcpRestApisQuery,
  useMcpToolsQuery,
} from './queries';
import type {
  McpTool,
  McpToolVersion,
} from './types';

interface ToolsTabProps {
  canWrite: boolean;
  tenantId?: string;
}

type ToolAction =
  | { kind: 'publish'; tool: McpTool; version: McpToolVersion }
  | { kind: 'disable'; tool: McpTool }
  | { kind: 'enable'; tool: McpTool };

interface VersionTableProps {
  tool: McpTool;
  operationLabels: Map<string, string>;
  canWrite: boolean;
  onPublish: (version: McpToolVersion) => void;
}

function VersionTable({
  tool,
  operationLabels,
  canWrite,
  onPublish,
}: VersionTableProps) {
  const columns: TableProps<McpToolVersion>['columns'] = [
    {
      title: '版本',
      dataIndex: 'version',
      key: 'version',
      width: 80,
      render: (version: number) => <Typography.Text strong>v{version}</Typography.Text>,
    },
    {
      title: '状态',
      dataIndex: 'published_at',
      key: 'published_at',
      width: 100,
      render: (publishedAt: string | null | undefined) =>
        publishedAt ? (
          <Tag color="green">已发布</Tag>
        ) : (
          <Tag>草稿</Tag>
        ),
    },
    {
      title: '描述',
      dataIndex: 'description',
      key: 'description',
      render: (description: string | null | undefined) => description || '—',
    },
    {
      title: '副作用',
      dataIndex: 'effect',
      key: 'effect',
      width: 120,
      render: (effect: McpToolVersion['effect']) => (
        <Tag color={effect === 'read' ? 'blue' : 'orange'}>
          {toolEffectLabels[effect]}（{effect}）
        </Tag>
      ),
    },
    {
      title: '风险',
      dataIndex: 'risk_level',
      key: 'risk_level',
      width: 100,
      render: (level: McpToolVersion['risk_level']) =>
        `${riskLevelLabels[level]}（${level}）`,
    },
    {
      title: '超时',
      dataIndex: 'timeout_seconds',
      key: 'timeout_seconds',
      width: 80,
      render: (seconds: number) => `${seconds} 秒`,
    },
    {
      title: '目标 Operation',
      dataIndex: 'rest_operation_id',
      key: 'rest_operation_id',
      render: (operationId: string) => (
        <Typography.Text code>
          {operationLabels.get(operationId) ?? `${operationId}（目录中不存在）`}
        </Typography.Text>
      ),
    },
    {
      title: '发布时间',
      dataIndex: 'published_at',
      key: 'published_at_label',
      width: 190,
      render: (value: string | null | undefined) => (
        <DateTimeText value={value} />
      ),
    },
    {
      title: '操作',
      key: 'action',
      width: 100,
      render: (_: unknown, version) =>
        canWrite && !tool.disabled && version.published_at == null ? (
          <Button
            size="small"
            type="link"
            aria-label={`发布 ${tool.name} v${version.version}`}
            onClick={() => onPublish(version)}
          >
            发布
          </Button>
        ) : (
          '—'
        ),
    },
  ];

  return (
    <Table<McpToolVersion>
      rowKey="id"
      size="small"
      columns={columns}
      dataSource={tool.versions}
      pagination={false}
      scroll={{ x: 1280 }}
      locale={{
        emptyText: (
          <Empty
            image={Empty.PRESENTED_IMAGE_SIMPLE}
            description="暂无工具版本；创建版本后才能发布并被服务引用。"
          />
        ),
      }}
      expandable={{
        expandedRowRender: (version) => (
          <Space orientation="vertical" size="small" className="full-width">
            <Typography.Text strong>输入 Schema</Typography.Text>
            <pre className="mcp-schema">
              {JSON.stringify(version.input_schema, null, 2)}
            </pre>
          </Space>
        ),
      }}
    />
  );
}

export function ToolsTab({ canWrite, tenantId }: ToolsTabProps) {
  const queryClient = useQueryClient();
  const toolsQuery = useMcpToolsQuery(tenantId);
  const restApisQuery = useMcpRestApisQuery(tenantId);
  const [createToolOpen, setCreateToolOpen] = useState(false);
  const [versionTool, setVersionTool] = useState<McpTool | null>(null);
  const [action, setAction] = useState<ToolAction | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const choices = operationChoices(restApisQuery.data?.items ?? []);
  const operationLabels = new Map(
    choices.map((choice) => [choice.value, choice.label]),
  );
  const mutation = useMutation({
    mutationFn: (next: ToolAction) => {
      if (next.kind === 'publish') {
        return publishMcpToolVersion(next.tool.id, next.version.version);
      }
      if (next.kind === 'disable') {
        return disableMcpTool(next.tool.id);
      }
      return enableMcpTool(next.tool.id);
    },
    retry: false,
    onSuccess: async (_, variables) => {
      if (variables.kind === 'publish') {
        setNotice(
          `工具「${variables.tool.name}」v${variables.version.version} 已发布，后端已确认。`,
        );
      } else {
        setNotice(
          `工具「${variables.tool.name}」已${variables.kind === 'disable' ? '禁用' : '启用'}，后端已确认。`,
        );
      }
      setAction(null);
      await invalidateMcpQueries(queryClient);
    },
  });

  if (toolsQuery.isPending) {
    return (
      <Card loading title="MCP 工具">
        <p>正在加载 MCP 工具。</p>
      </Card>
    );
  }

  if (toolsQuery.isError) {
    return (
      <ApiErrorState
        title="无法加载 MCP 工具"
        error={toolsQuery.error}
        onRetry={() => void toolsQuery.refetch()}
      />
    );
  }

  const tools = toolsQuery.data.items;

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
      {restApisQuery.isError ? (
        <Alert
          type="warning"
          showIcon
          title="REST Operation 目录不可用"
          description="工具版本仍可查看和发布，但目标 Operation 显示为 ID，且暂时不能创建新版本。"
          action={
            <Button
              size="small"
              onClick={() => void restApisQuery.refetch()}
            >
              重试
            </Button>
          }
        />
      ) : null}
      <Space className="list-filters" wrap>
        <span className="table-total">共 {tools.length} 个 MCP 工具</span>
        {canWrite ? (
          <Button
            type="primary"
            onClick={() => {
              setNotice(null);
              setCreateToolOpen(true);
            }}
          >
            新增工具
          </Button>
        ) : null}
      </Space>
      {tools.length === 0 ? (
        <Empty
          image={Empty.PRESENTED_IMAGE_SIMPLE}
          description="暂无 MCP 工具。创建稳定工具身份后，再维护不可变版本。"
        />
      ) : (
        <Space orientation="vertical" size="middle" className="full-width">
          {tools.map((tool) => (
            <Card
              key={tool.id}
              size="small"
              title={
                <Space size={8} wrap>
                  <Typography.Text strong>{tool.name}</Typography.Text>
                  <Tag color={tool.disabled ? 'red' : 'green'}>
                    {tool.disabled ? '已禁用' : '已启用'}
                  </Tag>
                  <Typography.Text type="secondary">
                    {tool.versions.length} 个版本
                  </Typography.Text>
                </Space>
              }
              extra={
                canWrite ? (
                  <Space wrap>
                    {!tool.disabled ? (
                      <Button
                        size="small"
                        aria-label={`为 ${tool.name} 新增版本`}
                        onClick={() => {
                          setNotice(null);
                          setVersionTool(tool);
                        }}
                      >
                        新增版本
                      </Button>
                    ) : null}
                    {tool.disabled ? (
                      <Button
                        size="small"
                        loading={mutation.isPending}
                        aria-label={`启用工具 ${tool.name}`}
                        onClick={() => {
                          mutation.reset();
                          setNotice(null);
                          setAction({ kind: 'enable', tool });
                        }}
                      >
                        启用工具
                      </Button>
                    ) : (
                      <Button
                        size="small"
                        danger
                        loading={mutation.isPending}
                        aria-label={`禁用工具 ${tool.name}`}
                        onClick={() => {
                          mutation.reset();
                          setNotice(null);
                          setAction({ kind: 'disable', tool });
                        }}
                      >
                        禁用工具
                      </Button>
                    )}
                  </Space>
                ) : null
              }
            >
              <Space orientation="vertical" size="middle" className="full-width">
                <Descriptions
                  size="small"
                  column={{ xs: 1, md: 3 }}
                  items={[
                    {
                      key: 'id',
                      label: '工具 ID',
                      children: <Typography.Text code>{tool.id}</Typography.Text>,
                    },
                    {
                      key: 'created_at',
                      label: '创建时间',
                      children: <DateTimeText value={tool.created_at} />,
                    },
                    {
                      key: 'updated_at',
                      label: '更新时间',
                      children: <DateTimeText value={tool.updated_at} />,
                    },
                  ]}
                />
                <VersionTable
                  tool={tool}
                  operationLabels={operationLabels}
                  canWrite={canWrite}
                  onPublish={(version) => {
                    mutation.reset();
                    setNotice(null);
                    setAction({ kind: 'publish', tool, version });
                  }}
                />
              </Space>
            </Card>
          ))}
        </Space>
      )}

      {createToolOpen ? (
        <CreateMcpNameModal
          title="新增 MCP 工具"
          label="工具名称"
          placeholder="invoice.query"
          help="稳定工具身份，不随版本变化；服务版本通过公开工具名暴露具体版本。"
          okText="创建工具"
          create={(name) =>
            createMcpTool({
              name,
              ...(tenantId ? { tenant_id: tenantId } : {}),
            })
          }
          onClose={() => setCreateToolOpen(false)}
          onCreated={async () => {
            await invalidateMcpQueries(queryClient);
            setNotice('MCP 工具已创建，后端已确认。');
          }}
        />
      ) : null}
      {versionTool ? (
        <CreateToolVersionModal
          tool={versionTool}
          operationChoices={choices}
          onClose={() => setVersionTool(null)}
          onCreated={async () => {
            await invalidateMcpQueries(queryClient);
            setNotice(
              `已为工具「${versionTool.name}」创建草稿版本，后端已确认。`,
            );
          }}
        />
      ) : null}
      {action ? (
        <ConfirmMcpActionModal
          open
          title={
            action.kind === 'publish'
              ? '确认发布工具版本'
              : action.kind === 'disable'
                ? '确认禁用 MCP 工具'
                : '确认启用 MCP 工具'
          }
          okText={
            action.kind === 'publish'
              ? '发布版本'
              : action.kind === 'disable'
                ? '确认禁用'
                : '确认启用'
          }
          danger={action.kind === 'disable'}
          loading={mutation.isPending}
          error={mutation.error}
          description={
            action.kind === 'publish'
              ? `将发布工具「${action.tool.name}」的 v${action.version.version}。`
              : `工具「${action.tool.name}」将${action.kind === 'disable' ? '被全局禁用' : '恢复启用'}。`
          }
          warning={
            action.kind === 'publish'
              ? '发布后版本内容不可修改且不能回退为草稿；不会自动授予任何服务或调用权限。'
              : action.kind === 'disable'
                ? '工具禁用是独立全局 kill switch：即使历史服务仍引用该工具，数据面也会拒绝发现和调用。重新启用不会自动恢复被禁用的 REST API 或服务。'
                : '启用后恢复该工具已发布版本在服务发布与数据面调用中的可用性；不会自动授予策略权限。'
          }
          onCancel={() => {
            setAction(null);
            mutation.reset();
          }}
          onConfirm={() => mutation.mutate(action)}
        />
      ) : null}
    </Space>
  );
}
