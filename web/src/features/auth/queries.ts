import { useQuery } from '@tanstack/react-query';
import { getSession } from './api';

export const sessionQueryKey = ['auth', 'session'] as const;

export function useSessionQuery() {
  return useQuery({
    queryKey: sessionQueryKey,
    queryFn: getSession,
    staleTime: 30_000,
  });
}
