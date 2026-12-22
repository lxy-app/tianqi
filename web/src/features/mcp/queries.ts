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

export function useMcpRestApisQuery() {
  return useQuery({
    queryKey: mcpRestApisQueryKey,
    queryFn: ({ signal }) => listMcpRestApis(signal),
  });
}

export function useMcpToolsQuery() {
  return useQuery({
    queryKey: mcpToolsQueryKey,
    queryFn: ({ signal }) => listMcpTools(signal),
  });
}

export function useMcpServicesQuery() {
  return useQuery({
    queryKey: mcpServicesQueryKey,
    queryFn: ({ signal }) => listMcpServices(signal),
  });
}

export function useMcpPolicyQuery() {
  return useQuery({
    queryKey: mcpPolicyQueryKey,
    queryFn: ({ signal }) => getCurrentMcpPolicy(signal),
  });
}

export function invalidateMcpQueries(queryClient: QueryClient) {
  return queryClient.invalidateQueries({ queryKey: mcpQueryRoot });
}
