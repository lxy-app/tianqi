import { Alert, Button, Card, Col, Pagination, Row, Select, Space, Tabs, Typography } from 'antd';
import { useRef, useState } from 'react';
import { useSearchParams } from 'react-router-dom';
import { ApiErrorState } from '../../shared/components/ApiErrorState';
import { formatAmount } from '../../shared/money';
import { TenantScopeSelect } from '../tenant-scope/TenantScopeSelect';
import { useTenantScope } from '../tenant-scope/useTenantScope';
import {
  ModelUsageTable,
  UsageDataTimestamp,
  UsageRangePicker,
  UsageSummaryCards,
  UsageTrendChart,
  UserUsageTable,
} from './components';
import { breakdownModels, breakdownUsers } from './breakdown';
import { createUsageRange, usageRangeError } from './range';
import { useAdminUsageBreakdownQuery, useAdminUsageSummaryQuery } from './queries';
import type { UsageOrder, UsageRangeValue } from './types';

type UsageBreakdownDimension = 'user' | 'model';

function initialRange(params: URLSearchParams): UsageRangeValue {
  const from = params.get('from');
  const to = params.get('to');
  if (from && to && !Number.isNaN(new Date(from).getTime()) && !Number.isNaN(new Date(to).getTime())) {
    return {
      from,
      to,
      granularity: params.get('granularity') === 'hour' ? 'hour' : 'day',
    };
  }
  return createUsageRange('30d');
}

function selectedBreakdownDimension(params: URLSearchParams): UsageBreakdownDimension {
  return params.get('dimension') === 'model' ? 'model' : 'user';
}

