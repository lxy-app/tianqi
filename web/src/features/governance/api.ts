import { apiFetch } from '../../shared/api/client';
import type { ApiKeyPolicy, Group, GroupListResponse } from './types';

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

export function listGroups(signal?: AbortSignal) {
  return apiFetch<GroupListResponse>('/groups', { signal });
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
