import {
  keepPreviousData,
  useQuery,
  type QueryClient,
} from '@tanstack/react-query';
import {
  tenantApiKeyPolicyQueryKey as governanceTenantApiKeyPolicyQueryKey,
} from '../governance/queries';
import {
  getTenant,
  getTenantApiKeyPolicy,
  listIdentityBindings,
  listTenants,
} from './api';
import type {
  TenantApiKeyPolicy,
  TenantListQuery,
  TenantResponse,
} from './types';

export const tenantsQueryRoot = ['admin', 'tenants'] as const;
export const tenantListQueryKey = [
  ...tenantsQueryRoot,
  'list',
] as const;

export function tenantDetailQueryKey(tenantId: string) {
  return [...tenantsQueryRoot, 'detail', tenantId] as const;
}

export function tenantApiKeyPolicyQueryKey(tenantId: string) {
  return [...tenantsQueryRoot, 'api-key-policy', tenantId] as const;
}

export function tenantIdentityBindingsQueryKey(tenantId: string) {
  return [...tenantsQueryRoot, 'identity-bindings', tenantId] as const;
}

export function useTenantsQuery(
  query: TenantListQuery,
  enabled = true,
) {
  return useQuery({
    queryKey: [...tenantListQueryKey, query] as const,
    queryFn: ({ signal }) => listTenants(query, signal),
    enabled,
    placeholderData: keepPreviousData,
  });
}

export function useTenantQuery(tenantId: string, enabled = true) {
  return useQuery({
    queryKey: tenantDetailQueryKey(tenantId),
    queryFn: ({ signal }) => getTenant(tenantId, signal),
    enabled: enabled && tenantId.length > 0,
  });
}

export function useTenantApiKeyPolicyQuery(
  tenantId: string,
  enabled = true,
) {
  return useQuery({
    queryKey: tenantApiKeyPolicyQueryKey(tenantId),
    queryFn: ({ signal }) => getTenantApiKeyPolicy(tenantId, signal),
    enabled: enabled && tenantId.length > 0,
  });
}

export function useIdentityBindingsQuery(
  tenantId: string,
  enabled = true,
) {
  return useQuery({
    queryKey: tenantIdentityBindingsQueryKey(tenantId),
    queryFn: ({ signal }) => listIdentityBindings(tenantId, signal),
    enabled: enabled && tenantId.length > 0,
  });
}

/**
 * Detail responses are bare TenantResponse while list items are filtered and
 * paginated, so detail cache can be written directly and lists invalidated.
 */
export function applyTenantToCaches(
  queryClient: QueryClient,
  tenant: TenantResponse,
) {
  queryClient.setQueryData(tenantDetailQueryKey(tenant.id), tenant);
  void queryClient.invalidateQueries({ queryKey: tenantListQueryKey });
}

export const userTenantApiKeyPolicyQueryRoot = [
  'admin',
  'governance',
  'user-tenant-api-key-policy',
] as const;

export function applyTenantPolicyToCaches(
  queryClient: QueryClient,
  tenant: Pick<TenantResponse, 'id' | 'slug'>,
  policy: TenantApiKeyPolicy,
) {
  queryClient.setQueryData(
    tenantApiKeyPolicyQueryKey(tenant.id),
    policy,
  );
  queryClient.setQueryData<TenantResponse | undefined>(
    tenantDetailQueryKey(tenant.id),
    (current) =>
      current
        ? { ...current, api_keys_enabled: policy.enabled }
        : current,
  );
  void queryClient.invalidateQueries({
    queryKey: tenantListQueryKey,
  });
  void queryClient.invalidateQueries({
    queryKey: tenantDetailQueryKey(tenant.id),
  });
  // UserDetailPage queries the user's tenant policy under this root prefix.
  void queryClient.invalidateQueries({
    queryKey: userTenantApiKeyPolicyQueryRoot,
  });

  // The legacy single-tenant governance endpoint reads the default tenant's
  // api_keys_enabled column, so keep its cache fresh when default changes.
  if (tenant.slug === 'default') {
    queryClient.setQueryData(
      governanceTenantApiKeyPolicyQueryKey,
      policy,
    );
    void queryClient.invalidateQueries({
      queryKey: governanceTenantApiKeyPolicyQueryKey,
    });
  }
}
