import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { getUser, listUsers } from './api';
import type { UserListQuery } from './types';

export const userListQueryKey = ['admin', 'users', 'list'] as const;

export function userDetailQueryKey(userId: string) {
  return ['admin', 'users', 'detail', userId] as const;
}

export function useUsersQuery(query: UserListQuery) {
  return useQuery({
    queryKey: [...userListQueryKey, query] as const,
    queryFn: ({ signal }) => listUsers(query, signal),
    placeholderData: keepPreviousData,
  });
}

export function useUserQuery(userId: string) {
  return useQuery({
    queryKey: userDetailQueryKey(userId),
    queryFn: ({ signal }) => getUser(userId, signal),
    enabled: userId.length > 0,
  });
}
