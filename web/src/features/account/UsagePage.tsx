import {
  Button,
  Card,
  Col,
  Descriptions,
  Modal,
  Row,
  Space,
  Statistic,
  Table,
  Tag,
  Typography,
} from 'antd';
import type { TableProps } from 'antd';
import { useState } from 'react';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { DateTimeText } from '../../shared/components/DateTimeText';
import { formatAmount } from '../../shared/money';
import { CopyButton } from './CopyButton';
import { useQuotaQuery, useUsageQuery } from './queries';
import type { AccountUsage, UsageQuery } from './types';

function formatNumber(value: number | null | undefined) {
  return value == null ? '—' : value.toLocaleString('zh-CN');
}

function formatMilliseconds(value: number | null | undefined) {
  return value == null ? '—' : `${value.toLocaleString('zh-CN')} ms`;
}

function statusColor(status: string) {
  if (status === 'succeeded' || status === 'success') return 'green';
  if (status === 'failed' || status === 'error') return 'red';
  return 'blue';
}

export function UsagePage() {
  const [query, setQuery] = useState<UsageQuery>({ page: 1, page_size: 20 });
  const [selectedUsage, setSelectedUsage] = useState<AccountUsage | null>(null);
  const quotaQuery = useQuotaQuery();
  const usageQuery = useUsageQuery(query);

  const columns: TableProps<AccountUsage>['columns'] = [
    {
      title: '逻辑模型',
      dataIndex: 'logical_model',
      key: 'logical_model',
    },
    {
      title: '状态',
      dataIndex: 'status',
      key: 'status',
      render: (value: string) => <Tag color={statusColor(value)}>{value}</Tag>,
    },
    {
      title: '币种',
      dataIndex: 'currency',
      key: 'currency',
    },
    {
      title: '扣费',
      key: 'charged',
      render: (_, usage) =>
        usage.charged_micros == null
          ? '—'
          : formatAmount(usage.charged_micros, usage.currency),
    },
    {
      title: '输入 Token',
      key: 'input_tokens',
      render: (_, usage) => formatNumber(usage.usage.input_tokens),
    },
    {
      title: '输出 Token',
      key: 'output_tokens',
      render: (_, usage) => formatNumber(usage.usage.output_tokens),
    },
    {
      title: '缓存 Token',
      key: 'cache_tokens',
      render: (_, usage) => (
        <Space orientation="vertical" size={0}>
          <span>写入 {formatNumber(usage.usage.cache_creation_input_tokens)}</span>
          <span>读取 {formatNumber(usage.usage.cache_read_input_tokens)}</span>
        </Space>
      ),
    },
    {
      title: 'TTFT',
      dataIndex: 'ttft_ms',
      key: 'ttft_ms',
      render: (value: number | null | undefined) => formatMilliseconds(value),
    },
    {
      title: '耗时',
      dataIndex: 'duration_ms',
      key: 'duration_ms',
      render: (value: number | null | undefined) => formatMilliseconds(value),
    },
    {
      title: '时间',
      dataIndex: 'created_at',
      key: 'created_at',
      render: (value: string) => <DateTimeText value={value} />,
    },
    {
      title: 'Request ID',
      key: 'request_id',
      render: (_, usage) => (
        <Button
          size="small"
          aria-label={`查看请求 ${usage.request_id}`}
          onClick={() => setSelectedUsage(usage)}
        >
          查看
        </Button>
      ),
    },
  ];

  return (
    <Space orientation="vertical" size="middle" style={{ width: '100%' }}>
      <Card title="余额（按计价币种）" loading={quotaQuery.isPending}>
        {quotaQuery.isError ? (
          <ApiErrorState
            title="无法加载余额"
            error={quotaQuery.error}
            onRetry={() => void quotaQuery.refetch()}
          />
        ) : quotaQuery.data ? (
          <Row gutter={[16, 16]}>
            {quotaQuery.data.accounts.map((account) => (
              <Col xs={24} sm={12} key={account.currency}>
                <Statistic
                  title={`${account.currency} 可用余额`}
                  value={formatAmount(
                    account.available_micros,
                    account.currency,
                  )}
                />
                <Typography.Text type="secondary">
                  余额 {formatAmount(account.balance_micros, account.currency)}{' '}
                  · 预留{' '}
                  {formatAmount(account.reserved_micros, account.currency)}
                </Typography.Text>
              </Col>
            ))}
          </Row>
        ) : null}
      </Card>

      <Card title="调用用量" loading={usageQuery.isPending}>
        {usageQuery.isError ? (
          <ApiErrorState
            title="无法加载调用用量"
            error={usageQuery.error}
            onRetry={() => void usageQuery.refetch()}
          />
        ) : usageQuery.data ? (
          <Table<AccountUsage>
            rowKey="id"
            columns={columns}
            dataSource={usageQuery.data.items}
            loading={usageQuery.isFetching}
            scroll={{ x: 1250 }}
            locale={{ emptyText: '暂无调用用量' }}
            pagination={{
              current: usageQuery.data.page,
              pageSize: usageQuery.data.page_size,
              total: usageQuery.data.total,
              showSizeChanger: true,
              showTotal: (total) => `共 ${total} 条用量`,
              onChange: (page, pageSize) => {
                setQuery((current) => ({
                  page: pageSize === current.page_size ? page : 1,
                  page_size: pageSize,
                }));
              },
            }}
          />
        ) : null}
      </Card>

      {selectedUsage ? (
        <Modal
          open
          title="请求详情"
          footer={<Button onClick={() => setSelectedUsage(null)}>关闭</Button>}
          onCancel={() => setSelectedUsage(null)}
        >
          <Descriptions
            column={1}
            items={[
              {
                key: 'request-id',
                label: 'Request ID',
                children: (
                  <Space wrap>
                    <Typography.Text code copyable={false}>
                      {selectedUsage.request_id}
                    </Typography.Text>
                    <CopyButton
                      text={selectedUsage.request_id}
                      label="复制 Request ID"
                      successMessage="Request ID 已复制"
                    />
                  </Space>
                ),
              },
              {
                key: 'model',
                label: '逻辑模型',
                children: selectedUsage.logical_model,
              },
              {
                key: 'status',
                label: '状态',
                children: selectedUsage.status,
              },
              {
                key: 'currency',
                label: '计价币种',
                children: selectedUsage.currency,
              },
              {
                key: 'charged',
                label: '扣费',
                children:
                  selectedUsage.charged_micros == null
                    ? '—'
                    : formatAmount(
                        selectedUsage.charged_micros,
                        selectedUsage.currency,
                      ),
              },
              {
                key: 'reserved',
                label: '预留下限金额',
                children: formatAmount(
                  selectedUsage.reserved_micros,
                  selectedUsage.currency,
                ),
              },
              {
                key: 'charge_basis',
                label: '扣费依据',
                children:
                  selectedUsage.charge_basis === 'reservation'
                    ? '上游未返回用量，按预留金额扣费'
                    : selectedUsage.charge_basis === 'none'
                      ? '未扣费'
                      : selectedUsage.charge_basis === 'usage'
                        ? '按实际用量'
                        : '—',
              },
              {
                key: 'max_tokens',
                label: '请求输出上限（max_tokens）',
                children: selectedUsage.max_tokens,
              },
              {
                key: 'error',
                label: '错误码',
                children: selectedUsage.error_code || '—',
              },
              {
                key: 'created',
                label: '创建时间',
                children: <DateTimeText value={selectedUsage.created_at} />,
              },
            ]}
          />
        </Modal>
      ) : null}
    </Space>
  );
}
