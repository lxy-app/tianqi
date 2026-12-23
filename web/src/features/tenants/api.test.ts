import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../shared/api/errors';
import { emptyResponse, jsonResponse } from '../../test/http';
import {
  createIdentityBinding,
  createTenant,
  deleteIdentityBinding,
  disableTenant,
  enableTenant,
  getTenant,
  getTenantApiKeyPolicy,
  isUnknownOutcomeError,
  listIdentityBindings,
  listTenants,
  setTenantApiKeyPolicy,
  setTenantStatus,
  updateTenant,
} from './api';
import type {
  IdentityBindingResponse,
  TenantResponse,
} from './types';

vi.mock('../../shared/api/navigation', () => ({
  redirectToLogin: vi.fn(),
}));

const tenantFixture: TenantResponse = {
  id: 'tenant-1',
  slug: 'team-a',
  name: '研发一组',
  description: '研发部门',
  status: 'active',
  api_keys_enabled: false,
  counts: {
    user_count: 12,
    active_user_count: 10,
    model_count: 5,
    channel_count: 3,
    mcp_service_count: 2,
  },
  created_at: '2026-12-20T01:00:00Z',
  updated_at: '2026-12-21T01:00:00Z',
  disabled_at: null,
};

const bindingFixture: IdentityBindingResponse = {
  id: 'binding-1',
  tenant_id: 'tenant-1',
  issuer: 'https://dex.example.com',
  subject: 'sub-1',
  created_at: '2026-12-22T01:00:00Z',
};

