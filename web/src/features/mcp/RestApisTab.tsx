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
  disableMcpRestApi,
  enableMcpRestApi,
} from './api';
import { ConfirmMcpActionModal } from './components/ConfirmMcpActionModal';
import { CreateOperationModal } from './components/CreateOperationModal';
import { CreateRestApiModal } from './components/CreateRestApiModal';
import { invalidateMcpQueries, useMcpRestApisQuery } from './queries';
import type { McpRestApi, McpRestOperation } from './types';

interface RestApisTabProps {
  canWrite: boolean;
  tenantId?: string;
}

type RestApiAction = {
  kind: 'disable' | 'enable';
  api: McpRestApi;
};

const operationColumns: TableProps<McpRestOperation>['columns'] = [
  {
    title: '名称',
    dataIndex: 'name',
    key: 'name',
    render: (name: string, operation) => (
      <div className="asset-name-cell">
        <Typography.Text strong>{name}</Typography.Text>
        <Typography.Text type="secondary" code>
          {operation.id}
        </Typography.Text>
      </div>
    ),
  },
  {
    title: 'Method',
    dataIndex: 'method',
    key: 'method',
    width: 90,
    render: (method: string) => <Tag color="blue">{method}</Tag>,
  },
  {
    title: 'Path 模板',
    dataIndex: 'path_template',
    key: 'path_template',
    render: (path: string) => <Typography.Text code>{path}</Typography.Text>,
  },
  {
    title: '允许的 Query 参数',
    dataIndex: 'query_parameters',
    key: 'query_parameters',
    render: (parameters: string[]) =>
      parameters.length > 0 ? parameters.join('、') : '—',
  },
  {
    title: '状态',
    dataIndex: 'disabled',
    key: 'disabled',
    width: 110,
    render: (disabled: boolean) =>
      disabled ? (
        <Tag color="red">已禁用</Tag>
      ) : (
        <Tag color="green">已启用</Tag>
      ),
  },
  {
    title: '创建时间',
    dataIndex: 'created_at',
    key: 'created_at',
    width: 190,
    render: (value: string) => <DateTimeText value={value} />,
  },
];

