import {
  keepPreviousData,
  useQuery,
  type QueryClient,
} from '@tanstack/react-query';
import { diffAsset, getAsset, getAssetSnapshot, listAssets } from './api';
import type { AssetKind, AssetListQuery } from './types';

const assetsQueryRoot = ['admin', 'assets'] as const;
const snapshotQueryKey = [...assetsQueryRoot, 'snapshot'] as const;

export function assetListQueryKey(kind: AssetKind, query: AssetListQuery) {
  return [...assetsQueryRoot, 'list', kind, query] as const;
}

export function publishedAssetsQueryKey(kind: AssetKind) {
  return [...assetsQueryRoot, 'published-options', kind] as const;
}

export function assetDetailQueryKey(kind: AssetKind, id: string) {
  return [...assetsQueryRoot, 'detail', kind, id] as const;
}

export function assetDiffQueryKey(
  kind: AssetKind,
  id: string,
  fromVersion?: number,
  toVersion?: number,
) {
  return [
    ...assetsQueryRoot,
    'diff',
    kind,
    id,
    fromVersion ?? null,
    toVersion ?? null,
  ] as const;
}

export function useAssetsQuery(kind: AssetKind, query: AssetListQuery) {
  return useQuery({
    queryKey: assetListQueryKey(kind, query),
    queryFn: ({ signal }) => listAssets(kind, query, signal),
    placeholderData: keepPreviousData,
  });
}

export function usePublishedAssetsQuery(kind: AssetKind) {
  // A published current version can coexist with an open recovery draft.
  // Filter client-side by disabled_at/current_version instead of the narrower
  // status=published list filter, which intentionally excludes open drafts.
  return useQuery({
    queryKey: publishedAssetsQueryKey(kind),
    queryFn: async ({ signal }) => {
      const first = await listAssets(kind, { page: 1, page_size: 100 }, signal);
      const items = [...first.items];
      const pageCount = Math.ceil(first.total / first.page_size);
      for (let page = 2; page <= pageCount; page += 1) {
        const next = await listAssets(
          kind,
          { page, page_size: first.page_size },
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

export function useAssetDiffQuery(
  kind: AssetKind,
  id: string,
  fromVersion?: number,
  toVersion?: number,
  enabled = true,
) {
  return useQuery({
    queryKey: assetDiffQueryKey(kind, id, fromVersion, toVersion),
    queryFn: ({ signal }) =>
      diffAsset(kind, id, fromVersion, toVersion, signal),
    enabled,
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
