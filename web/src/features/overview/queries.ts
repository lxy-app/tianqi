import { useQuery } from '@tanstack/react-query';
import { getOverview } from './api';

export const overviewQueryKey = ['admin', 'overview'] as const;

export function useOverviewQuery() {
  return useQuery({
    queryKey: overviewQueryKey,
    queryFn: getOverview,
    staleTime: 10_000,
  });
}
