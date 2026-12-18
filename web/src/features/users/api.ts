import { apiFetch } from '../../shared/api/client';
import type { Role, UserStatus } from '../auth/types';
import type {
  AdjustQuotaRequest,
  AdminQuota,
  ApiKeyPolicy,
  UserDetailResponse,
  UserListQuery,
  UserListResponse,
  UserResponse,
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

export function listUsers(query: UserListQuery, signal?: AbortSignal) {
  return apiFetch<UserListResponse>(
    `/users${queryString({ ...query })}`,
    { signal },
  );
}

export function getUser(userId: string, signal?: AbortSignal) {
  return apiFetch<UserDetailResponse>(`/users/${encodeURIComponent(userId)}`, {
    signal,
  });
}

export function updateUserStatus(userId: string, status: UserStatus) {
  return apiFetch<UserResponse>(`/users/${encodeURIComponent(userId)}/status`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ status }),
  });
}

export function updateUserRoles(userId: string, roles: Role[]) {
  return apiFetch<UserResponse>(`/users/${encodeURIComponent(userId)}/roles`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ roles }),
  });
}

export function getUserApiKeyPolicy(userId: string, signal?: AbortSignal) {
  return apiFetch<ApiKeyPolicy>(
    `/users/${encodeURIComponent(userId)}/api-key-policy`,
    { signal },
  );
}

export function setUserApiKeyPolicy(userId: string, enabled: boolean) {
  return apiFetch<ApiKeyPolicy>(
    `/users/${encodeURIComponent(userId)}/api-key-policy`,
    {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ enabled }),
    },
  );
}

export function getUserQuota(userId: string, signal?: AbortSignal) {
  return apiFetch<AdminQuota>(`/users/${encodeURIComponent(userId)}/quota`, {
    signal,
  });
}

export function adjustUserQuota(
  userId: string,
  request: AdjustQuotaRequest,
) {
  return apiFetch<AdminQuota>(
    `/users/${encodeURIComponent(userId)}/quota-adjustments`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(request),
    },
  );
}
