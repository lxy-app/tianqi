import { apiFetch } from '../../shared/api/client';
import { ApiError } from '../../shared/api/errors';
import type {
  CreateIdentityBindingRequest,
  CreateTenantRequest,
  IdentityBindingListResponse,
  IdentityBindingResponse,
  TenantApiKeyPolicy,
  TenantListQuery,
  TenantListResponse,
  TenantMutationResponse,
  TenantResponse,
  TenantStatus,
  UpdateTenantRequest,
} from './types';

function queryString(values: Record<string, string | number | undefined>) {
  const params = new URLSearchParams();
  Object.entries(values).forEach(([key, value]) => {
    if (value !== undefined && value !== '') {
      params.set(key, String(value));
    }
  });
  const result = params.toString();
  return result ? `?${result}` : '';
}

function jsonBody(method: 'POST' | 'PUT', body: unknown): RequestInit {
  return {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  };
}

export function listTenants(
  query: TenantListQuery,
  signal?: AbortSignal,
) {
  return apiFetch<TenantListResponse>(
    `/tenants${queryString({ ...query })}`,
    { signal },
  );
}

export function createTenant(
  body: CreateTenantRequest,
): Promise<TenantMutationResponse> {
  return apiFetch<TenantMutationResponse>(
    '/tenants',
    jsonBody('POST', body),
  );
}

export function getTenant(
  tenantId: string,
  signal?: AbortSignal,
): Promise<TenantResponse> {
  return apiFetch<TenantResponse>(
    `/tenants/${encodeURIComponent(tenantId)}`,
    { signal },
  );
}

export function updateTenant(
  tenantId: string,
  body: UpdateTenantRequest,
): Promise<TenantMutationResponse> {
  return apiFetch<TenantMutationResponse>(
    `/tenants/${encodeURIComponent(tenantId)}`,
    jsonBody('PUT', body),
  );
}

export function disableTenant(
  tenantId: string,
): Promise<TenantMutationResponse> {
  return apiFetch<TenantMutationResponse>(
    `/tenants/${encodeURIComponent(tenantId)}/disable`,
    { method: 'POST' },
  );
}

export function enableTenant(
  tenantId: string,
): Promise<TenantMutationResponse> {
  return apiFetch<TenantMutationResponse>(
    `/tenants/${encodeURIComponent(tenantId)}/enable`,
    { method: 'POST' },
  );
}

export function setTenantStatus(
  tenantId: string,
  status: TenantStatus,
): Promise<TenantMutationResponse> {
  return status === 'disabled'
    ? disableTenant(tenantId)
    : enableTenant(tenantId);
}

export function getTenantApiKeyPolicy(
  tenantId: string,
  signal?: AbortSignal,
): Promise<TenantApiKeyPolicy> {
  return apiFetch<TenantApiKeyPolicy>(
    `/tenants/${encodeURIComponent(tenantId)}/api-key-policy`,
    { signal },
  );
}

export function setTenantApiKeyPolicy(
  tenantId: string,
  enabled: boolean,
): Promise<TenantApiKeyPolicy> {
  return apiFetch<TenantApiKeyPolicy>(
    `/tenants/${encodeURIComponent(tenantId)}/api-key-policy`,
    jsonBody('PUT', { enabled }),
  );
}

export function listIdentityBindings(
  tenantId: string,
  signal?: AbortSignal,
): Promise<IdentityBindingListResponse> {
  return apiFetch<IdentityBindingListResponse>(
    `/tenants/${encodeURIComponent(tenantId)}/identity-bindings`,
    { signal },
  );
}

export function createIdentityBinding(
  tenantId: string,
  body: CreateIdentityBindingRequest,
): Promise<IdentityBindingResponse> {
  return apiFetch<IdentityBindingResponse>(
    `/tenants/${encodeURIComponent(tenantId)}/identity-bindings`,
    jsonBody('POST', body),
  );
}

export function deleteIdentityBinding(
  tenantId: string,
  bindingId: string,
): Promise<void> {
  return apiFetch<void>(
    `/tenants/${encodeURIComponent(tenantId)}/identity-bindings/${encodeURIComponent(bindingId)}`,
    { method: 'DELETE' },
  );
}

/**
 * Non-2xx HTTP responses represented by ApiError 4xx mean the server rejected
 * the write before applying it. Network failures/timeouts and 502/503/504 can
 * happen after the backend committed, so callers must prompt to reconcile
 * instead of blindly retrying.
 */
export function isUnknownOutcomeError(error: unknown): boolean {
  if (!(error instanceof ApiError)) return true;
  return (
    error.status === 502 || error.status === 503 || error.status === 504
  );
}
