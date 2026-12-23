import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import {
  createGroup,
  getTenantApiKeyPolicy,
  getScopedTenantApiKeyPolicy,
  listGroups,
  listRouteSummaries,
  replaceGroupModels,
  setScopedTenantApiKeyPolicy,
  setTenantApiKeyPolicy,
} from './api';

function stubFetch(body: unknown) {
  const fetchMock = vi.fn().mockResolvedValue(jsonResponse(body));
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

describe('governance api', () => {
  it('reads and writes the tenant policy with the generated contract shape', async () => {
    const getFetch = stubFetch({ enabled: true });
    await getTenantApiKeyPolicy();
    expect(getFetch).toHaveBeenCalledWith(
      '/api/admin/v1/tenant/api-key-policy',
      expect.objectContaining({ credentials: 'same-origin' }),
    );

    const putFetch = stubFetch({ enabled: false });
    await setTenantApiKeyPolicy(false);
    expect(putFetch).toHaveBeenCalledWith(
      '/api/admin/v1/tenant/api-key-policy',
      expect.objectContaining({
        method: 'PUT',
        credentials: 'same-origin',
        body: JSON.stringify({ enabled: false }),
      }),
    );
  });

  it('lists groups and sends the complete model grant replacement', async () => {
    const listFetch = stubFetch({ items: [] });
    await listGroups();
    expect(listFetch).toHaveBeenCalledWith(
      '/api/admin/v1/groups',
      expect.objectContaining({ credentials: 'same-origin' }),
    );

    const putFetch = stubFetch({
      id: 'group/1',
      name: 'finance',
      model_ids: ['model-2', 'model-1'],
    });
    await replaceGroupModels('group/1', ['model-2', 'model-1']);
    expect(putFetch).toHaveBeenCalledWith(
      '/api/admin/v1/groups/group%2F1/model-grants',
      expect.objectContaining({
        method: 'PUT',
        credentials: 'same-origin',
        body: JSON.stringify({ model_ids: ['model-2', 'model-1'] }),
      }),
    );
  });

  it('lists one maximal page of route summaries including defaults and group scopes', async () => {
    const fetchMock = stubFetch({
      items: [],
      page: 1,
      page_size: 100,
      total: 0,
    });
    await listRouteSummaries();

    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    const parsed = new URL(String(url), 'http://localhost');
    expect(parsed.pathname).toBe('/api/admin/v1/routes');
    expect(parsed.searchParams.get('page')).toBe('1');
    expect(parsed.searchParams.get('page_size')).toBe('100');
    expect(parsed.searchParams.has('status')).toBe(false);
    expect(parsed.searchParams.has('group_id')).toBe(false);
    expect(init?.method ?? 'GET').toBe('GET');
  });

  it('passes tenant_id to scoped groups, create group, routes and tenant policy endpoints', async () => {
    const tenantId = 'tenant-b-uuid';
    const listFetch = stubFetch({ items: [] });
    await listGroups(undefined, tenantId);
    expect(listFetch.mock.calls[0]?.[0]).toBe(
      `/api/admin/v1/groups?tenant_id=${tenantId}`,
    );

    const createFetch = stubFetch({ id: 'g1', name: '新组' });
    await createGroup('新组', tenantId);
    expect(createFetch.mock.calls[0]?.[0]).toBe('/api/admin/v1/groups');
    expect(
      JSON.parse(String(createFetch.mock.calls[0]?.[1]?.body)),
    ).toEqual({ name: '新组', tenant_id: tenantId });

    const routeFetch = stubFetch({
      items: [],
      page: 1,
      page_size: 100,
      total: 0,
    });
    await listRouteSummaries(undefined, tenantId);
    const routeUrl = new URL(
      String(routeFetch.mock.calls[0]?.[0]),
      'http://localhost',
    );
    expect(routeUrl.searchParams.get('tenant_id')).toBe(tenantId);

    const getPolicyFetch = stubFetch({ enabled: false });
    await getScopedTenantApiKeyPolicy(tenantId);
    expect(getPolicyFetch.mock.calls[0]?.[0]).toBe(
      `/api/admin/v1/tenants/${tenantId}/api-key-policy`,
    );
    const setPolicyFetch = stubFetch({ enabled: true });
    await setScopedTenantApiKeyPolicy(tenantId, true);
    expect(setPolicyFetch.mock.calls[0]?.[0]).toBe(
      `/api/admin/v1/tenants/${tenantId}/api-key-policy`,
    );
    expect(
      JSON.parse(String(setPolicyFetch.mock.calls[0]?.[1]?.body)),
    ).toEqual({ enabled: true });
  });
});
