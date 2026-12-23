import { configure, screen } from '@testing-library/react';
import { RouterProvider, createMemoryRouter } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { SessionContext } from '../auth/session-context';
import type { Role, Session } from '../auth/types';
import { tenantsRoutes } from './routes';
import type { TenantResponse } from './types';

configure({ asyncUtilTimeout: 15_000 });
vi.setConfig({ testTimeout: 60_000 });

vi.mock('../../shared/api/navigation', () => ({
  redirectToLogin: vi.fn(),
}));

const tenant: TenantResponse = {
  id: 'tenant-1',
  slug: 'team-a',
  name: '研发一组',
  description: '说明',
  status: 'active',
  api_keys_enabled: false,
  counts: {
    user_count: 1,
    active_user_count: 1,
    model_count: 2,
    channel_count: 1,
    mcp_service_count: 0,
  },
  created_at: '2026-12-12T01:00:00Z',
  updated_at: '2026-12-12T01:00:00Z',
  disabled_at: null,
};

function sessionWithRoles(roles: Role[]): Session {
  return {
    expires_at: '2026-12-31T00:00:00Z',
    user: {
      id: 'user-1',
      subject: 'sub-1',
      email: 'admin@example.com',
      display_name: 'Admin',
      status: 'active',
      roles,
      last_login_at: null,
    },
  };
}

function renderRoute(initialEntry: string, roles: Role[]) {
  const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
    const url = new URL(String(input), 'http://localhost');
    if (url.pathname === '/api/admin/v1/tenants') {
      return jsonResponse({
        items: [tenant],
        page: 1,
        page_size: 20,
        total: 1,
      });
    }
    if (url.pathname === '/api/admin/v1/tenants/tenant-1') {
      return jsonResponse(tenant);
    }
    if (url.pathname === '/api/admin/v1/tenants/tenant-1/api-key-policy') {
      return jsonResponse({ enabled: false });
    }
    if (url.pathname === '/api/admin/v1/tenants/tenant-1/identity-bindings') {
      return jsonResponse({ items: [] });
    }
    throw new Error(`Unexpected request: ${url.pathname}`);
  });
  vi.stubGlobal('fetch', fetchMock);

  // react-router's data router constructs `new Request(..., { signal })`; Node's
  // undici Request rejects jsdom's cross-realm AbortSignal, so provide a minimal
  // Request stand-in (these routes have no loaders/actions).
  class RouterRequestStub {
    readonly url: string;
    readonly method: string;
    readonly signal: AbortSignal;
    readonly headers: Headers;

    constructor(input: string, init?: RequestInit) {
      this.url = String(input);
      this.method = init?.method ?? 'GET';
      this.signal = init?.signal ?? new AbortController().signal;
      this.headers = new Headers(init?.headers);
    }
  }
  vi.stubGlobal('Request', RouterRequestStub);

  const router = createMemoryRouter(
    [{ path: '/admin', children: [tenantsRoutes] }],
    { initialEntries: [initialEntry] },
  );

  renderWithProviders(
    <SessionContext.Provider value={sessionWithRoles(roles)}>
      <RouterProvider router={router} />
    </SessionContext.Provider>,
  );
  return { fetchMock, router };
}

describe('tenantsRoutes', () => {
  it('uses tenants path with index and :tenantId children', () => {
    expect(tenantsRoutes.path).toBe('tenants');
    expect(tenantsRoutes.children?.map((child) => ('index' in child && child.index ? 'index' : child.path))).toEqual([
      'index',
      ':tenantId',
    ]);
  });

  it('blocks non-platform_admin on list and detail routes without requests', async () => {
    const list = renderRoute('/admin/tenants', ['viewer']);
    expect(await screen.findByText('无权访问')).toBeInTheDocument();
    expect(list.fetchMock).not.toHaveBeenCalled();
    expect(list.router.state.location.pathname).toBe('/admin/tenants');
  });

  it('blocks non-platform_admin on detail route without requests', async () => {
    const detail = renderRoute('/admin/tenants/tenant-1', ['auditor']);
    expect(await screen.findByText('无权访问')).toBeInTheDocument();
    expect(detail.fetchMock).not.toHaveBeenCalled();
  });

  it('lazy-loads TenantsPage for platform_admin on index route', async () => {
    const { fetchMock } = renderRoute('/admin/tenants', ['platform_admin']);
    expect(
      await screen.findByRole('link', { name: '研发一组' }),
    ).toHaveAttribute('href', '/admin/tenants/tenant-1');
    expect(fetchMock).toHaveBeenCalled();
  });

  it('lazy-loads TenantDetailPage for platform_admin on detail route', async () => {
    renderRoute('/admin/tenants/tenant-1', ['platform_admin']);
    expect(await screen.findByText('基础信息')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '禁用租户' }),
    ).toBeInTheDocument();
  });
});
