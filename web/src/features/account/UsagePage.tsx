import { ReloadOutlined } from '@ant-design/icons';
import { Alert, Button, Card, Col, Row, Select, Space, Tag, Typography } from 'antd';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { formatAmount } from '../../shared/money';
import { formatDateTime, formatTimeOnly } from '../../shared/format';
import {
  ModelUsageTable,
  UsageDetailDrawer,
  UsageFilters,
  UsageRangePicker,
  UsageRecordTable,
  UsageSummaryCards,
} from '../usage/components';
import { RealtimeUsageTrendCharts } from '../usage/RealtimeUsageTrendCharts';
import type { UsageRecord } from '../usage/components';
import { createUsageRange, usagePresets, usageRangeError } from '../usage/range';
import type { UsagePreset } from '../usage/range';
import type { UsageListFilters, UsageRangeValue } from '../usage/types';
import { useQuotaQuery, useFilteredUsageQuery, useUsageSummaryQuery } from './queries';
import type { AccountUsageSummary, UsagePageResponse, UsageQuery } from './types';

function initialRange(params: URLSearchParams): UsageRangeValue {
  const from = params.get('from');
  const to = params.get('to');
  const granularityParam = params.get('granularity');
  const granularity = granularityParam === 'hour' ? 'hour' : 'day';
  const preset = params.get('preset');
  const knownPreset = usagePresets.find((item) => item.key === preset)?.key;
  if (knownPreset) {
    const presetGranularity = granularityParam
      ? granularity
      : knownPreset === 'today' || knownPreset === '24h'
        ? 'hour'
        : 'day';
    return createUsageRange(knownPreset, new Date(), presetGranularity);
  }
  if (from && to) {
    const fromDate = new Date(from);
    const toDate = new Date(to);
    if (!Number.isNaN(fromDate.getTime()) && !Number.isNaN(toDate.getTime())) {
      const candidate: UsageRangeValue = { from, to, granularity };
      if (!usageRangeError(candidate)) return candidate;
    }
  }
  return createUsageRange('today', new Date(), 'hour');
}

const refreshOptions = [
  { value: 30_000, label: '30 秒自动刷新' },
  { value: 60_000, label: '1 分钟自动刷新' },
  { value: 300_000, label: '5 分钟自动刷新' },
  { value: 0, label: '关闭自动刷新' },
];

function initialFilters(params: URLSearchParams): UsageListFilters {
  const status = params.get('status');
  const chargeBasis = params.get('charge_basis');
  return {
    logical_model: params.get('model') ?? undefined,
    status: ['pending', 'unknown', 'succeeded', 'failed', 'incomplete'].includes(status ?? '') ? status ?? undefined : undefined,
    charge_basis: ['usage', 'reservation', 'none'].includes(chargeBasis ?? '') ? chargeBasis ?? undefined : undefined,
  };
}