export function RestApisTab({ canWrite, tenantId }: RestApisTabProps) {
  const queryClient = useQueryClient();
  const { data, isPending, isError, error, isFetching, refetch } =
    useMcpRestApisQuery(tenantId);
  const [createApiOpen, setCreateApiOpen] = useState(false);
  const [operationApi, setOperationApi] = useState<McpRestApi | null>(null);
  const [action, setAction] = useState<RestApiAction | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const mutation = useMutation({
    mutationFn: (next: RestApiAction) =>
      next.kind === 'disable'
        ? disableMcpRestApi(next.api.id)
        : enableMcpRestApi(next.api.id),
    retry: false,
    onSuccess: async (result) => {
      setAction(null);
      setNotice(
        `REST API「${result.name}」已${result.disabled ? '禁用' : '启用'}，后端已确认。`,
      );
      await invalidateMcpQueries(queryClient);
    },
  });

  if (isPending) {
    return (
      <Card loading title="MCP REST API">
        <p>正在加载 MCP REST API。</p>
      </Card>
    );
  }

  if (isError) {
    return (
      <ApiErrorState
        title="无法加载 MCP REST API"
        error={error}
        onRetry={() => void refetch()}
      />
    );
  }

  const items = data.items;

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
      <Space className="list-filters" wrap>
        <span className="table-total">共 {items.length} 个 REST API</span>
        {canWrite ? (
          <Button
            type="primary"
            onClick={() => {
              setNotice(null);
              setCreateApiOpen(true);
            }}
          >
            新增 REST API
          </Button>
        ) : null}
      </Space>
      {items.length === 0 ? (
        <Empty
          image={Empty.PRESENTED_IMAGE_SIMPLE}
          description="暂无 MCP REST API。请先登记固定 Base URL，再登记允许使用的 GET Operation。"
        />
      ) : (
        <Space orientation="vertical" size="middle" className="full-width">
          {items.map((api) => (
            <Card
              key={api.id}
              size="small"
              title={
                <Space size={8} wrap>
                  <Typography.Text strong>{api.name}</Typography.Text>
                  <Tag color={api.disabled ? 'red' : 'green'}>
                    {api.disabled ? '已禁用' : '已启用'}
                  </Tag>
                  <Typography.Text type="secondary" code>
                    {api.id}
                  </Typography.Text>
                </Space>
              }
              extra={
                canWrite ? (
                  <Space wrap>
                    {!api.disabled ? (
                      <Button
                        size="small"
                        onClick={() => {
                          setNotice(null);
                          setOperationApi(api);
                        }}
                      >
                        新增 Operation
                      </Button>
                    ) : null}
                    {api.disabled ? (
                      <Button
                        size="small"
                        loading={mutation.isPending}
                        onClick={() => {
                          mutation.reset();
                          setNotice(null);
                          setAction({ kind: 'enable', api });
                        }}
                      >
                        启用 REST API
                      </Button>
                    ) : (
                      <Button
                        size="small"
                        danger
                        loading={mutation.isPending}
                        onClick={() => {
                          mutation.reset();
                          setNotice(null);
                          setAction({ kind: 'disable', api });
                        }}
                      >
                        禁用 REST API
                      </Button>
                    )}
                  </Space>
                ) : null
              }
            >
              <Space orientation="vertical" size="middle" className="full-width">
                <Descriptions
                  size="small"
                  column={{ xs: 1, md: 2 }}
                  items={[
                    {
                      key: 'base_url',
                      label: 'Base URL',
                      children: (
                        <Typography.Text code>{api.base_url}</Typography.Text>
                      ),
                    },
                    {
                      key: 'updated_at',
                      label: '更新时间',
                      children: <DateTimeText value={api.updated_at} />,
                    },
                  ]}
                />
                <Table<McpRestOperation>
                  rowKey="id"
                  size="small"
                  columns={operationColumns}
                  dataSource={api.operations}
                  pagination={false}
                  loading={isFetching}
                  scroll={{ x: 980 }}
                  locale={{
                    emptyText: (
                      <Empty
                        image={Empty.PRESENTED_IMAGE_SIMPLE}
                        description="暂无 GET Operation；新增后才能绑定工具版本。"
                      />
                    ),
                  }}
                />
              </Space>
            </Card>
          ))}
        </Space>
      )}

      {createApiOpen ? (
        <CreateRestApiModal
          tenantId={tenantId}
          onClose={() => setCreateApiOpen(false)}
          onCreated={async () => {
            await invalidateMcpQueries(queryClient);
            setNotice('REST API 已创建，后端已确认。');
          }}
        />
      ) : null}
      {operationApi ? (
        <CreateOperationModal
          api={operationApi}
          onClose={() => setOperationApi(null)}
          onCreated={async () => {
            await invalidateMcpQueries(queryClient);
            setNotice(
              `已为「${operationApi.name}」创建 Operation，后端已确认。`,
            );
          }}
        />
      ) : null}
      {action ? (
        <ConfirmMcpActionModal
          open
          title={
            action.kind === 'disable'
              ? '确认禁用 REST API'
              : '确认启用 REST API'
          }
          okText={action.kind === 'disable' ? '确认禁用' : '确认启用'}
          danger={action.kind === 'disable'}
          loading={mutation.isPending}
          error={mutation.error}
          description={`REST API「${action.api.name}」将${action.kind === 'disable' ? '被停用' : '恢复启用'}。`}
          warning={
            action.kind === 'disable'
              ? '禁用后，该 API 及其 Operation 不再可用于新的工具版本，现有工具版本的发现和调用会按不可用处理；服务、工具和已发布版本不会被删除。'
              : '启用后恢复该 API 与 Operation 在工具版本发布和调用中的可用性；不会自动启用被禁用的工具或服务。'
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
