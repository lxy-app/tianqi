import { useQuery } from '@tanstack/react-query';
import { getTenantApiKeyPolicy, listGroups } from './api';

export const tenantApiKeyPolicyQueryKey = [
  'admin',
  'governance',
  'tenant-api-key-policy',
] as const;

export const groupsQueryKey = ['admin', 'governance', 'groups'] as const;

export function useTenantApiKeyPolicyQuery() {
  return useQuery({
    queryKey: tenantApiKeyPolicyQueryKey,
    queryFn: ({ signal }) => getTenantApiKeyPolicy(signal),
  });
}

export function useGroupsQuery(enabled = true) {
  return useQuery({
    queryKey: groupsQueryKey,
    queryFn: ({ signal }) => listGroups(signal),
    enabled,
  });
}
