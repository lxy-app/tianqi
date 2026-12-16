import { apiFetch } from '../../shared/api/client';
import { assetKindConfigs } from './config';
import type {
  Asset,
  AssetDiff,
  AssetKind,
  AssetListQuery,
  AssetListResponse,
  AssetMutationResponse,
  AssetSnapshot,
  AssetVersionAction,
  CreateAssetRequest,
  ModelDiscoveryResponse,
  UpdateAssetDraftRequest,
} from './types';

function queryString(
  values: Record<string, string | number | undefined>,
): string {
  const params = new URLSearchParams();
  Object.entries(values).forEach(([key, value]) => {
    if (value !== undefined && value !== '') {
      params.set(key, String(value));
    }
  });
  const result = params.toString();
  return result ? `?${result}` : '';
}

function resource(kind: AssetKind) {
  return assetKindConfigs[kind].path;
}

export function listAssets(
  kind: AssetKind,
  query: AssetListQuery,
  signal?: AbortSignal,
) {
  return apiFetch<AssetListResponse>(
    `/${resource(kind)}${queryString({ ...query })}`,
    { signal },
  );
}

export function getAsset(kind: AssetKind, id: string, signal?: AbortSignal) {
  return apiFetch<Asset>(
    `/${resource(kind)}/${encodeURIComponent(id)}`,
    { signal },
  );
}

export function createAsset(kind: AssetKind, body: CreateAssetRequest) {
  return apiFetch<AssetMutationResponse>(`/${resource(kind)}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}

export function updateAssetDraft(
  kind: AssetKind,
  id: string,
  body: UpdateAssetDraftRequest,
) {
  return apiFetch<AssetMutationResponse>(
    `/${resource(kind)}/${encodeURIComponent(id)}/draft`,
    {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    },
  );
}

export function diffAsset(
  kind: AssetKind,
  id: string,
  fromVersion?: number,
  toVersion?: number,
  signal?: AbortSignal,
) {
  return apiFetch<AssetDiff>(
    `/${resource(kind)}/${encodeURIComponent(id)}/diff${queryString({
      from_version: fromVersion,
      to_version: toVersion,
    })}`,
    { signal },
  );
}

export function mutateAssetVersion(
  kind: AssetKind,
  id: string,
  action: AssetVersionAction,
  version: number,
) {
  return apiFetch<AssetMutationResponse>(
    `/${resource(kind)}/${encodeURIComponent(id)}/${action}`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ version }),
    },
  );
}

export function discoverProviderModels(id: string, connectionVersion: number) {
  return apiFetch<ModelDiscoveryResponse>(
    `/providers/${encodeURIComponent(id)}/model-discovery`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ connection_version: connectionVersion }),
    },
  );
}

export function getAssetSnapshot(signal?: AbortSignal) {
  return apiFetch<AssetSnapshot>('/asset-snapshot', { signal });
}
