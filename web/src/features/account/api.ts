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
