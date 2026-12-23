import { apiFetch } from '../../shared/api/client';
import type {
  CreateMcpOperationRequest,
  CreateMcpRestApiRequest,
  CreateMcpServiceRequest,
  CreateMcpServiceVersionRequest,
  CreateMcpToolRequest,
  CreateMcpToolVersionRequest,
  McpCurrentPolicy,
  McpRestApi,
  McpRestOperation,
  McpService,
  McpServiceVersion,
  McpTool,
  McpToolVersion,
  PublishMcpPolicyRequest,
} from './types';

function tenantQueryString(tenantId?: string): string {
  return tenantId ? `?tenant_id=${encodeURIComponent(tenantId)}` : '';
}

export function listMcpRestApis(signal?: AbortSignal, tenantId?: string) {
  return apiFetch<{ items: McpRestApi[] }>(
    `/mcp/rest-apis${tenantQueryString(tenantId)}`,
    { signal },
  );
}

export function createMcpRestApi(body: CreateMcpRestApiRequest) {
  return apiFetch<McpRestApi>('/mcp/rest-apis', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}

export function disableMcpRestApi(id: string) {
  return apiFetch<McpRestApi>(
    `/mcp/rest-apis/${encodeURIComponent(id)}/disable`,
    { method: 'POST' },
  );
}

export function enableMcpRestApi(id: string) {
  return apiFetch<McpRestApi>(
    `/mcp/rest-apis/${encodeURIComponent(id)}/enable`,
    { method: 'POST' },
  );
}

export function createMcpOperation(
  restApiId: string,
  body: CreateMcpOperationRequest,
) {
  return apiFetch<McpRestOperation>(
    `/mcp/rest-apis/${encodeURIComponent(restApiId)}/operations`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    },
  );
}

export function listMcpTools(signal?: AbortSignal, tenantId?: string) {
  return apiFetch<{ items: McpTool[] }>(
    `/mcp/tools${tenantQueryString(tenantId)}`,
    { signal },
  );
}

export function createMcpTool(body: CreateMcpToolRequest) {
  return apiFetch<McpTool>('/mcp/tools', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}

export function createMcpToolVersion(
  toolId: string,
  body: CreateMcpToolVersionRequest,
) {
  return apiFetch<McpToolVersion>(
    `/mcp/tools/${encodeURIComponent(toolId)}/versions`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    },
  );
}

export function publishMcpToolVersion(toolId: string, version: number) {
  return apiFetch<McpTool>(
    `/mcp/tools/${encodeURIComponent(toolId)}/versions/${version}/publish`,
    { method: 'POST' },
  );
}

export function disableMcpTool(id: string) {
  return apiFetch<McpTool>(`/mcp/tools/${encodeURIComponent(id)}/disable`, {
    method: 'POST',
  });
}

export function enableMcpTool(id: string) {
  return apiFetch<McpTool>(`/mcp/tools/${encodeURIComponent(id)}/enable`, {
    method: 'POST',
  });
}

export function listMcpServices(signal?: AbortSignal, tenantId?: string) {
  return apiFetch<{ items: McpService[] }>(
    `/mcp/services${tenantQueryString(tenantId)}`,
    { signal },
  );
}

export function createMcpService(body: CreateMcpServiceRequest) {
  return apiFetch<McpService>('/mcp/services', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
}

export function createMcpServiceVersion(
  serviceId: string,
  body: CreateMcpServiceVersionRequest,
) {
  return apiFetch<McpServiceVersion>(
    `/mcp/services/${encodeURIComponent(serviceId)}/versions`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    },
  );
}

export function publishMcpServiceVersion(serviceId: string, version: number) {
  return apiFetch<McpService>(
    `/mcp/services/${encodeURIComponent(serviceId)}/versions/${version}/publish`,
    { method: 'POST' },
  );
}

export function disableMcpService(id: string) {
  return apiFetch<McpService>(
    `/mcp/services/${encodeURIComponent(id)}/disable`,
    { method: 'POST' },
  );
}

export function enableMcpService(id: string) {
  return apiFetch<McpService>(
    `/mcp/services/${encodeURIComponent(id)}/enable`,
    { method: 'POST' },
  );
}

export function getCurrentMcpPolicy(signal?: AbortSignal, tenantId?: string) {
  return apiFetch<McpCurrentPolicy>(
    `/mcp/policies/current${tenantQueryString(tenantId)}`,
    { signal },
  );
}

export function publishMcpPolicy(
  body: PublishMcpPolicyRequest,
  tenantId?: string,
) {
  return apiFetch<McpCurrentPolicy>(
    `/mcp/policies/current${tenantQueryString(tenantId)}`,
    {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(body),
    },
  );
}
