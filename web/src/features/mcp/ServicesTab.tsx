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
  createMcpService,
  disableMcpService,
  enableMcpService,
  publishMcpServiceVersion,
} from './api';
import { ConfirmMcpActionModal } from './components/ConfirmMcpActionModal';
import { CreateMcpNameModal } from './components/CreateMcpNameModal';
import { CreateServiceVersionModal } from './components/CreateServiceVersionModal';
import { toolVersionLabel } from './form';
import {
  invalidateMcpQueries,
  useMcpServicesQuery,
  useMcpToolsQuery,
} from './queries';
import type {
  McpService,
  McpServiceVersion,
  McpTool,
  McpToolExposure,
} from './types';

interface ServicesTabProps {
  canWrite: boolean;
  tenantId?: string;
}

type ServiceAction =
  | { kind: 'publish'; service: McpService; version: McpServiceVersion }
  | { kind: 'disable'; service: McpService }
  | { kind: 'enable'; service: McpService };

function statusFor(service: McpService, version: McpServiceVersion) {
  if (service.current_release_id === version.id) {
    return { color: 'green', label: '当前发布' };
  }
  if (version.published_at == null) {
    return { color: 'default', label: '草稿' };
  }
  if (version.retired_at != null) {
    return { color: 'default', label: '历史发布' };
  }
  return { color: 'blue', label: '已发布' };
}

interface ExposureListProps {
  exposures: McpToolExposure[];
  tools: McpTool[];
}

function ExposureList({ exposures, tools }: ExposureListProps) {
  if (exposures.length === 0) return <>—</>;
  return (
    <Space orientation="vertical" size={2}>
      {exposures.map((exposure) => (
        <span key={exposure.public_name}>
          <Typography.Text strong>{exposure.public_name}</Typography.Text>
          <span> → </span>
          <Typography.Text type="secondary">
            {toolVersionLabel(tools, exposure.tool_version_id)}
          </Typography.Text>
        </span>
      ))}
    </Space>
  );
}

