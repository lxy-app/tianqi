import { beforeEach, describe, expect, it, vi } from 'vitest';
import { apiFetch } from '../../shared/api/client';
import { getAdminUsageBreakdown, getAdminUsageSummary, listAdminUserUsage } from './api';

vi.mock('../../shared/api/client', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../shared/api/client')>();
  return { ...actual, apiFetch: vi.fn().mockResolvedValue(undefined) };
});

const fetchMock = vi.mocked(apiFetch);
const range = {
  from: '2026-12-01T00:00:00+08:00',
  to: '2026-12-08T00:00:00+08:00',
  granularity: 'day' as const,
};

describe('usage API', () => {
  beforeEach(() => fetchMock.mockClear());

  it('builds management summary, ranking and user detail queries', async () => {
    await getAdminUsageSummary(range, { user_id: 'user-1' });
    await getAdminUsageBreakdown(range, 'model', {
      orderBy: 'charged',
      currency: 'CNY',
      page: 2,
      pageSize: 50,
    });
    await listAdminUserUsage('user/1', { status: 'failed' }, 1, 20);

    expect(fetchMock.mock.calls.map(([path]) => path)).toEqual([
      '/usage/summary?from=2026-12-01T00%3A00%3A00%2B08%3A00&to=2026-12-08T00%3A00%3A00%2B08%3A00&granularity=day&user_id=user-1',
      '/usage/breakdown?from=2026-12-01T00%3A00%3A00%2B08%3A00&to=2026-12-08T00%3A00%3A00%2B08%3A00&granularity=day&dimension=model&order_by=charged&currency=CNY&page=2&page_size=50',
      '/users/user%2F1/usage?status=failed&page=1&page_size=20',
    ]);
  });

  it('includes tenant_id in summary and breakdown query strings when scoped', async () => {
    await getAdminUsageSummary(range, { tenant_id: 'tenant-b-uuid' });
    await getAdminUsageBreakdown(
      range,
      'user',
      { scope: { logical_model_id: 'm-1', tenant_id: 'tenant-b-uuid' } },
    );

    const paths = fetchMock.mock.calls.map(([path]) => path);
    expect(paths).toHaveLength(2);
    for (const path of paths) {
      const url = new URL(String(path), 'http://localhost');
      expect(url.searchParams.get('tenant_id')).toBe('tenant-b-uuid');
    }
  });
});
