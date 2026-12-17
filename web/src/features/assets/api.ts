import { apiFetch } from '../../shared/api/client';
import { assetKindConfigs } from './config';
import type {
  Asset,
  AssetKind,
  AssetListQuery,
  AssetListResponse,
  AssetMutationResponse,
  AssetSnapshot,
  ChannelCredentialList,
  ChannelCredentialMutation,
  CreateAssetRequest,
  CreateChannelCredentialRequest,
  ModelDiscoveryResponse,
  RotateChannelCredentialRequest,
  UpdateAssetRequest,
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

export function updateAsset(
  kind: AssetKind,
  id: string,
  body: UpdateAssetRequest,
) {
  return apiFetch<AssetMutationResponse>(
    `/${resource(kind)}/${encodeURIComponent(id)}`,
    {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    },
  );
}

export function disableAsset(kind: AssetKind, id: string) {
  return apiFetch<AssetMutationResponse>(
    `/${resource(kind)}/${encodeURIComponent(id)}/disable`,
    { method: 'POST' },
  );
}

export function discoverChannelModels(id: string) {
  return apiFetch<ModelDiscoveryResponse>(
    `/${resource('channel')}/${encodeURIComponent(id)}/model-discovery`,
    { method: 'POST' },
  );
}

export function listChannelCredentials(
  channelId: string,
  signal?: AbortSignal,
) {
  return apiFetch<ChannelCredentialList>(
    `/${resource('channel')}/${encodeURIComponent(channelId)}/credentials`,
    { signal },
  );
}

export function createChannelCredential(
  channelId: string,
  body: CreateChannelCredentialRequest,
) {
  return apiFetch<ChannelCredentialMutation>(
    `/${resource('channel')}/${encodeURIComponent(channelId)}/credentials`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    },
  );
}

export function rotateChannelCredential(
  channelId: string,
  credentialId: string,
  body: RotateChannelCredentialRequest,
) {
  return apiFetch<ChannelCredentialMutation>(
    `/${resource('channel')}/${encodeURIComponent(channelId)}/credentials/${encodeURIComponent(credentialId)}/rotate`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    },
  );
}

export function disableChannelCredential(
  channelId: string,
  credentialId: string,
) {
  return apiFetch<ChannelCredentialMutation>(
    `/${resource('channel')}/${encodeURIComponent(channelId)}/credentials/${encodeURIComponent(credentialId)}/disable`,
    { method: 'POST' },
  );
}

export function getAssetSnapshot(signal?: AbortSignal) {
  return apiFetch<AssetSnapshot>('/asset-snapshot', { signal });
}
