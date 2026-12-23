import { Alert, Button, Card, Space, Typography } from 'antd';
import { useState } from 'react';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import {
  UsageDataTimestamp,
  UsageDetailDrawer,
  UsageFilters,
  UsageRangePicker,
  UsageRecordTable,
  UsageSummaryCards,
  UsageTrendChart,
} from '../usage/components';
import type { UsageRecord } from '../usage/components';
import { createUsageRange, usageRangeError } from '../usage/range';
import { useAdminUsageSummaryQuery, useAdminUserUsageQuery } from '../usage/queries';
import type { UsageListFilters, UsageRangeValue } from '../usage/types';

interface UserUsageSectionProps {
  userId: string;
  canView: boolean;
}

export function UserUsageSection({ userId, canView }: UserUsageSectionProps) {
  const [activated, setActivated] = useState(false);
  const [range, setRange] = useState<UsageRangeValue>(() => createUsageRange('30d'));
  const [filters, setFilters] = useState<UsageListFilters>({});
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(20);
  const [selectedUsage, setSelectedUsage] = useState<UsageRecord | null>(null);
  const enabled = canView && activated && !usageRangeError(range);
  const summary = useAdminUsageSummaryQuery(range, { user_id: userId }, enabled);
  const usage = useAdminUserUsageQuery(
    userId,
    { ...filters, from: range.from, to: range.to },
    page,
    pageSize,
    enabled,
  );

  if (!canView) {
    return (
      <Card title="用量">
        <Alert type="info" showIcon title="当前角色没有查看用户用量的权限。" />
      </Card>
    );
  }

  const updateRange = (nextRange: UsageRangeValue) => {
    setRange(nextRange);
    setPage(1);
  };
  const updateFilters = (nextFilters: UsageListFilters) => {
    setFilters(nextFilters);
    setPage(1);
  };
  const models = Array.from(
    new Set((usage.data?.items ?? []).map((item) => item.logical_model)),
  );

  return (
    <Card
      title="用量与 Token 统计"
      extra={
        activated ? (
          <Space wrap>
            {summary.data ? <UsageDataTimestamp summary={summary.data} /> : null}
            <Button
              size="small"
              onClick={() => {
                void summary.refetch();
                void usage.refetch();
              }}
            >
              刷新用量
            </Button>
          </Space>
        ) : null
      }
    >
      {!activated ? (
        <Space orientation="vertical" size="small" className="full-width">
          <Typography.Text type="secondary">
            统计查询可能覆盖较长时间范围，按需加载该用户的 Token、扣费和调用明细。
          </Typography.Text>
          <Button type="primary" onClick={() => setActivated(true)}>
            加载用量
          </Button>
        </Space>
      ) : null}
      {activated ? (
      <Space orientation="vertical" size="middle" className="full-width">
        <UsageRangePicker value={range} onChange={updateRange} />
        {summary.isLoading ? <Card loading /> : null}
        {summary.isError ? (
          <ApiErrorState title="无法加载用户用量汇总" error={summary.error} onRetry={() => void summary.refetch()} />
        ) : null}
        {summary.data ? (
          <>
            <UsageSummaryCards totals={summary.data.totals} />
            <UsageTrendChart series={summary.data.series} title="用户用量趋势" />
          </>
        ) : null}
        <Card size="small" title="调用明细">
          <UsageFilters value={filters} models={models} onChange={updateFilters} />
          {usage.isError ? (
            <ApiErrorState title="无法加载用户调用明细" error={usage.error} onRetry={() => void usage.refetch()} />
          ) : (
            <UsageRecordTable
              items={usage.data?.items ?? []}
              loading={usage.isLoading || usage.isFetching}
              showAttribution
              onSelect={setSelectedUsage}
              pagination={{
                current: usage.data?.page ?? page,
                pageSize: usage.data?.page_size ?? pageSize,
                total: usage.data?.total ?? 0,
                showSizeChanger: true,
                showTotal: (total) => `共 ${total} 条调用`,
                onChange: (nextPage, nextPageSize) => {
                  setPage(nextPageSize === pageSize ? nextPage : 1);
                  setPageSize(nextPageSize);
                },
              }}
            />
          )}
        </Card>
        <Typography.Text type="secondary">统计按 UTC+8 聚合，金额按币种分别计算。</Typography.Text>
      </Space>
      ) : null}
      <UsageDetailDrawer usage={selectedUsage} onClose={() => setSelectedUsage(null)} />
    </Card>
  );
}
