import { keepPreviousData, useQuery } from '@tanstack/react-query';
import {
  getAdminUsageBreakdown,
  getAdminUsageSummary,
  listAdminUserUsage,
} from './api';
import type {
  AdminUsageScope,
  UsageDimension,
  UsageListFilters,
  UsageOrder,
  UsageRangeValue,
} from './types';

export function adminUsageSummaryQueryKey(
  range: UsageRangeValue,
  scope: AdminUsageScope,
) {
  return [
    'admin',
    'usage',
    'summary',
    range,
    { ...scope, tenant_id: scope.tenant_id ?? null },
  ] as const;
}

export function adminUsageBreakdownQueryKey(
  range: UsageRangeValue,
  dimension: UsageDimension,
  options: {
    scope?: AdminUsageScope;
    orderBy?: UsageOrder;
    currency?: 'CNY' | 'USD';
    page?: number;
    pageSize?: number;
  },
) {
  return [
    'admin',
    'usage',
    'breakdown',
    range,
    dimension,
    {
      ...options,
      scope: {
        ...options.scope,
        tenant_id: options.scope?.tenant_id ?? null,
      },
    },
  ] as const;
}

export function useAdminUsageSummaryQuery(
  range: UsageRangeValue,
  scope: AdminUsageScope = {},
  enabled = true,
) {
  return useQuery({
    queryKey: adminUsageSummaryQueryKey(range, scope),
    queryFn: ({ signal }) => getAdminUsageSummary(range, scope, signal),
    placeholderData: keepPreviousData,
    staleTime: 60_000,
    enabled,
  });
}

export function useAdminUsageBreakdownQuery(
  range: UsageRangeValue,
  dimension: UsageDimension,
  options: {
    scope?: AdminUsageScope;
    orderBy?: UsageOrder;
    currency?: 'CNY' | 'USD';
    page?: number;
    pageSize?: number;
  } = {},
  enabled = true,
) {
  return useQuery({
    queryKey: adminUsageBreakdownQueryKey(range, dimension, options),
    queryFn: ({ signal }) =>
      getAdminUsageBreakdown(range, dimension, options, signal),
    placeholderData: keepPreviousData,
    staleTime: 60_000,
    enabled,
  });
}

export function useAdminUserUsageQuery(
  userId: string,
  filters: UsageListFilters,
  page: number,
  pageSize: number,
  enabled = true,
) {
  return useQuery({
    queryKey: ['admin', 'users', 'usage', userId, filters, page, pageSize] as const,
    queryFn: ({ signal }) =>
      listAdminUserUsage(userId, filters, page, pageSize, signal),
    placeholderData: keepPreviousData,
    enabled: enabled && userId.length > 0,
  });
}
