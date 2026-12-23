import { useQuery, type QueryClient } from '@tanstack/react-query';
import {
  getCurrentMcpPolicy,
  listMcpRestApis,
  listMcpServices,
  listMcpTools,
} from './api';

export const mcpQueryRoot = ['admin', 'mcp'] as const;

export const mcpRestApisQueryKey = [...mcpQueryRoot, 'rest-apis'] as const;
export const mcpToolsQueryKey = [...mcpQueryRoot, 'tools'] as const;
export const mcpServicesQueryKey = [...mcpQueryRoot, 'services'] as const;
export const mcpPolicyQueryKey = [...mcpQueryRoot, 'policy'] as const;

export function mcpRestApisListQueryKey(tenantId?: string) {
  return [
    ...mcpRestApisQueryKey,
    { tenant_id: tenantId ?? null },
  ] as const;
}

export function mcpToolsListQueryKey(tenantId?: string) {
  return [...mcpToolsQueryKey, { tenant_id: tenantId ?? null }] as const;
}

export function mcpServicesListQueryKey(tenantId?: string) {
  return [...mcpServicesQueryKey, { tenant_id: tenantId ?? null }] as const;
}

export function mcpCurrentPolicyQueryKey(tenantId?: string) {
  return [...mcpPolicyQueryKey, { tenant_id: tenantId ?? null }] as const;
}

export function useMcpRestApisQuery(tenantId?: string) {
  return useQuery({
    queryKey: mcpRestApisListQueryKey(tenantId),
    queryFn: ({ signal }) => listMcpRestApis(signal, tenantId),
  });
}

export function useMcpToolsQuery(tenantId?: string) {
  return useQuery({
    queryKey: mcpToolsListQueryKey(tenantId),
    queryFn: ({ signal }) => listMcpTools(signal, tenantId),
  });
}

export function useMcpServicesQuery(tenantId?: string) {
  return useQuery({
    queryKey: mcpServicesListQueryKey(tenantId),
    queryFn: ({ signal }) => listMcpServices(signal, tenantId),
  });
}

export function useMcpPolicyQuery(tenantId?: string) {
  return useQuery({
    queryKey: mcpCurrentPolicyQueryKey(tenantId),
    queryFn: ({ signal }) => getCurrentMcpPolicy(signal, tenantId),
  });
}

export function invalidateMcpQueries(queryClient: QueryClient) {
  return queryClient.invalidateQueries({ queryKey: mcpQueryRoot });
}
