import { keepPreviousData, useQuery } from '@tanstack/react-query';
import {
  getApiKeyPolicy,
  getQuota,
  listAccountModels,
  listApiKeys,
  listApiKeyRouteGroups,
  listUsage,
} from './api';
import type { UsageQuery } from './types';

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

export function useQuotaQuery() {
  return useQuery({
    queryKey: quotaQueryKey,
    queryFn: ({ signal }) => getQuota(signal),
  });
}

export function useUsageQuery(query: UsageQuery) {
  return useQuery({
    queryKey: usageQueryKey(query),
    queryFn: ({ signal }) => listUsage(query, signal),
    placeholderData: keepPreviousData,
  });
}
