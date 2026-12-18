import {
  keepPreviousData,
  useQuery,
  type QueryClient,
} from '@tanstack/react-query';
import {
  getAsset,
  getAssetSnapshot,
  listAssets,
  listChannelCredentials,
} from './api';
import type {
  AssetKind,
  AssetListQuery,
  AssetListResponse,
  AssetStatus,
  ChannelModel,
} from './types';
import { isChannelDefinition } from './types';

const assetsQueryRoot = ['admin', 'assets'] as const;
const snapshotQueryKey = [...assetsQueryRoot, 'snapshot'] as const;

export function assetListQueryKey(kind: AssetKind, query: AssetListQuery) {
  return [...assetsQueryRoot, 'list', kind, query] as const;
}

export function enabledAssetsQueryKey(kind: AssetKind) {
  return [...assetsQueryRoot, 'enabled-options', kind] as const;
}

export function allModelsQueryKey() {
  return [...assetsQueryRoot, 'all-models'] as const;
}

export function enabledChannelOptionsQueryKey() {
  return [...assetsQueryRoot, 'enabled-channel-options'] as const;
}

export function assetDetailQueryKey(kind: AssetKind, id: string) {
  return [...assetsQueryRoot, 'detail', kind, id] as const;
}

export function channelCredentialsQueryKey(channelId: string) {
  return [...assetsQueryRoot, 'channel-credentials', channelId] as const;
}

async function fetchAssetPages(
  kind: AssetKind,
  signal?: AbortSignal,
  status?: AssetStatus,
): Promise<AssetListResponse> {
  const first = await listAssets(
    kind,
    { page: 1, page_size: 100, status },
    signal,
  );
  const items = [...first.items];
  const pageCount = Math.ceil(first.total / first.page_size);
  for (let page = 2; page <= pageCount; page += 1) {
    const next = await listAssets(
      kind,
      { page, page_size: first.page_size, status },
      signal,
    );
    items.push(...next.items);
  }
  return { ...first, items };
}

async function fetchEnabledAssets(
  kind: AssetKind,
  signal?: AbortSignal,
): Promise<AssetListResponse> {
  return fetchAssetPages(kind, signal, 'enabled');
}

export function useAssetsQuery(kind: AssetKind, query: AssetListQuery) {
  return useQuery({
    queryKey: assetListQueryKey(kind, query),
    queryFn: ({ signal }) => listAssets(kind, query, signal),
    placeholderData: keepPreviousData,
  });
}

export function useEnabledAssetsQuery(kind: AssetKind, enabled = true) {
  return useQuery({
    queryKey: enabledAssetsQueryKey(kind),
    enabled,
    queryFn: ({ signal }) => fetchEnabledAssets(kind, signal),
  });
}

export function useAllModelsQuery(enabled = true) {
  return useQuery({
    queryKey: allModelsQueryKey(),
    enabled,
    queryFn: ({ signal }) => fetchAssetPages('model', signal),
  });
}

export interface EnabledChannelOption {
  id: string;
  name: string;
  provider_id: string;
  models: ChannelModel[];
}

export function useEnabledChannelOptionsQuery(enabled = true) {
  return useQuery({
    queryKey: enabledChannelOptionsQueryKey(),
    enabled,
    queryFn: async ({ signal }) => {
      const list = await fetchEnabledAssets('channel', signal);
      const options = await Promise.all(
        list.items.map(async (item) => {
          const asset = await getAsset('channel', item.id, signal);
          if (asset.disabled_at != null) return null;
          if (!isChannelDefinition(asset.definition)) return null;
          const option: EnabledChannelOption = {
            id: asset.id,
            name: asset.name,
            provider_id: asset.definition.provider_id,
            models: asset.definition.models,
          };
          return option;
        }),
      );
      return options.filter(
        (option): option is EnabledChannelOption => option !== null,
      );
    },
  });
}

export function useChannelCredentialsQuery(channelId: string) {
  return useQuery({
    queryKey: channelCredentialsQueryKey(channelId),
    queryFn: ({ signal }) => listChannelCredentials(channelId, signal),
    enabled: channelId.length > 0,
  });
}

export function useAssetQuery(kind: AssetKind, id: string) {
  return useQuery({
    queryKey: assetDetailQueryKey(kind, id),
    queryFn: ({ signal }) => getAsset(kind, id, signal),
    enabled: id.length > 0,
  });
}

export function useAssetSnapshotQuery() {
  return useQuery({
    queryKey: snapshotQueryKey,
    queryFn: ({ signal }) => getAssetSnapshot(signal),
    refetchInterval: 30_000,
  });
}

export async function invalidateAssetQueries(
  queryClient: QueryClient,
  kind: AssetKind,
  id?: string,
) {
  await Promise.all([
    queryClient.invalidateQueries({ queryKey: assetsQueryRoot }),
    id
      ? queryClient.invalidateQueries({ queryKey: assetDetailQueryKey(kind, id) })
      : Promise.resolve(),
  ]);
}

export async function invalidateChannelCredentialQueries(
  queryClient: QueryClient,
  channelId: string,
) {
  await Promise.all([
    queryClient.invalidateQueries({
      queryKey: channelCredentialsQueryKey(channelId),
    }),
    queryClient.invalidateQueries({
      queryKey: assetDetailQueryKey('channel', channelId),
    }),
    queryClient.invalidateQueries({ queryKey: snapshotQueryKey }),
  ]);
}
