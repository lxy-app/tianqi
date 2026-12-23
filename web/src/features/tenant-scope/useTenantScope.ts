import { useQuery } from '@tanstack/react-query';
import { useContext } from 'react';
import { useSearchParams } from 'react-router-dom';
import { SessionContext } from '../auth/session-context';
import { fetchTenantScopeOptions } from './api';
import type { TenantScopeTenant } from './types';

export const TENANT_SCOPE_SEARCH_PARAM = 'tenant_id';
export const DEFAULT_TENANT_SLUG = 'default';
export const DEFAULT_TENANT_SCOPE_KEY = 'default';

export const tenantScopeOptionsQueryKey = [
  'admin',
  'tenant-scope',
  'tenants',
] as const;

const EMPTY_TENANTS: TenantScopeTenant[] = [];

export function normalizeTenantScopeParam(
  value: string | null,
): string | undefined {
  const trimmed = value?.trim();
  return trimmed ? trimmed : undefined;
}

/**
 * URL query `tenant_id` is authoritative for platform_admin. Non-admin roles
 * stay in the default platform scope and never send tenant_id to admin APIs.
 */
export function resolveTenantScopeTenantId(
  searchParams: URLSearchParams,
  isPlatformAdmin: boolean,
): string | undefined {
  if (!isPlatformAdmin) return undefined;
  return normalizeTenantScopeParam(
    searchParams.get(TENANT_SCOPE_SEARCH_PARAM),
  );
}

/**
 * Preserves existing URL params such as `tab` and only updates `tenant_id`.
 */
export function buildTenantScopeSearchParams(
  current: URLSearchParams,
  nextTenantId: string | undefined,
  resetParams: readonly string[] = [],
): URLSearchParams {
  const next = new URLSearchParams(current);
  const normalized = normalizeTenantScopeParam(nextTenantId ?? null);
  if (normalized) {
    next.set(TENANT_SCOPE_SEARCH_PARAM, normalized);
  } else {
    next.delete(TENANT_SCOPE_SEARCH_PARAM);
  }
  for (const key of resetParams) {
    next.delete(key);
  }
  return next;
}

const UUID_PATTERN =
  /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/**
 * Resolves a tenant slug (such as asset.tenant) or UUID to a tenant UUID from
 * the /tenants option list. UUID inputs resolve immediately without options.
 */
export function resolveTenantOptionId(
  tenantRef: string | undefined,
  tenants: TenantScopeTenant[],
): string | undefined {
  const normalized = tenantRef?.trim();
  if (!normalized) return undefined;
  const match = tenants.find(
    (tenant) => tenant.slug === normalized || tenant.id === normalized,
  );
  if (match) return match.id;
  return UUID_PATTERN.test(normalized) ? normalized : undefined;
}

export function useTenantScopeOptionsQuery(enabled: boolean) {
  return useQuery({
    queryKey: tenantScopeOptionsQueryKey,
    queryFn: ({ signal }) => fetchTenantScopeOptions(signal),
    enabled,
  });
}

/** API/query-key value: undefined means backend default tenant (None=default). */
export function useTenantScope() {
  const session = useContext(SessionContext);
  const isPlatformAdmin =
    session?.user.roles.includes('platform_admin') ?? false;
  const [searchParams, setSearchParams] = useSearchParams();
  const tenantId = resolveTenantScopeTenantId(searchParams, isPlatformAdmin);

  const tenantsQuery = useTenantScopeOptionsQuery(isPlatformAdmin);

  const tenants = tenantsQuery.data ?? EMPTY_TENANTS;
  const defaultTenant = tenants.find(
    (tenant) => tenant.slug === DEFAULT_TENANT_SLUG,
  );
  const selectedTenant = tenantId
    ? tenants.find((tenant) => tenant.id === tenantId)
    : defaultTenant;

  const setTenantId = (
    nextTenantId: string | undefined,
    resetParams?: readonly string[],
  ) => {
    setSearchParams(
      (current) =>
        buildTenantScopeSearchParams(current, nextTenantId, resetParams),
      { replace: false },
    );
  };

  return {
    isPlatformAdmin,
    /** Explicit tenant UUID; undefined selects backend default tenant. */
    tenantId,
    /** React key segment used to reset scoped view state on tenant change. */
    scopeKey: tenantId ?? DEFAULT_TENANT_SCOPE_KEY,
    defaultTenant,
    selectedTenant,
    tenants,
    tenantsQuery,
    setTenantId,
  };
}
