import { apiFetch } from '../../shared/api/client';
import type {
  AdminUsageScope,
  UsageBreakdownResponse,
  UsageDimension,
  UsageOrder,
  UsageRangeValue,
  UsageSummary,
} from './types';
import type { AdminUsagePageResponse, UsageListFilters } from './types';

function queryString(values: Record<string, string | number | undefined>) {
  const params = new URLSearchParams();
  Object.entries(values).forEach(([key, value]) => {
    if (value !== undefined && value !== '') params.set(key, String(value));
  });
  const result = params.toString();
  return result ? `?${result}` : '';
}

function rangeParams(range: UsageRangeValue) {
  return {
    from: range.from,
    to: range.to,
    granularity: range.granularity,
  };
}

export function getAdminUsageSummary(
  range: UsageRangeValue,
  scope: AdminUsageScope = {},
  signal?: AbortSignal,
) {
  return apiFetch<UsageSummary>(
    `/usage/summary${queryString({ ...rangeParams(range), ...scope })}`,
    { signal },
  );
}

export function getAdminUsageBreakdown(
  range: UsageRangeValue,
  dimension: UsageDimension,
  options: {
    scope?: AdminUsageScope;
    orderBy?: UsageOrder;
    currency?: 'CNY' | 'USD';
    page?: number;
    pageSize?: number;
  } = {},
  signal?: AbortSignal,
) {
  return apiFetch<UsageBreakdownResponse>(
    `/usage/breakdown${queryString({
      ...rangeParams(range),
      dimension,
      order_by: options.orderBy,
      currency: options.currency,
      ...options.scope,
      page: options.page ?? 1,
      page_size: options.pageSize ?? 20,
    })}`,
    { signal },
  );
}

export function listAdminUserUsage(
  userId: string,
  filters: UsageListFilters,
  page: number,
  pageSize: number,
  signal?: AbortSignal,
) {
  return apiFetch<AdminUsagePageResponse>(
    `/users/${encodeURIComponent(userId)}/usage${queryString({
      ...filters,
      page,
      page_size: pageSize,
    })}`,
    { signal },
  );
}