export function AdminUsagePage() {
  const [searchParams, setSearchParams] = useSearchParams();
  const tenantScope = useTenantScope();
  const [range, setRange] = useState<UsageRangeValue>(() => initialRange(searchParams));
  const [userId, setUserId] = useState(searchParams.get('user_id') ?? undefined);
  const [modelId, setModelId] = useState(searchParams.get('logical_model_id') ?? undefined);
  const [orderBy, setOrderBy] = useState<UsageOrder>('tokens_total');
  const [currency, setCurrency] = useState<'CNY' | 'USD'>('CNY');
  const [userPage, setUserPage] = useState(1);
  const [modelPage, setModelPage] = useState(1);
  const breakdownRef = useRef<HTMLDivElement>(null);
  const activeDimension = selectedBreakdownDimension(searchParams);
  const validRange = !usageRangeError(range);
  // Usage API treats tenant_id=None as all-platform, so default scope must
  // resolve the explicit UUID of the default tenant before querying.
  const effectiveTenantId = tenantScope.isPlatformAdmin
    ? (tenantScope.tenantId ?? tenantScope.defaultTenant?.id)
    : tenantScope.tenantId;
  const usageScopeReady = !tenantScope.isPlatformAdmin || Boolean(effectiveTenantId);
  const tenantScopeUnresolvedError =
    tenantScope.isPlatformAdmin &&
    !effectiveTenantId &&
    !tenantScope.tenantsQuery.isPending;
  const tenantScopeField = effectiveTenantId
    ? { tenant_id: effectiveTenantId }
    : {};
  const scope = {
    user_id: userId,
    logical_model_id: modelId,
    ...tenantScopeField,
  };
  const summaryQuery = useAdminUsageSummaryQuery(
    range,
    scope,
    validRange && usageScopeReady,
  );
  const userBreakdown = useAdminUsageBreakdownQuery(
    range,
    'user',
    {
      scope: { logical_model_id: modelId, ...tenantScopeField },
      orderBy,
      currency: orderBy === 'charged' ? currency : undefined,
      page: userPage,
      pageSize: 20,
    },
    validRange && usageScopeReady,
  );
  const modelBreakdown = useAdminUsageBreakdownQuery(
    range,
    'model',
    {
      scope: { user_id: userId, ...tenantScopeField },
      orderBy,
      currency: orderBy === 'charged' ? currency : undefined,
      page: modelPage,
      pageSize: 20,
    },
    validRange && usageScopeReady,
  );

  const syncUrl = (nextRange: UsageRangeValue, nextUserId?: string, nextModelId?: string) => {
    const next = new URLSearchParams(searchParams);
    next.set('from', nextRange.from);
    next.set('to', nextRange.to);
    next.set('granularity', nextRange.granularity);
    if (nextUserId) next.set('user_id', nextUserId);
    else next.delete('user_id');
    if (nextModelId) next.set('logical_model_id', nextModelId);
    else next.delete('logical_model_id');
    setSearchParams(next, { replace: true });
  };

  const updateDimension = (dimension: UsageBreakdownDimension) => {
    const next = new URLSearchParams(searchParams);
    if (dimension === 'model') next.set('dimension', 'model');
    else next.delete('dimension');
    setSearchParams(next, { replace: true, preventScrollReset: true });
  };

  const scrollToBreakdown = () => {
    const element = breakdownRef.current;
    if (!element) return;
    element.focus({ preventScroll: true });
    if (typeof element.scrollIntoView === 'function') element.scrollIntoView({ block: 'start' });
  };

  const updateRange = (nextRange: UsageRangeValue) => {
    setRange(nextRange);
    setUserPage(1);
    setModelPage(1);
    syncUrl(nextRange, userId, modelId);
  };
  const updateUser = (nextUserId?: string) => {
    setUserId(nextUserId);
    setUserPage(1);
    setModelPage(1);
    syncUrl(range, nextUserId, modelId);
  };
  const updateModel = (nextModelId?: string) => {
    setModelId(nextModelId);
    setUserPage(1);
    setModelPage(1);
    syncUrl(range, userId, nextModelId);
  };

  const users = breakdownUsers(userBreakdown.data?.items ?? []);
  const models = breakdownModels(modelBreakdown.data?.items ?? []);
  const totals = summaryQuery.data?.totals;
  const outstanding = totals?.amounts.filter((amount) => amount.reserved_outstanding_micros > 0) ?? [];

  return (
    <div className="full-width usage-page admin-usage-page">
      <div className="admin-usage-controls">
        <div className="usage-page__toolbar">
          <Typography.Text type="secondary">按用户和模型查看已确认 Token、扣费与调用质量。</Typography.Text>
          <UsageRangePicker value={range} onChange={updateRange} />
        </div>

        <Card size="small" className="usage-scope-card">
          <TenantScopeSelect
            style={{ marginBottom: 12 }}
            resetParamsOnChange={['user_id', 'logical_model_id']}
            onTenantChange={() => {
              setUserId(undefined);
              setModelId(undefined);
              setUserPage(1);
              setModelPage(1);
            }}
          />
          <Row gutter={[12, 12]} align="middle">
            <Col xs={24} md={8}>
              <Select
                id="admin-usage-user-filter"
                aria-label="按用户筛选用量"
                allowClear
                showSearch
                placeholder="全部用户（按姓名或邮箱搜索）"
                value={userId}
                options={users.map((user) => ({
                  value: user.user_id,
                  label: `${user.display_name}${user.email ? `（${user.email}）` : ''}`,
                }))}
                onChange={updateUser}
                className="full-width"
                notFoundContent="榜单加载后可选择用户"
              />
            </Col>
            <Col xs={24} md={8}>
              <Select
                id="admin-usage-model-filter"
                aria-label="按模型筛选用量"
                allowClear
                showSearch
                placeholder="全部模型"
                value={modelId}
                options={models.map((model) => ({
                  value: model.logical_model_id,
                  label: model.model_display_name || model.model_name || model.logical_model,
                }))}
                onChange={updateModel}
                className="full-width"
              />
            </Col>
            <Col xs={24} md={8}>
              <Space wrap>
                <Select
                  id="admin-usage-order"
                  aria-label="榜单排序方式"
                  value={orderBy}
                  options={[
                    { value: 'tokens_total', label: '按 Token 排序' },
                    { value: 'calls', label: '按请求数排序' },
                    { value: 'charged', label: '按扣费排序' },
                  ]}
                  onChange={(value) => {
                    setOrderBy(value);
                    setUserPage(1);
                    setModelPage(1);
                  }}
                />
                {orderBy === 'charged' ? (
                  <Select
                    id="admin-usage-currency"
                    aria-label="扣费排序币种"
                    value={currency}
                    options={[{ value: 'CNY', label: 'CNY' }, { value: 'USD', label: 'USD' }]}
                    onChange={setCurrency}
                  />
                ) : null}
                <Button
                  onClick={() => {
                    void summaryQuery.refetch();
                    void userBreakdown.refetch();
                    void modelBreakdown.refetch();
                  }}
                >
                  刷新
                </Button>
              </Space>
            </Col>
          </Row>
        </Card>
      </div>

      {tenantScopeUnresolvedError ? (
        <Alert
          type="error"
          showIcon
          title="无法确定默认租户范围"
          description="租户目录加载失败或缺少 default 租户，已暂停用量查询，避免把全平台汇总误显示为默认租户。"
          action={
            <Button
              size="small"
              onClick={() => void tenantScope.tenantsQuery.refetch()}
            >
              重试租户目录
            </Button>
          }
        />
      ) : null}
      {tenantScope.isPlatformAdmin &&
      !effectiveTenantId &&
      tenantScope.tenantsQuery.isPending ? (
        <Card loading title="用量汇总" />
      ) : null}

      {summaryQuery.isLoading ? <Card loading title="用量汇总" /> : null}
      {summaryQuery.isError ? (
        <ApiErrorState title="无法加载管理端用量汇总" error={summaryQuery.error} onRetry={() => void summaryQuery.refetch()} />
      ) : null}
      {summaryQuery.data ? (
        <>
          <div className="usage-page__section-heading">
            <Typography.Title level={5}>全局汇总</Typography.Title>
            <UsageDataTimestamp summary={summaryQuery.data} />
          </div>
          <UsageSummaryCards totals={summaryQuery.data.totals} />
          {outstanding.length > 0 ? (
            <Alert
              type="warning"
              showIcon
              title="存在占用中的预留金额"
              description={outstanding.map((amount) => `${amount.currency}：${amount.calls_unsettled} 笔未结算，预留 ${formatAmount(amount.reserved_outstanding_micros, amount.currency)}`).join('；')}
            />
          ) : null}
          <UsageTrendChart series={summaryQuery.data.series} title="全局用量趋势" />
        </>
      ) : null}

      <Card
        ref={breakdownRef}
        className="usage-breakdown-card"
        role="region"
        aria-label="用量榜单"
        tabIndex={-1}
      >
        <Tabs
          activeKey={activeDimension}
          destroyOnHidden
          onChange={(key) => {
            if (key === 'user' || key === 'model') updateDimension(key);
          }}
          items={[
            {
              key: 'user',
              label: `按用户${userBreakdown.data ? `（${userBreakdown.data.total}）` : ''}`,
              children: userBreakdown.isError ? (
                <ApiErrorState title="无法加载用户用量榜单" error={userBreakdown.error} onRetry={() => void userBreakdown.refetch()} />
              ) : (
                <>
                  <UserUsageTable items={users} loading={userBreakdown.isLoading || userBreakdown.isFetching} />
                  {userBreakdown.data && userBreakdown.data.total > 20 ? (
                    <Pagination
                      className="usage-breakdown-pagination"
                      current={userPage}
                      pageSize={20}
                      total={userBreakdown.data.total}
                      onChange={(page) => {
                        setUserPage(page);
                        scrollToBreakdown();
                      }}
                      showSizeChanger={false}
                    />
                  ) : null}
                </>
              ),
            },
            {
              key: 'model',
              label: `按模型${modelBreakdown.data ? `（${modelBreakdown.data.total}）` : ''}`,
              children: modelBreakdown.isError ? (
                <ApiErrorState title="无法加载模型用量榜单" error={modelBreakdown.error} onRetry={() => void modelBreakdown.refetch()} />
              ) : (
                <>
                  <ModelUsageTable items={models} loading={modelBreakdown.isLoading || modelBreakdown.isFetching} />
                  {modelBreakdown.data && modelBreakdown.data.total > 20 ? (
                    <Pagination
                      className="usage-breakdown-pagination"
                      current={modelPage}
                      pageSize={20}
                      total={modelBreakdown.data.total}
                      onChange={(page) => {
                        setModelPage(page);
                        scrollToBreakdown();
                      }}
                      showSizeChanger={false}
                    />
                  ) : null}
                </>
              ),
            },
          ]}
        />
      </Card>
    </div>
  );
}
