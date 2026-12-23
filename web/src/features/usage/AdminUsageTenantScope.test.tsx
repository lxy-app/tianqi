import { screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../../test/render';
import { SessionContext } from '../auth/session-context';
import type { Session } from '../auth/types';
import { fetchTenantScopeOptions } from '../tenant-scope/api';
import { getAdminUsageBreakdown, getAdminUsageSummary } from './api';
import { AdminUsagePage } from './AdminUsagePage';
import {
  adminUsageBreakdownQueryKey,
  adminUsageSummaryQueryKey,
} from './queries';
import type { UsageBreakdownResponse, UsageSummary } from './types';

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>();
  return {
    ...actual,
    getAdminUsageSummary: vi.fn(),
    getAdminUsageBreakdown: vi.fn(),
  };
});

vi.mock('../tenant-scope/api', () => ({
  fetchTenantScopeOptions: vi.fn(),
}));

const summaryMock = vi.mocked(getAdminUsageSummary);
const breakdownMock = vi.mocked(getAdminUsageBreakdown);
const tenantsMock = vi.mocked(fetchTenantScopeOptions);

const stubSummary = {
  range: {
    from: '2026-12-01T00:00:00Z',
    to: '2026-12-08T00:00:00Z',
    granularity: 'day',
    timezone: 'Asia/Shanghai',
  },
  generated_at: '2026-12-08T00:00:00Z',
  totals: {
    amounts: [],
    tokens: { total: 0 },
    calls: { total: 0 },
    performance: {},
    success_rate: 1,
    cache_hit_rate: 0,
  },
  series: [],
} as unknown as UsageSummary;

const tenantList = [
  {
    id: 'default-uuid',
    slug: 'default',
    name: '默认租户',
    status: 'active' as const,
  },
  {
    id: 'tenant-b-uuid',
    slug: 'tenant-b',
    name: '租户B',
    status: 'active' as const,
  },
];

function session(roles: Session['user']['roles']): Session {
  return {
    user: {
      id: 'u-admin',
      subject: 'admin-sub',
      email: 'admin@example.com',
      display_name: 'Admin',
      status: 'active',
      roles,
      last_login_at: null,
    },
    expires_at: '2026-12-24T00:00:00Z',
  };
}

function renderUsage(initialEntry: string, roles: Session['user']['roles'] = ['platform_admin']) {
  return renderWithProviders(
    <SessionContext.Provider value={session(roles)}>
      <MemoryRouter initialEntries={[initialEntry]}>
        <AdminUsagePage />
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

describe('AdminUsagePage tenant scope', () => {
  beforeEach(() => {
    summaryMock.mockReset();
    breakdownMock.mockReset();
    tenantsMock.mockReset();
    summaryMock.mockResolvedValue(stubSummary);
    breakdownMock.mockImplementation(async (_range, dimension) =>
      ({
        dimension,
        page: 1,
        page_size: 20,
        total: 0,
        items: [],
      }) as unknown as UsageBreakdownResponse,
    );
    tenantsMock.mockResolvedValue(tenantList);
  });

  it('uses defaultTenant UUID when unselected so Selector display matches summary and both breakdowns', async () => {
    renderUsage('/admin/usage?dimension=model');

    await waitFor(() => expect(summaryMock).toHaveBeenCalled());
    expect(screen.getByLabelText('租户范围')).toBeInTheDocument();
    expect(summaryMock.mock.calls.length).toBeGreaterThan(0);
    expect(
      summaryMock.mock.calls.every(
        (call) => call[1]?.tenant_id === 'default-uuid',
      ),
    ).toBe(true);

    await waitFor(() => {
      expect(breakdownMock).toHaveBeenCalledWith(
        expect.any(Object),
        'user',
        expect.objectContaining({
          scope: expect.objectContaining({ tenant_id: 'default-uuid' }),
        }),
        expect.any(AbortSignal),
      );
    });
    expect(breakdownMock).toHaveBeenCalledWith(
      expect.any(Object),
      'model',
      expect.objectContaining({
        scope: expect.objectContaining({ tenant_id: 'default-uuid' }),
      }),
      expect.any(AbortSignal),
    );
    expect(
      breakdownMock.mock.calls.every(
        (call) => call[2]?.scope?.tenant_id === 'default-uuid',
      ),
    ).toBe(true);
  });

  it('uses explicit URL tenant_id for summary and both breakdowns and keeps caches separated', async () => {
    renderUsage('/admin/usage?tenant_id=tenant-b-uuid');

    await waitFor(() => expect(summaryMock).toHaveBeenCalled());
    expect(
      summaryMock.mock.calls.every(
        (call) => call[1]?.tenant_id === 'tenant-b-uuid',
      ),
    ).toBe(true);
    expect(
      breakdownMock.mock.calls.every(
        (call) => call[2]?.scope?.tenant_id === 'tenant-b-uuid',
      ),
    ).toBe(true);

    const range = { from: 'a', to: 'b', granularity: 'day' as const };
    expect(
      adminUsageSummaryQueryKey(range, { tenant_id: 'tenant-a' }),
    ).not.toEqual(adminUsageSummaryQueryKey(range, { tenant_id: 'tenant-b' }));
    expect(
      adminUsageBreakdownQueryKey(range, 'user', {
        scope: { tenant_id: 'tenant-a' },
      }),
    ).not.toEqual(
      adminUsageBreakdownQueryKey(range, 'user', {
        scope: { tenant_id: 'tenant-b' },
      }),
    );
  });

  it('shows an explicit error and blocks usage requests when default tenant directory fails to load', async () => {
    tenantsMock.mockRejectedValue(new Error('tenants unavailable'));
    renderUsage('/admin/usage');

    expect(await screen.findByText('无法确定默认租户范围')).toBeInTheDocument();
    expect(summaryMock).not.toHaveBeenCalled();
    expect(breakdownMock).not.toHaveBeenCalled();
  });
});