export function ServicesTab({ canWrite, tenantId }: ServicesTabProps) {
  const queryClient = useQueryClient();
  const servicesQuery = useMcpServicesQuery(tenantId);
  const toolsQuery = useMcpToolsQuery(tenantId);
  const [createServiceOpen, setCreateServiceOpen] = useState(false);
  const [versionService, setVersionService] = useState<McpService | null>(null);
  const [action, setAction] = useState<ServiceAction | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const tools = toolsQuery.data?.items ?? [];
  const toolsReady = toolsQuery.data !== undefined;
  const mutation = useMutation({
    mutationFn: (next: ServiceAction) => {
      if (next.kind === 'publish') {
        return publishMcpServiceVersion(
          next.service.id,
          next.version.version,
        );
      }
      if (next.kind === 'disable') {
        return disableMcpService(next.service.id);
      }
      return enableMcpService(next.service.id);
    },
    retry: false,
    onSuccess: async (_, variables) => {
      if (variables.kind === 'publish') {
        setNotice(
          `服务「${variables.service.name}」v${variables.version.version} 已设为当前 Release，后端已确认。`,
        );
      } else {
        setNotice(
          `服务「${variables.service.name}」已${variables.kind === 'disable' ? '禁用' : '启用'}，后端已确认。`,
        );
      }
      setAction(null);
      await invalidateMcpQueries(queryClient);
    },
  });

  if (servicesQuery.isPending) {
    return (
      <Card loading title="MCP 服务">
        <p>正在加载 MCP 服务。</p>
      </Card>
    );
  }

  if (servicesQuery.isError) {
    return (
      <ApiErrorState
        title="无法加载 MCP 服务"
        error={servicesQuery.error}
        onRetry={() => void servicesQuery.refetch()}
      />
    );
  }

  const services = servicesQuery.data.items;
  const toolOptions = (service: McpService) => {
    const columns: TableProps<McpServiceVersion>['columns'] = [
      {
        title: '版本',
        dataIndex: 'version',
        key: 'version',
        width: 80,
        render: (versionNumber: number) => (
          <Typography.Text strong>v{versionNumber}</Typography.Text>
        ),
      },
      {
        title: '状态',
        key: 'status',
        width: 110,
        render: (_: unknown, version) => {
          const status = statusFor(service, version);
          return <Tag color={status.color}>{status.label}</Tag>;
        },
      },
      {
        title: '暴露工具',
        dataIndex: 'tools',
        key: 'tools',
        render: (exposures: McpToolExposure[]) => (
          <ExposureList exposures={exposures} tools={tools} />
        ),
      },
      {
        title: '创建时间',
        dataIndex: 'created_at',
        key: 'created_at',
        width: 190,
        render: (value: string) => <DateTimeText value={value} />,
      },
      {
        title: '发布时间',
        dataIndex: 'published_at',
        key: 'published_at',
        width: 190,
        render: (value: string | null | undefined) => (
          <DateTimeText value={value} />
        ),
      },
      {
        title: '操作',
        key: 'action',
        width: 150,
        render: (_: unknown, version) =>
          canWrite &&
          !service.disabled &&
          service.current_release_id !== version.id ? (
            <Button
              size="small"
              type="link"
              aria-label={
                version.published_at == null
                  ? `发布 ${service.name} v${version.version}`
                  : `设为当前 ${service.name} v${version.version}`
              }
              onClick={() => {
                mutation.reset();
                setNotice(null);
                setAction({ kind: 'publish', service, version });
              }}
            >
              {version.published_at == null ? '发布草稿' : '设为当前'}
            </Button>
          ) : (
            '—'
          ),
      },
    ];

    return (
      <Table<McpServiceVersion>
        rowKey="id"
        size="small"
        columns={columns}
        dataSource={service.versions}
        pagination={false}
        scroll={{ x: 1080 }}
        locale={{
          emptyText: (
            <Empty
              image={Empty.PRESENTED_IMAGE_SIMPLE}
              description="暂无服务版本；创建版本后才能发布为当前 Release。"
            />
          ),
        }}
      />
    );
  };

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
      {toolsQuery.isError ? (
        <Alert
          type="warning"
          showIcon
          title="工具目录不可用"
          description="服务仍可查看和启禁用，但工具版本已知信息显示为 ID，且暂时不能创建服务版本。"
          action={
            <Button size="small" onClick={() => void toolsQuery.refetch()}>
              重试
            </Button>
          }
        />
      ) : null}
      <Space className="list-filters" wrap>
        <span className="table-total">共 {services.length} 个 MCP 服务</span>
        {canWrite ? (
          <Button
            type="primary"
            onClick={() => {
              setNotice(null);
              setCreateServiceOpen(true);
            }}
          >
            新增服务
          </Button>
        ) : null}
      </Space>
      {services.length === 0 ? (
        <Empty
          image={Empty.PRESENTED_IMAGE_SIMPLE}
          description="暂无 MCP 服务。将已发布工具版本组合为版本后，再发布为当前 Release 对外提供。"
        />
      ) : (
        <Space orientation="vertical" size="middle" className="full-width">
          {services.map((service) => {
            const currentVersion = service.versions.find(
              (version) => version.id === service.current_release_id,
            );
            return (
              <Card
                key={service.id}
                size="small"
                title={
                  <Space size={8} wrap>
                    <Typography.Text strong>{service.name}</Typography.Text>
                    <Tag color={service.disabled ? 'red' : 'green'}>
                      {service.disabled ? '已禁用' : '已启用'}
                    </Tag>
                    {currentVersion ? (
                      <Tag color="green">当前发布 v{currentVersion.version}</Tag>
                    ) : (
                      <Tag>未发布</Tag>
                    )}
                  </Space>
                }
                extra={
                  canWrite ? (
                    <Space wrap>
                      {!service.disabled ? (
                        <Button
                          size="small"
                          disabled={!toolsReady}
                          aria-label={`为服务 ${service.name} 新增版本`}
                          onClick={() => {
                            setNotice(null);
                            setVersionService(service);
                          }}
                        >
                          新增版本
                        </Button>
                      ) : null}
                      {service.disabled ? (
                        <Button
                          size="small"
                          loading={mutation.isPending}
                          aria-label={`启用服务 ${service.name}`}
                          onClick={() => {
                            mutation.reset();
                            setNotice(null);
                            setAction({ kind: 'enable', service });
                          }}
                        >
                          启用服务
                        </Button>
                      ) : (
                        <Button
                          size="small"
                          danger
                          loading={mutation.isPending}
                          aria-label={`禁用服务 ${service.name}`}
                          onClick={() => {
                            mutation.reset();
                            setNotice(null);
                            setAction({ kind: 'disable', service });
                          }}
                        >
                          禁用服务
                        </Button>
                      )}
                    </Space>
                  ) : null
                }
              >
                <Space
                  orientation="vertical"
                  size="middle"
                  className="full-width"
                >
                  <Descriptions
                    size="small"
                    column={{ xs: 1, md: 3 }}
                    items={[
                      {
                        key: 'id',
                        label: '服务 ID',
                        children: (
                          <Typography.Text code>{service.id}</Typography.Text>
                        ),
                      },
                      {
                        key: 'created_at',
                        label: '创建时间',
                        children: <DateTimeText value={service.created_at} />,
                      },
                      {
                        key: 'updated_at',
                        label: '更新时间',
                        children: <DateTimeText value={service.updated_at} />,
                      },
                    ]}
                  />
                  {toolOptions(service)}
                </Space>
              </Card>
            );
          })}
        </Space>
      )}

      {createServiceOpen ? (
        <CreateMcpNameModal
          title="新增 MCP 服务"
          label="服务名称"
          placeholder="erp"
          help="服务名用于 MCP 数据面路径 /mcp/{service}，也是稳定逻辑身份。"
          okText="创建服务"
          create={(name) =>
            createMcpService({
              name,
              ...(tenantId ? { tenant_id: tenantId } : {}),
            })
          }
          onClose={() => setCreateServiceOpen(false)}
          onCreated={async () => {
            await invalidateMcpQueries(queryClient);
            setNotice('MCP 服务已创建，后端已确认。');
          }}
        />
      ) : null}
      {versionService ? (
        <CreateServiceVersionModal
          service={versionService}
          tools={tools}
          onClose={() => setVersionService(null)}
          onCreated={async () => {
            await invalidateMcpQueries(queryClient);
            setNotice(
              `已为服务「${versionService.name}」创建草稿版本，后端已确认。`,
            );
          }}
        />
      ) : null}
      {action ? (
        <ConfirmMcpActionModal
          open
          title={
            action.kind === 'publish'
              ? '确认切换 MCP 服务 Release'
              : action.kind === 'disable'
                ? '确认禁用 MCP 服务'
                : '确认启用 MCP 服务'
          }
          okText={
            action.kind === 'publish'
              ? '设为当前发布'
              : action.kind === 'disable'
                ? '确认禁用'
                : '确认启用'
          }
          danger={action.kind === 'disable'}
          loading={mutation.isPending}
          error={mutation.error}
          description={
            action.kind === 'publish'
              ? `将把服务「${action.service.name}」v${action.version.version} 设为当前 Release。`
              : `服务「${action.service.name}」将${action.kind === 'disable' ? '被禁用' : '恢复启用'}。`
          }
          warning={
            action.kind === 'publish'
              ? action.version.published_at == null
                ? '发布后该版本成为当前 Release；版本内容不可修改，调用方仍需策略授权。'
                : '该版本已发布过；重新发布只会把当前 Release 切回该版本，不修改版本内容。当前 Release 会被替换；若引用资产已禁用，后端会拒绝切换。'
              : action.kind === 'disable'
                ? '服务禁用优先于所有版本和策略：数据面会按服务不可用处理。不会删除版本，也不会自动禁用其引用的工具或 REST API。'
                : '启用后恢复服务访问；不会自动恢复被禁用的工具或 REST API，也不会自动授予策略权限。'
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
