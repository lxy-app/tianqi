import { keepPreviousData, useQuery } from '@tanstack/react-query';
import {
  getApiKeyPolicy,
  getQuota,
  getUsageSummary,
  listAccountModels,
  listApiKeys,
  listApiKeyRouteGroups,
  listFilteredUsage,
  listUsage,
} from './api';
import type { AccountUsageSummary, UsagePageResponse, UsageQuery } from './types';
import type { UsageListFilters, UsageRangeValue } from '../usage/types';

const accountQueryRoot = ['account'] as const;
export const accountModelsQueryKey = [...accountQueryRoot, 'models'] as const;
export const apiKeysQueryKey = [...accountQueryRoot, 'api-keys'] as const;
export const apiKeyPolicyQueryKey = [
  ...accountQueryRoot,
  'api-key-policy',
] as const;
export const apiKeyRouteGroupsQueryKey = [
  ...accountQueryRoot,
  'api-key-route-groups',
] as const;
export const quotaQueryKey = [...accountQueryRoot, 'quota'] as const;

export function usageQueryKey(query: UsageQuery) {
  return [...accountQueryRoot, 'usage', query] as const;
}

export function useAccountModelsQuery() {
  return useQuery({
    queryKey: accountModelsQueryKey,
    queryFn: ({ signal }) => listAccountModels(signal),
  });
}

export function useApiKeysQuery() {
  return useQuery({
    queryKey: apiKeysQueryKey,
    queryFn: ({ signal }) => listApiKeys(signal),
  });
}

export function useApiKeyPolicyQuery() {
  return useQuery({
    queryKey: apiKeyPolicyQueryKey,
    queryFn: ({ signal }) => getApiKeyPolicy(signal),
  });
}

export function useApiKeyRouteGroupsQuery(enabled = true) {
  return useQuery({
    queryKey: apiKeyRouteGroupsQueryKey,
    queryFn: ({ signal }) => listApiKeyRouteGroups(signal),
    enabled,
    retry: false,
  });
}

export function useQuotaQuery(refreshInterval: number | false = false) {
  return useQuery({
    queryKey: quotaQueryKey,
    queryFn: ({ signal }) => getQuota(signal),
    refetchInterval: refreshInterval,
    refetchIntervalInBackground: false,
    refetchOnWindowFocus: false,
  });
}

export function useUsageQuery(query: UsageQuery) {
  return useQuery({
    queryKey: usageQueryKey(query),
    queryFn: ({ signal }) => listUsage(query, signal),
    placeholderData: keepPreviousData,
  });
}

export function useFilteredUsageQuery(
  query: UsageQuery,
  filters: UsageListFilters,
  enabled = true,
  refreshInterval: number | false = false,
  onSuccess?: (data: UsagePageResponse) => void,
) {
  return useQuery({
    queryKey: [...accountQueryRoot, 'usage', query, filters] as const,
    queryFn: async ({ signal }) => {
      const data = await listFilteredUsage(query, filters, signal);
      onSuccess?.(data);
      return data;
    },
    placeholderData: keepPreviousData,
    refetchInterval: refreshInterval,
    refetchIntervalInBackground: false,
    refetchOnWindowFocus: false,
    enabled,
  });
}

export function useUsageSummaryQuery(
  range: UsageRangeValue,
  enabled = true,
  refreshInterval: number | false = false,
  onSuccess?: (data: AccountUsageSummary) => void,
) {
  return useQuery({
    queryKey: [...accountQueryRoot, 'usage-summary', range] as const,
    queryFn: async ({ signal }) => {
      const data = await getUsageSummary(range, signal);
      onSuccess?.(data);
      return data;
    },
    placeholderData: keepPreviousData,
    staleTime: refreshInterval === false ? 60_000 : Math.min(30_000, refreshInterval),
    refetchInterval: refreshInterval,
    refetchIntervalInBackground: false,
    refetchOnWindowFocus: false,
    enabled,
  });
}
