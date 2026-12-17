import {
  keepPreviousData,
  useQuery,
  type QueryClient,
} from '@tanstack/react-query';
import { getAsset, getAssetSnapshot, listAssets } from './api';
import type { AssetKind, AssetListQuery } from './types';

const assetsQueryRoot = ['admin', 'assets'] as const;
const snapshotQueryKey = [...assetsQueryRoot, 'snapshot'] as const;

export function assetListQueryKey(kind: AssetKind, query: AssetListQuery) {
  return [...assetsQueryRoot, 'list', kind, query] as const;
}

export function enabledAssetsQueryKey(kind: AssetKind) {
  return [...assetsQueryRoot, 'enabled-options', kind] as const;
}

export function assetDetailQueryKey(kind: AssetKind, id: string) {
  return [...assetsQueryRoot, 'detail', kind, id] as const;
}

export function useAssetsQuery(kind: AssetKind, query: AssetListQuery) {
  return useQuery({
    queryKey: assetListQueryKey(kind, query),
    queryFn: ({ signal }) => listAssets(kind, query, signal),
    placeholderData: keepPreviousData,
  });
}

export function useEnabledAssetsQuery(kind: AssetKind) {
  return useQuery({
    queryKey: enabledAssetsQueryKey(kind),
    queryFn: async ({ signal }) => {
      const first = await listAssets(
        kind,
        { page: 1, page_size: 100, status: 'enabled' },
        signal,
      );
      const items = [...first.items];
      const pageCount = Math.ceil(first.total / first.page_size);
      for (let page = 2; page <= pageCount; page += 1) {
        const next = await listAssets(
          kind,
          { page, page_size: first.page_size, status: 'enabled' },
          signal,
        );
        items.push(...next.items);
      }
      return { ...first, items };
    },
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
