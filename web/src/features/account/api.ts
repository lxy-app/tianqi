import { sameOriginFetch } from '../../shared/api/client';
import type {
  AccountModelListResponse,
  ApiKeyListResponse,
  ApiKeyPolicyResponse,
  ApiKeyRouteGroupListResponse,
  CreateApiKeyRequest,
  CreateApiKeyResponse,
  QuotaResponse,
  UsagePageResponse,
  UsageQuery,
} from './types';
import type { AccountUsageSummary } from './types';
import type { UsageListFilters, UsageRangeValue } from '../usage/types';

const ACCOUNT_API_BASE = '/api/me/v1';

export function listAccountModels(signal?: AbortSignal) {
  return sameOriginFetch<AccountModelListResponse>(
    `${ACCOUNT_API_BASE}/models`,
    { signal },
  );
}

export function listApiKeys(signal?: AbortSignal) {
  return sameOriginFetch<ApiKeyListResponse>(`${ACCOUNT_API_BASE}/api-keys`, {
    signal,
  });
}

export function getApiKeyPolicy(signal?: AbortSignal) {
  return sameOriginFetch<ApiKeyPolicyResponse>(
    `${ACCOUNT_API_BASE}/api-key-policy`,
    { signal },
  );
}

export function listApiKeyRouteGroups(signal?: AbortSignal) {
  return sameOriginFetch<ApiKeyRouteGroupListResponse>(
    `${ACCOUNT_API_BASE}/api-key-route-groups`,
    { signal },
  );
}

export function createApiKey(input: CreateApiKeyRequest) {
  return sameOriginFetch<CreateApiKeyResponse>(`${ACCOUNT_API_BASE}/api-keys`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(input),
  });
}

export function revokeApiKey(id: string) {
  return sameOriginFetch<void>(
    `${ACCOUNT_API_BASE}/api-keys/${encodeURIComponent(id)}/revoke`,
    { method: 'POST' },
  );
}

export function getQuota(signal?: AbortSignal) {
  return sameOriginFetch<QuotaResponse>(`${ACCOUNT_API_BASE}/quota`, { signal });
}

export function listUsage(query: UsageQuery, signal?: AbortSignal) {
  const params = new URLSearchParams({
    page: String(query.page),
    page_size: String(query.page_size),
  });
  return sameOriginFetch<UsagePageResponse>(
    `${ACCOUNT_API_BASE}/usage?${params.toString()}`,
    { signal },
  );
}

export function getUsageSummary(
  range: UsageRangeValue,
  signal?: AbortSignal,
) {
  const params = new URLSearchParams({
    from: range.from,
    to: range.to,
    granularity: range.granularity,
  });
  return sameOriginFetch<AccountUsageSummary>(
    `${ACCOUNT_API_BASE}/usage/summary?${params.toString()}`,
    { signal },
  );
}

export function listFilteredUsage(
  query: UsageQuery,
  filters: UsageListFilters,
  signal?: AbortSignal,
) {
  const params = new URLSearchParams({
    page: String(query.page),
    page_size: String(query.page_size),
  });
  Object.entries(filters).forEach(([key, value]) => {
    if (value) params.set(key, value);
  });
  return sameOriginFetch<UsagePageResponse>(
    `${ACCOUNT_API_BASE}/usage?${params.toString()}`,
    { signal },
  );
}
