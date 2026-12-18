import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { getUser, getUserApiKeyPolicy, getUserQuota, listUsers } from './api';
import type { UserListQuery } from './types';

export const userListQueryKey = ['admin', 'users', 'list'] as const;

export function userDetailQueryKey(userId: string) {
  return ['admin', 'users', 'detail', userId] as const;
}

export function userApiKeyPolicyQueryKey(userId: string) {
  return ['admin', 'users', 'api-key-policy', userId] as const;
}

export function userQuotaQueryKey(userId: string) {
  return ['admin', 'users', 'quota', userId] as const;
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

export function useUserApiKeyPolicyQuery(userId: string) {
  return useQuery({
    queryKey: userApiKeyPolicyQueryKey(userId),
    queryFn: ({ signal }) => getUserApiKeyPolicy(userId, signal),
    enabled: userId.length > 0,
  });
}

export function useUserQuotaQuery(userId: string) {
  return useQuery({
    queryKey: userQuotaQueryKey(userId),
    queryFn: ({ signal }) => getUserQuota(userId, signal),
    enabled: userId.length > 0,
  });
}
