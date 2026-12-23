import { apiFetch } from '../../shared/api/client';
import type { TenantScopeTenant, TenantScopeTenantListResponse } from './types';

const TENANT_OPTIONS_PAGE_SIZE = 100;
const MAX_TENANT_OPTION_PAGES = 20;

export async function fetchTenantScopeOptions(
  signal?: AbortSignal,
): Promise<TenantScopeTenant[]> {
  const first = await apiFetch<TenantScopeTenantListResponse>(
    `/tenants?page=1&page_size=${TENANT_OPTIONS_PAGE_SIZE}`,
    { signal },
  );
  const items = [...first.items];
  const total = Number.isFinite(first.total) ? first.total : items.length;
  const pageCount = Math.min(
    Math.max(1, Math.ceil(total / TENANT_OPTIONS_PAGE_SIZE)),
    MAX_TENANT_OPTION_PAGES,
  );
  for (let page = 2; page <= pageCount; page += 1) {
    const next = await apiFetch<TenantScopeTenantListResponse>(
      `/tenants?page=${page}&page_size=${TENANT_OPTIONS_PAGE_SIZE}`,
      { signal },
    );
    if (next.items.length === 0) break;
    items.push(...next.items);
  }
  return items;
}
