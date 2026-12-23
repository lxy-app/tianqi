import { beforeEach, describe, expect, it, vi } from 'vitest';
import { sameOriginFetch } from '../../shared/api/client';
import {
  createApiKey,
  getApiKeyPolicy,
  getQuota,
  getUsageSummary,
  listAccountModels,
  listApiKeys,
  listApiKeyRouteGroups,
  listFilteredUsage,
  listUsage,
  revokeApiKey,
} from './api';

vi.mock('../../shared/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../shared/api/client')>();
  return { ...actual, sameOriginFetch: vi.fn().mockResolvedValue(undefined) };
});

const fetchMock = vi.mocked(sameOriginFetch);

describe('account API', () => {
  beforeEach(() => {
    fetchMock.mockClear();
  });

  it('uses the account API base directly rather than the admin base', async () => {
    await listAccountModels();
    await listApiKeys();
    await getApiKeyPolicy();
    await createApiKey({ label: '开发机', expires_at: null });
    await revokeApiKey('key/1');
    await getQuota();
    await listUsage({ page: 2, page_size: 50 });

    expect(fetchMock.mock.calls.map(([path]) => path)).toEqual([
      '/api/me/v1/models',
      '/api/me/v1/api-keys',
      '/api/me/v1/api-key-policy',
      '/api/me/v1/api-keys',
      '/api/me/v1/api-keys/key%2F1/revoke',
      '/api/me/v1/quota',
      '/api/me/v1/usage?page=2&page_size=50',
    ]);
    expect(fetchMock).toHaveBeenNthCalledWith(4, '/api/me/v1/api-keys', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ label: '开发机', expires_at: null }),
    });
    expect(fetchMock).toHaveBeenNthCalledWith(
      5,
      '/api/me/v1/api-keys/key%2F1/revoke',
      { method: 'POST' },
    );
  });

  it('encodes usage analytics ranges and filters', async () => {
    await getUsageSummary({
      from: '2026-12-01T00:00:00+08:00',
      to: '2026-12-08T00:00:00+08:00',
      granularity: 'day',
    });
    await listFilteredUsage(
      { page: 1, page_size: 20 },
      { logical_model: 'chat default', status: 'succeeded', charge_basis: 'usage' },
    );
    expect(fetchMock.mock.calls.map(([path]) => path)).toEqual([
      '/api/me/v1/usage/summary?from=2026-12-01T00%3A00%3A00%2B08%3A00&to=2026-12-08T00%3A00%3A00%2B08%3A00&granularity=day',
      '/api/me/v1/usage?page=1&page_size=20&logical_model=chat+default&status=succeeded&charge_basis=usage',
    ]);
  });

  it('lists API key route groups and submits optional route_group_id', async () => {
    const controller = new AbortController();
    await listApiKeyRouteGroups(controller.signal);
    await createApiKey({
      label: '绑组密钥',
      expires_at: null,
      route_group_id: 'group-123',
    });
    await createApiKey({
      label: '默认密钥',
      expires_at: null,
      route_group_id: null,
    });

    expect(fetchMock).toHaveBeenNthCalledWith(
      1,
      '/api/me/v1/api-key-route-groups',
      { signal: controller.signal },
    );
    expect(fetchMock).toHaveBeenNthCalledWith(2, '/api/me/v1/api-keys', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        label: '绑组密钥',
        expires_at: null,
        route_group_id: 'group-123',
      }),
    });
    expect(fetchMock).toHaveBeenNthCalledWith(3, '/api/me/v1/api-keys', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        label: '默认密钥',
        expires_at: null,
        route_group_id: null,
      }),
    });
  });
});
