import { apiFetch } from '../../shared/api/client';
import { listAssets } from '../assets/api';
import type { AssetListQuery } from '../assets/types';
import type {
  ApiKeyPolicy,
  CreateGroupRequest,
  Group,
  GroupListResponse,
  GroupMembersPage,
  GroupMembersQuery,
  ReplaceGroupMembersRequest,
  UpdateGroupRequest,
} from './types';

export const ROUTE_COVERAGE_PAGE_SIZE = 100;

export const routeCoverageListQuery: AssetListQuery = {
  page: 1,
  page_size: ROUTE_COVERAGE_PAGE_SIZE,
};

export function getTenantApiKeyPolicy(signal?: AbortSignal) {
  return apiFetch<ApiKeyPolicy>('/tenant/api-key-policy', { signal });
}

export function setTenantApiKeyPolicy(enabled: boolean) {
  return apiFetch<ApiKeyPolicy>('/tenant/api-key-policy', {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ enabled }),
  });
}

export function getScopedTenantApiKeyPolicy(
  tenantId: string,
  signal?: AbortSignal,
) {
  return apiFetch<ApiKeyPolicy>(
    `/tenants/${encodeURIComponent(tenantId)}/api-key-policy`,
    { signal },
  );
}

export function setScopedTenantApiKeyPolicy(
  tenantId: string,
  enabled: boolean,
) {
  return apiFetch<ApiKeyPolicy>(
    `/tenants/${encodeURIComponent(tenantId)}/api-key-policy`,
    {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ enabled }),
    },
  );
}

export function getUserTenantApiKeyPolicy(userId: string, signal?: AbortSignal) {
  return apiFetch<ApiKeyPolicy>(
    `/users/${encodeURIComponent(userId)}/tenant-api-key-policy`,
    { signal },
  );
}

export function listGroups(signal?: AbortSignal, tenantId?: string) {
  const suffix = tenantId
    ? `?tenant_id=${encodeURIComponent(tenantId)}`
    : '';
  return apiFetch<GroupListResponse>(`/groups${suffix}`, { signal });
}

export function listRouteSummaries(signal?: AbortSignal, tenantId?: string) {
  return listAssets(
    'route',
    { ...routeCoverageListQuery, tenant_id: tenantId },
    signal,
  );
}

export function replaceGroupModels(groupId: string, modelIds: string[]) {
  return apiFetch<Group>(
    `/groups/${encodeURIComponent(groupId)}/model-grants`,
    {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ model_ids: modelIds }),
    },
  );
}

export function createGroup(name: string, tenantId?: string) {
  const body = (
    tenantId ? { name, tenant_id: tenantId } : { name }
  ) satisfies CreateGroupRequest;
  return apiFetch<Group>('/groups', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}

export function renameGroup(groupId: string, name: string) {
  const body = { name } satisfies UpdateGroupRequest;
  return apiFetch<Group>(`/groups/${encodeURIComponent(groupId)}`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}

export function deleteGroup(groupId: string) {
  return apiFetch<void>(
    `/groups/${encodeURIComponent(groupId)}/delete`,
    { method: 'POST' },
  );
}

export function listGroupMembers(
  groupId: string,
  query: GroupMembersQuery,
  signal?: AbortSignal,
) {
  const params = new URLSearchParams({
    page: String(query.page),
    page_size: String(query.page_size),
  });
  if (query.query) {
    params.set('query', query.query);
  }
  return apiFetch<GroupMembersPage>(
    `/groups/${encodeURIComponent(groupId)}/members?${params.toString()}`,
    { signal },
  );
}

export function replaceGroupMembers(groupId: string, userIds: string[]) {
  const body = { user_ids: userIds } satisfies ReplaceGroupMembersRequest;
  return apiFetch<Group>(
    `/groups/${encodeURIComponent(groupId)}/members`,
    {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    },
  );
}
