import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import {
  createMcpOperation,
  createMcpRestApi,
  createMcpService,
  createMcpServiceVersion,
  createMcpTool,
  createMcpToolVersion,
  disableMcpService,
  disableMcpTool,
  disableMcpRestApi,
  enableMcpService,
  enableMcpTool,
  enableMcpRestApi,
  getCurrentMcpPolicy,
  listMcpRestApis,
  listMcpServices,
  listMcpTools,
  publishMcpPolicy,
  publishMcpServiceVersion,
  publishMcpToolVersion,
} from './api';

function stubFetch(body: unknown = {}) {
  const fetchMock = vi.fn().mockResolvedValue(jsonResponse(body));
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

function lastCall(fetchMock: ReturnType<typeof stubFetch>) {
  return fetchMock.mock.calls.at(-1) as unknown as [string, RequestInit];
}

describe('mcp api', () => {
  it('uses fixed REST API and operation endpoints', async () => {
    const fetchMock = stubFetch();
    await listMcpRestApis();
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/admin/v1/mcp/rest-apis',
      expect.objectContaining({ credentials: 'same-origin' }),
    );

    await createMcpRestApi({
      name: 'erp',
      base_url: 'https://erp.example.com',
    });
    expect(lastCall(fetchMock)[0]).toBe('/api/admin/v1/mcp/rest-apis');
    expect(lastCall(fetchMock)[1]).toMatchObject({
      method: 'POST',
      body: JSON.stringify({
        name: 'erp',
        base_url: 'https://erp.example.com',
      }),
    });

    await disableMcpRestApi('rest-api-1');
    expect(lastCall(fetchMock)).toMatchObject([
      '/api/admin/v1/mcp/rest-apis/rest-api-1/disable',
      { method: 'POST' },
    ]);
    await enableMcpRestApi('rest-api-1');
    expect(lastCall(fetchMock)).toMatchObject([
      '/api/admin/v1/mcp/rest-apis/rest-api-1/enable',
      { method: 'POST' },
    ]);

    await createMcpOperation('rest-api/one', {
      name: 'invoice.get',
      method: 'GET',
      path_template: '/invoices/{id}',
      query_parameters: ['status'],
    });
    expect(lastCall(fetchMock)[0]).toBe(
      '/api/admin/v1/mcp/rest-apis/rest-api%2Fone/operations',
    );
    expect(lastCall(fetchMock)[1]).toMatchObject({
      method: 'POST',
      body: JSON.stringify({
        name: 'invoice.get',
        method: 'GET',
        path_template: '/invoices/{id}',
        query_parameters: ['status'],
      }),
    });
  });

  it('uses tool, version, publish and enable/disable endpoints', async () => {
    const fetchMock = stubFetch();
    await listMcpTools();
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/admin/v1/mcp/tools',
      expect.objectContaining({ credentials: 'same-origin' }),
    );
    await createMcpTool({ name: 'invoice.query' });
    expect(lastCall(fetchMock)[1]).toMatchObject({
      method: 'POST',
      body: JSON.stringify({ name: 'invoice.query' }),
    });

    await createMcpToolVersion('tool-1', {
      description: 'Query invoices',
      effect: 'read',
      input_schema: {
        type: 'object',
        properties: {},
        additionalProperties: false,
      },
      rest_operation_id: 'operation-1',
      risk_level: 'low',
      timeout_seconds: 30,
    });
    expect(lastCall(fetchMock)[0]).toBe(
      '/api/admin/v1/mcp/tools/tool-1/versions',
    );
    expect(lastCall(fetchMock)[1]).toMatchObject({ method: 'POST' });

    await publishMcpToolVersion('tool-1', 2);
    expect(lastCall(fetchMock)[0]).toBe(
      '/api/admin/v1/mcp/tools/tool-1/versions/2/publish',
    );
    await disableMcpTool('tool-1');
    expect(lastCall(fetchMock)[0]).toBe(
      '/api/admin/v1/mcp/tools/tool-1/disable',
    );
    await enableMcpTool('tool-1');
    expect(lastCall(fetchMock)[0]).toBe('/api/admin/v1/mcp/tools/tool-1/enable');
  });

  it('uses service, release, publish and enable/disable endpoints', async () => {
    const fetchMock = stubFetch();
    await listMcpServices();
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/admin/v1/mcp/services',
      expect.objectContaining({ credentials: 'same-origin' }),
    );
    await createMcpService({ name: 'erp' });
    expect(lastCall(fetchMock)[1]).toMatchObject({
      method: 'POST',
      body: JSON.stringify({ name: 'erp' }),
    });

    await createMcpServiceVersion('service-1', {
      tools: [{ tool_version_id: 'tool-version-1', public_name: 'invoice.query' }],
    });
    expect(lastCall(fetchMock)[0]).toBe(
      '/api/admin/v1/mcp/services/service-1/versions',
    );
    expect(lastCall(fetchMock)[1]).toMatchObject({ method: 'POST' });

    await publishMcpServiceVersion('service-1', 3);
    expect(lastCall(fetchMock)[0]).toBe(
      '/api/admin/v1/mcp/services/service-1/versions/3/publish',
    );
    await disableMcpService('service-1');
    expect(lastCall(fetchMock)[0]).toBe(
      '/api/admin/v1/mcp/services/service-1/disable',
    );
    await enableMcpService('service-1');
    expect(lastCall(fetchMock)[0]).toBe(
      '/api/admin/v1/mcp/services/service-1/enable',
    );
  });

  it('reads and publishes the complete policy explicitly', async () => {
    const fetchMock = stubFetch({ release: null });
    await getCurrentMcpPolicy();
    expect(fetchMock).toHaveBeenCalledWith(
      '/api/admin/v1/mcp/policies/current',
      expect.objectContaining({ credentials: 'same-origin' }),
    );

    const rules = [
      {
        group_id: 'group-1',
        service_id: 'service-1',
        action: 'service.use' as const,
        effect: 'allow' as const,
      },
    ];
    await publishMcpPolicy({ rules });
    expect(lastCall(fetchMock)[0]).toBe('/api/admin/v1/mcp/policies/current');
    expect(lastCall(fetchMock)[1]).toMatchObject({
      method: 'PUT',
      body: JSON.stringify({ rules }),
    });
  });

  it('sends tenant_id query on scoped lists and policy GET/PUT, and in create bodies', async () => {
    const fetchMock = stubFetch({ items: [], release: null });
    const tenantId = 'tenant-b-uuid';

    await listMcpRestApis(undefined, tenantId);
    expect(lastCall(fetchMock)[0]).toBe(
      `/api/admin/v1/mcp/rest-apis?tenant_id=${tenantId}`,
    );
    await listMcpTools(undefined, tenantId);
    expect(lastCall(fetchMock)[0]).toBe(
      `/api/admin/v1/mcp/tools?tenant_id=${tenantId}`,
    );
    await listMcpServices(undefined, tenantId);
    expect(lastCall(fetchMock)[0]).toBe(
      `/api/admin/v1/mcp/services?tenant_id=${tenantId}`,
    );

    await getCurrentMcpPolicy(undefined, tenantId);
    expect(lastCall(fetchMock)[0]).toBe(
      `/api/admin/v1/mcp/policies/current?tenant_id=${tenantId}`,
    );
    const rules = [
      {
        group_id: 'group-b',
        service_id: 'service-b',
        action: 'service.use' as const,
        effect: 'allow' as const,
      },
    ];
    await publishMcpPolicy({ rules }, tenantId);
    expect(lastCall(fetchMock)[0]).toBe(
      `/api/admin/v1/mcp/policies/current?tenant_id=${tenantId}`,
    );
    expect(lastCall(fetchMock)[1]).toMatchObject({
      method: 'PUT',
      body: JSON.stringify({ rules }),
    });

    await createMcpTool({ name: 'tenant.tool', tenant_id: tenantId });
    expect(JSON.parse(String(lastCall(fetchMock)[1].body))).toEqual({
      name: 'tenant.tool',
      tenant_id: tenantId,
    });
  });
});
