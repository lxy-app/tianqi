import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { assetListQueryKey } from '../assets/queries';
import {
  fetchAllGroupMembers,
  fetchUserDirectoryOptions,
} from '../groups/memberDirectory';
import {
  getScopedTenantApiKeyPolicy,
  getUserTenantApiKeyPolicy,
  getTenantApiKeyPolicy,
  listGroupMembers,
  listGroups,
  listRouteSummaries,
  routeCoverageListQuery,
} from './api';
import type { GroupMembersQuery } from './types';

export const tenantApiKeyPolicyQueryKey = [
  'admin',
  'governance',
  'tenant-api-key-policy',
] as const;

export const userTenantApiKeyPolicyQueryKey = (userId: string) =>
  ['admin', 'governance', 'user-tenant-api-key-policy', userId] as const;

export const groupsQueryKey = [
  'admin',
  'governance',
  'groups',
  { tenant_id: null },
] as const;

export function groupsQueryKeyFor(tenantId?: string) {
  return [
    'admin',
    'governance',
    'groups',
    { tenant_id: tenantId ?? null },
  ] as const;
}

export function scopedTenantApiKeyPolicyQueryKey(tenantId: string) {
  return [
    'admin',
    'governance',
    'tenant-api-key-policy',
    { tenant_id: tenantId },
  ] as const;
}

export function useTenantApiKeyPolicyQuery(enabled = true) {
  return useQuery({
    queryKey: tenantApiKeyPolicyQueryKey,
    queryFn: ({ signal }) => getTenantApiKeyPolicy(signal),
    enabled,
  });
}

export function useScopedTenantApiKeyPolicyQuery(
  tenantId: string,
  enabled = true,
) {
  return useQuery({
    queryKey: scopedTenantApiKeyPolicyQueryKey(tenantId),
    queryFn: ({ signal }) => getScopedTenantApiKeyPolicy(tenantId, signal),
    enabled: enabled && tenantId.length > 0,
  });
}

export function useUserTenantApiKeyPolicyQuery(userId: string) {
  return useQuery({
    queryKey: userTenantApiKeyPolicyQueryKey(userId),
    queryFn: ({ signal }) => getUserTenantApiKeyPolicy(userId, signal),
    enabled: userId.length > 0,
  });
}

export function useGroupsQuery(enabled = true, tenantId?: string) {
  return useQuery({
    queryKey: groupsQueryKeyFor(tenantId),
    queryFn: ({ signal }) => listGroups(signal, tenantId),
    enabled,
  });
}

export const routeCoverageQueryKey = assetListQueryKey(
  'route',
  routeCoverageListQuery,
);

export function routeCoverageQueryKeyFor(tenantId?: string) {
  return assetListQueryKey('route', {
    ...routeCoverageListQuery,
    tenant_id: tenantId,
  });
}

export function useRouteCoverageQuery(enabled = true, tenantId?: string) {
  return useQuery({
    queryKey: routeCoverageQueryKeyFor(tenantId),
    queryFn: ({ signal }) => listRouteSummaries(signal, tenantId),
    enabled,
  });
}

export function groupMembersQueryRoot(groupId: string) {
  return ['admin', 'governance', 'group-members', groupId] as const;
}

export function groupMembersQueryKey(
  groupId: string,
  query: GroupMembersQuery,
) {
  return [...groupMembersQueryRoot(groupId), 'page', query] as const;
}

export function groupMemberSnapshotQueryKey(groupId: string) {
  return [...groupMembersQueryRoot(groupId), 'snapshot'] as const;
}

export function userDirectoryOptionsQueryKey(
  query: string,
  tenantId?: string,
) {
  return [
    'admin',
    'governance',
    'user-directory-options',
    query,
    { tenant_id: tenantId },
  ] as const;
}

export function useGroupMembersQuery(
  groupId: string,
  query: GroupMembersQuery,
  enabled = true,
) {
  return useQuery({
    queryKey: groupMembersQueryKey(groupId, query),
    queryFn: ({ signal }) => listGroupMembers(groupId, query, signal),
    enabled: enabled && groupId.length > 0,
    placeholderData: keepPreviousData,
  });
}

export function useAllGroupMembersQuery(
  groupId: string,
  enabled = true,
) {
  return useQuery({
    queryKey: groupMemberSnapshotQueryKey(groupId),
    queryFn: ({ signal }) => fetchAllGroupMembers(groupId, signal),
    enabled: enabled && groupId.length > 0,
    retry: false,
  });
}

export function useUserDirectoryOptionsQuery(
  query: string,
  enabled = true,
  tenantId?: string,
) {
  return useQuery({
    queryKey: userDirectoryOptionsQueryKey(query, tenantId),
    queryFn: ({ signal }) =>
      fetchUserDirectoryOptions(query, signal, tenantId),
    // Only fetch once the effective tenant UUID (including default tenant's
    // UUID) is known; never issue a platform-wide users request.
    enabled: enabled && Boolean(tenantId),
    // Keep previous search options only within the same tenant so dropdown
    // nodes stay mounted during search, without cross-tenant candidate bleed.
    placeholderData: (previousData, previousQuery) => {
      const prevScope = previousQuery?.queryKey[4] as
        | { tenant_id?: string }
        | undefined;
      return prevScope?.tenant_id === tenantId ? previousData : undefined;
    },
  });
}