function stubFetch(body: unknown, status = 200) {
  const fetchMock = vi.fn().mockResolvedValue(jsonResponse(body, status));
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

function lastCall(fetchMock: ReturnType<typeof vi.fn>) {
  return fetchMock.mock.calls.at(-1) as unknown as [string, RequestInit];
}

describe('tenants api', () => {
  it('lists tenants with page, page_size, query and status query params', async () => {
    const body = {
      items: [tenantFixture],
      page: 2,
      page_size: 20,
      total: 25,
    };
    const fetchMock = stubFetch(body);

    const result = await listTenants({
      page: 2,
      page_size: 20,
      query: '研发',
      status: 'disabled',
    });

    expect(result).toEqual(body);
    const [url, init] = lastCall(fetchMock);
    const parsed = new URL(url, 'http://localhost');
    expect(parsed.pathname).toBe('/api/admin/v1/tenants');
    expect(parsed.searchParams.get('page')).toBe('2');
    expect(parsed.searchParams.get('page_size')).toBe('20');
    expect(parsed.searchParams.get('query')).toBe('研发');
    expect(parsed.searchParams.get('status')).toBe('disabled');
    expect(init.credentials).toBe('same-origin');

    await listTenants({ page: 1, page_size: 20, query: '' });
    const [bareUrl] = lastCall(fetchMock);
    expect(bareUrl).toBe('/api/admin/v1/tenants?page=1&page_size=20');
  });

  it('creates tenants with POST and update with PUT excluding slug', async () => {
    const fetchMock = stubFetch({ tenant: tenantFixture });

    const created = await createTenant({
      slug: 'team-a',
      name: '研发一组',
      description: '研发部门',
    });
    expect(created).toEqual({ tenant: tenantFixture });
    let [url, init] = lastCall(fetchMock);
    expect(url).toBe('/api/admin/v1/tenants');
    expect(init).toMatchObject({
      method: 'POST',
      credentials: 'same-origin',
    });
    expect(JSON.parse(String(init.body))).toEqual({
      slug: 'team-a',
      name: '研发一组',
      description: '研发部门',
    });
    expect(new Headers(init.headers).has('Origin')).toBe(false);

    await updateTenant('tenant-1', { name: '新名称' });
    [url, init] = lastCall(fetchMock);
    expect(url).toBe('/api/admin/v1/tenants/tenant-1');
    expect(init.method).toBe('PUT');
    const updateBody = JSON.parse(String(init.body)) as Record<string, unknown>;
    expect(updateBody).toEqual({ name: '新名称' });
    expect('slug' in updateBody).toBe(false);
  });

  it('fetches a bare tenant detail by encoded id', async () => {
    const fetchMock = stubFetch(tenantFixture);
    const result = await getTenant('tenant/1');
    expect(result).toEqual(tenantFixture);
    const [url, init] = lastCall(fetchMock);
    expect(url).toBe('/api/admin/v1/tenants/tenant%2F1');
    expect(init.method ?? 'GET').toBe('GET');
  });

  it('disables and enables tenants via POST without a body', async () => {
    const fetchMock = stubFetch({ tenant: tenantFixture });

    await disableTenant('tenant-1');
    let [url, init] = lastCall(fetchMock);
    expect(url).toBe('/api/admin/v1/tenants/tenant-1/disable');
    expect(init.method).toBe('POST');
    expect(init.body).toBeUndefined();
    expect(new Headers(init.headers).has('Content-Type')).toBe(false);

    await enableTenant('tenant-1');
    [url, init] = lastCall(fetchMock);
    expect(url).toBe('/api/admin/v1/tenants/tenant-1/enable');
    expect(init.method).toBe('POST');

    await setTenantStatus('tenant-1', 'disabled');
    [url] = lastCall(fetchMock);
    expect(url).toBe('/api/admin/v1/tenants/tenant-1/disable');
    await setTenantStatus('tenant-1', 'active');
    [url] = lastCall(fetchMock);
    expect(url).toBe('/api/admin/v1/tenants/tenant-1/enable');
  });

  it('reads and updates per-tenant api-key-policy with bare {enabled}', async () => {
    const fetchMock = stubFetch({ enabled: true });

    const policy = await getTenantApiKeyPolicy('tenant-1');
    expect(policy).toEqual({ enabled: true });
    let [url, init] = lastCall(fetchMock);
    expect(url).toBe('/api/admin/v1/tenants/tenant-1/api-key-policy');
    expect(init.method ?? 'GET').toBe('GET');

    const updated = await setTenantApiKeyPolicy('tenant-1', false);
    expect(updated).toEqual({ enabled: true });
    [url, init] = lastCall(fetchMock);
    expect(url).toBe('/api/admin/v1/tenants/tenant-1/api-key-policy');
    expect(init.method).toBe('PUT');
    expect(JSON.parse(String(init.body))).toEqual({ enabled: false });
  });

  it('manages identity bindings and handles bare POST response and 204 delete', async () => {
    const fetchMock = stubFetch({ items: [bindingFixture] });
    const list = await listIdentityBindings('tenant-1');
    expect(list).toEqual({ items: [bindingFixture] });
    expect(lastCall(fetchMock)[0]).toBe(
      '/api/admin/v1/tenants/tenant-1/identity-bindings',
    );

    fetchMock.mockResolvedValueOnce(jsonResponse(bindingFixture));
    const created = await createIdentityBinding('tenant-1', {
      issuer: 'https://dex.example.com',
      subject: 'sub-1',
    });
    expect(created).toEqual(bindingFixture);
    const [createUrl, createInit] = lastCall(fetchMock);
    expect(createUrl).toBe(
      '/api/admin/v1/tenants/tenant-1/identity-bindings',
    );
    expect(createInit.method).toBe('POST');
    expect(JSON.parse(String(createInit.body))).toEqual({
      issuer: 'https://dex.example.com',
      subject: 'sub-1',
    });

    const fetchVoid = vi.fn().mockResolvedValue(emptyResponse(204));
    vi.stubGlobal('fetch', fetchVoid);
    await expect(
      deleteIdentityBinding('tenant/1', 'binding/1'),
    ).resolves.toBeUndefined();
    const [deleteUrl, deleteInit] = fetchVoid.mock.calls.at(-1) as [
      string,
      RequestInit,
    ];
    expect(deleteUrl).toBe(
      '/api/admin/v1/tenants/tenant%2F1/identity-bindings/binding%2F1',
    );
    expect(deleteInit.method).toBe('DELETE');
    expect(deleteInit.body).toBeUndefined();
  });

  it('throws ApiError with backend code and message on error envelope', async () => {
    stubFetch(
      {
        error: {
          code: 'tenant_slug_conflict',
          message: 'tenant slug already exists',
        },
      },
      409,
    );
    const failure = createTenant({ slug: 'team-a', name: '研发一组' });
    await expect(failure).rejects.toBeInstanceOf(ApiError);
    await expect(failure).rejects.toMatchObject({
      status: 409,
      code: 'tenant_slug_conflict',
      message: 'tenant slug already exists',
    });
  });

  it('classifies unknown write outcomes separately from 4xx rejections', () => {
    expect(isUnknownOutcomeError(new TypeError('Failed to fetch'))).toBe(true);
    expect(
      isUnknownOutcomeError(new ApiError('unavailable', 503, 'tenant_unavailable')),
    ).toBe(true);
    expect(isUnknownOutcomeError(new ApiError('timeout', 504, 'timeout'))).toBe(
      true,
    );
    expect(isUnknownOutcomeError(new ApiError('bad request', 400, 'invalid_tenant'))).toBe(
      false,
    );
    expect(isUnknownOutcomeError(new ApiError('conflict', 409, 'tenant_slug_conflict'))).toBe(
      false,
    );
  });
});