export function UsagePage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const [range, setRange] = useState<UsageRangeValue>(() => initialRange(searchParams));
  const [clock, setClock] = useState(() => Date.now());
  const [refreshInterval, setRefreshInterval] = useState(30_000);
  const [filters, setFilters] = useState<UsageListFilters>(() => initialFilters(searchParams));
  const [query, setQuery] = useState<UsageQuery>({ page: 1, page_size: 20 });
  const [selectedUsage, setSelectedUsage] = useState<UsageRecord | null>(null);
  const [lastGoodSummary, setLastGoodSummary] = useState<AccountUsageSummary | null>(null);
  const [lastGoodUsage, setLastGoodUsage] = useState<UsagePageResponse | null>(null);
  const [lastSuccessfulRefresh, setLastSuccessfulRefresh] = useState(0);
  const effectiveRange = useMemo(
    () => range.preset
      ? createUsageRange(range.preset as UsagePreset, new Date(clock), range.granularity)
      : range,
    [clock, range],
  );
  const validRange = !usageRangeError(effectiveRange);
  const quotaQuery = useQuotaQuery(refreshInterval || false);
  const summaryQuery = useUsageSummaryQuery(
    effectiveRange,
    validRange,
    refreshInterval || false,
    (data) => {
      setLastGoodSummary(data);
      setLastSuccessfulRefresh(Date.now());
    },
  );
  const usageQuery = useFilteredUsageQuery(query, {
    ...filters,
    from: effectiveRange.from,
    to: effectiveRange.to,
  }, validRange, refreshInterval || false, setLastGoodUsage);

  const summary = summaryQuery.data ?? lastGoodSummary;
  const usageData = usageQuery.data ?? lastGoodUsage;
  const lastRefreshAt = summaryQuery.dataUpdatedAt || lastSuccessfulRefresh;
  const refetchQuota = quotaQuery.refetch;
  const refetchSummary = summaryQuery.refetch;
  const refetchUsage = usageQuery.refetch;

  useEffect(() => {
    if (!refreshInterval) return undefined;
    const timer = window.setInterval(() => {
      if (document.visibilityState === 'visible') setClock(Date.now());
    }, refreshInterval);
    return () => window.clearInterval(timer);
  }, [refreshInterval]);

  const updateUrl = (nextRange: UsageRangeValue, nextFilters: UsageListFilters) => {
    const next = new URLSearchParams(searchParams);
    next.set('from', nextRange.from);
    next.set('to', nextRange.to);
    next.set('granularity', nextRange.granularity);
    if (nextRange.preset) next.set('preset', nextRange.preset);
    else next.delete('preset');
    if (nextFilters.logical_model) next.set('model', nextFilters.logical_model);
    else next.delete('model');
    if (nextFilters.status) next.set('status', nextFilters.status);
    else next.delete('status');
    if (nextFilters.charge_basis) next.set('charge_basis', nextFilters.charge_basis);
    else next.delete('charge_basis');
    setSearchParams(next, { replace: true });
  };

  const updateRange = (nextRange: UsageRangeValue) => {
    setRange(nextRange);
    setQuery((current) => ({ ...current, page: 1 }));
    updateUrl(nextRange, filters);
  };

  const updateFilters = (nextFilters: UsageListFilters) => {
    setFilters(nextFilters);
    setQuery((current) => ({ ...current, page: 1 }));
    updateUrl(effectiveRange, nextFilters);
  };

  const models = summary?.by_model.map((model) => model.logical_model) ?? [];

  const refreshNow = useCallback(() => {
    if (!validRange) return;
    const now = Date.now();
    const nextRange = range.preset
      ? createUsageRange(range.preset as UsagePreset, new Date(now), range.granularity)
      : range;
    const rangeChanged = nextRange.from !== effectiveRange.from || nextRange.to !== effectiveRange.to;
    setClock(now);
    void refetchQuota();
    if (!rangeChanged) {
      void refetchSummary();
      void refetchUsage();
    }
  }, [effectiveRange.from, effectiveRange.to, range, refetchQuota, refetchSummary, refetchUsage, validRange]);

  useEffect(() => {
    if (!refreshInterval) return undefined;
    const handleVisibility = () => {
      if (document.visibilityState === 'visible') refreshNow();
    };
    document.addEventListener('visibilitychange', handleVisibility);
    return () => document.removeEventListener('visibilitychange', handleVisibility);
  }, [refreshInterval, refreshNow]);

  return (
    <Space orientation="vertical" size="middle" className="full-width usage-page">
      <div className="usage-page__toolbar">
        <div>
          <Typography.Title level={4}>额度与用量</Typography.Title>
          <Typography.Text type="secondary">
            准实时监控 Token 与费用消耗，快速定位高峰时段。
          </Typography.Text>
        </div>
        <Space wrap>
          <Select
            aria-label="自动刷新频率"
            value={refreshInterval}
            options={refreshOptions}
            onChange={(value) => {
              setRefreshInterval(value);
              if (value) refreshNow();
            }}
            className="usage-auto-refresh-select"
          />
          <Button
            type="primary"
            aria-label="立即刷新"
            icon={<ReloadOutlined />}
            loading={summaryQuery.isFetching}
            onClick={refreshNow}
          >
            立即刷新
          </Button>
        </Space>
      </div>
      <div className="usage-page__filters">
        <UsageRangePicker value={effectiveRange} onChange={updateRange} />
      </div>
      <Typography.Text type="secondary" className="usage-page__range-caption">
        统计按 UTC+8 {effectiveRange.granularity === 'hour' ? '自然小时' : '自然日'}聚合；已确认 Token 不包含上游未返回的用量。
      </Typography.Text>

      {quotaQuery.isError && quotaQuery.data ? (
        <Alert type="warning" showIcon title="余额刷新失败，当前展示上一次成功获取的余额。" />
      ) : null}
      <Card title="余额（按计价币种，不换汇）" loading={quotaQuery.isPending && !quotaQuery.data}>
        {quotaQuery.isError && !quotaQuery.data ? (
          <ApiErrorState
            title="无法加载余额"
            error={quotaQuery.error}
            onRetry={() => void quotaQuery.refetch()}
          />
        ) : quotaQuery.data ? (
          <Row gutter={[16, 16]}>
            {quotaQuery.data.accounts.map((account) => {
              const insufficient = account.available_micros < 0;
              return (
                <Col xs={24} md={12} key={account.currency}>
                  <Card size="small" className={insufficient ? 'usage-balance-card usage-balance-card--danger' : 'usage-balance-card'}>
                    <Space orientation="vertical" size={4} className="full-width">
                      <Space wrap>
                        <Typography.Text strong>{account.currency} 可用余额</Typography.Text>
                        {insufficient ? <Tag color="red">余额不足</Tag> : null}
                      </Space>
                      <Typography.Title level={3} className={insufficient ? 'usage-danger-text' : undefined}>
                        {formatAmount(account.available_micros, account.currency)}
                      </Typography.Title>
                      <Typography.Text type="secondary">
                        余额 {formatAmount(account.balance_micros, account.currency)} · 预留中 {formatAmount(account.reserved_micros, account.currency)}
                      </Typography.Text>
                      {insufficient ? (
                        <Alert type="warning" showIcon title="余额不足，后续调用会被拒绝，请联系管理员调整额度。" />
                      ) : (
                        <Typography.Text type="secondary">预留中是进行中或结果未知调用冻结的金额，结算后自动释放。</Typography.Text>
                      )}
                    </Space>
                  </Card>
                </Col>
              );
            })}
          </Row>
        ) : null}
      </Card>

      {summaryQuery.isLoading && !summary ? <Card loading title="用量汇总" /> : null}
      {summaryQuery.isError && !summary ? (
        <ApiErrorState
          title="无法加载用量汇总"
          error={summaryQuery.error}
          onRetry={() => void summaryQuery.refetch()}
        />
      ) : null}
      {summaryQuery.isError && summary ? (
        <Alert
          type="warning"
          showIcon
          title="自动刷新失败，当前展示上一次成功获取的数据。"
          action={<Button size="small" onClick={refreshNow}>重试</Button>}
        />
      ) : null}
      {summary ? (
        <>
          <div className="usage-page__section-heading">
            <Typography.Title level={5}>用量汇总</Typography.Title>
            <Typography.Text type="secondary">
              {effectiveRange.preset === 'today' ? '今日 00:00 — 现在' : `数据截至 ${formatDateTime(summary.generated_at)}`}
            </Typography.Text>
          </div>
          <UsageSummaryCards totals={summary.totals} />
          <RealtimeUsageTrendCharts
            series={summary.series}
            granularity={summary.range.granularity === 'hour' ? 'hour' : 'day'}
            generatedAt={summary.generated_at}
            isFetching={summaryQuery.isFetching}
          />
          <Card title="按模型分布" extra={<Typography.Text type="secondary">点击模型查看明细</Typography.Text>}>
            <ModelUsageTable
              items={summary.by_model}
              onSelect={(model) => {
                updateFilters({ ...filters, logical_model: model.logical_model });
                const details = document.getElementById('usage-details');
                if (details && typeof details.scrollIntoView === 'function') {
                  details.scrollIntoView({ behavior: 'smooth', block: 'start' });
                }
              }}
            />
          </Card>
        </>
      ) : null}

      <Card
        id="usage-details"
        title="调用明细"
        extra={<Typography.Text type="secondary">时间范围与上方统计一致</Typography.Text>}
      >
        <UsageFilters value={filters} models={models} onChange={updateFilters} />
        {usageQuery.isError && usageData ? (
          <Alert
            type="warning"
            showIcon
            title="调用明细刷新失败，当前展示上一次成功获取的数据。"
            action={<Button size="small" onClick={() => void usageQuery.refetch()}>重试</Button>}
          />
        ) : null}
        {usageQuery.isError && !usageData ? (
          <ApiErrorState
            title="无法加载调用明细"
            error={usageQuery.error}
            onRetry={() => void usageQuery.refetch()}
          />
        ) : (
          <UsageRecordTable
            items={usageData?.items ?? []}
            loading={usageQuery.isLoading || usageQuery.isFetching}
            onSelect={setSelectedUsage}
            pagination={{
              current: usageData?.page ?? query.page,
              pageSize: usageData?.page_size ?? query.page_size,
              total: usageData?.total ?? 0,
              showSizeChanger: true,
              showTotal: (total) => `共 ${total} 条调用`,
              onChange: (page, pageSize) => {
                setQuery((current) => ({
                  page: pageSize === current.page_size ? page : 1,
                  page_size: pageSize,
                }));
              },
            }}
          />
        )}
      </Card>

      <Typography.Text type="secondary" className="usage-page__footer">
        <span className={refreshInterval && !summaryQuery.isError ? 'usage-page__live-dot' : 'usage-page__live-dot usage-page__live-dot--off'} aria-hidden="true" />
        最后刷新 {lastRefreshAt ? formatTimeOnly(new Date(lastRefreshAt).toISOString()) : '—'}
        {summary ? ` · 数据截至 ${formatTimeOnly(summary.generated_at)}（UTC+8）` : ''}
        {' · Token 为已确认用量，费用为已结算扣费；进行中与未结算数据单独展示。'}
      </Typography.Text>
      <Typography.Text type="secondary" className="usage-page__footer">
        统计范围：{effectiveRange.preset === 'today'
          ? '今日 00:00 至现在'
          : `${formatDateTime(effectiveRange.from)} 至 ${formatDateTime(effectiveRange.to)}（左闭右开）`}。按预留扣费的金额是上界估算，单独列示。页面转入后台后暂停自动刷新。
      </Typography.Text>
      <UsageDetailDrawer usage={selectedUsage} onClose={() => setSelectedUsage(null)} />
    </Space>
  );
}
