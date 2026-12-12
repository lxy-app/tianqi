import { apiFetch } from '../../shared/api/client';
import type { Role, UserStatus } from '../auth/types';
import type {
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
