import { fireEvent, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { SessionContext } from '../auth/session-context';
import type { Session } from '../auth/types';
import { TenantScopeSelect } from './TenantScopeSelect';
import {
  buildTenantScopeSearchParams,
  resolveTenantScopeTenantId,
  useTenantScope,
} from './useTenantScope';

const defaultTenant = {
  id: 'tenant-default-uuid',
  slug: 'default',
  name: '默认租户',
  status: 'active' as const,
};

const tenantB = {
  id: 'tenant-b-uuid',
  slug: 'tenant-b',
  name: '研发二部',
  status: 'active' as const,
};

function sessionWithRoles(roles: Session['user']['roles']): Session {
  return {
    user: {
      id: 'user-1',
      subject: 'subject-1',
      email: 'admin@example.com',
      display_name: 'Test User',
      status: 'active',
      roles,
      last_login_at: null,
    },
    expires_at: '2026-12-24T00:00:00Z',
  };
}

function LocationProbe() {
  const location = useLocation();
  return <output data-testid="location">{location.search}</output>;
}

function ScopeProbe() {
  const scope = useTenantScope();
  return (
    <div>
      <output data-testid="scope-tenant-id">{scope.tenantId ?? 'default-scope'}</output>
      <output data-testid="scope-key">{scope.scopeKey}</output>
      <output data-testid="selected-slug">
        {scope.selectedTenant?.slug ?? 'unknown'}
      </output>
      <button
        type="button"
        onClick={() => scope.setTenantId(tenantB.id)}
      >
        切到 B
      </button>
    </div>
  );
}

function stubTenantsFetch() {
  const fetchMock = vi.fn(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), 'http://localhost');
      if (url.pathname === '/api/admin/v1/tenants' && (init?.method ?? 'GET') === 'GET') {
        return jsonResponse({
          items: [defaultTenant, tenantB],
          page: Number(url.searchParams.get('page') ?? 1),
          page_size: 100,
          total: 2,
        });
      }
      throw new Error(`Unexpected fetch ${url}`);
    },
  );
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

function renderScope(
  roles: Session['user']['roles'],
  initialEntry = '/admin/assets?tab=tools',
  ui?: React.ReactElement,
) {
  return renderWithProviders(
    <SessionContext.Provider value={sessionWithRoles(roles)}>
      <MemoryRouter initialEntries={[initialEntry]}>
        {ui ?? (
          <>
            <TenantScopeSelect />
            <ScopeProbe />
          </>
        )}
        <LocationProbe />
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

describe('tenant scope URL helpers', () => {
  it('treats URL tenant_id as authoritative for platform_admin and defaults to default tenant', () => {
    expect(
      resolveTenantScopeTenantId(
        new URLSearchParams('tenant_id=tenant-b-uuid&tab=route'),
        true,
      ),
    ).toBe('tenant-b-uuid');
    expect(
      resolveTenantScopeTenantId(new URLSearchParams('tab=route'), true),
    ).toBeUndefined();
    expect(
      resolveTenantScopeTenantId(new URLSearchParams('tenant_id=%20'), true),
    ).toBeUndefined();
    expect(
      resolveTenantScopeTenantId(
        new URLSearchParams('tenant_id=tenant-b-uuid'),
        false,
      ),
    ).toBeUndefined();
  });

  it('preserves tab and other params while updating or clearing tenant_id', () => {
    const current = new URLSearchParams('tab=policy&tenant_id=old-tenant');
    const updated = buildTenantScopeSearchParams(current, 'tenant-b-uuid');
    expect(updated.get('tab')).toBe('policy');
    expect(updated.get('tenant_id')).toBe('tenant-b-uuid');
    expect(current.get('tenant_id')).toBe('old-tenant');

    const cleared = buildTenantScopeSearchParams(updated, undefined);
    expect(cleared.get('tab')).toBe('policy');
    expect(cleared.has('tenant_id')).toBe(false);
  });
});

describe('useTenantScope and TenantScopeSelect', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it('loads tenants for platform_admin, defaults to slug=default and switches via URL without localStorage', async () => {
    const fetchMock = stubTenantsFetch();
    const setItemSpy = vi.spyOn(Storage.prototype, 'setItem');
    renderScope(['platform_admin'], '/admin/assets?tab=tools');

    expect(screen.getByLabelText('租户范围')).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByTestId('selected-slug')).toHaveTextContent('default'),
    );
    expect(screen.getByTestId('scope-tenant-id')).toHaveTextContent(
      'default-scope',
    );

    // Switch through the actual TenantScopeSelect dropdown.
    const selectInput = screen.getByLabelText('租户范围');
    const selector =
      selectInput.closest('.ant-select')?.querySelector('.ant-select-selector') ??
      selectInput;
    fireEvent.mouseDown(selector);
    const option = await screen.findByText('研发二部（tenant-b）');
    fireEvent.click(option);

    await waitFor(() =>
      expect(screen.getByTestId('location')).toHaveTextContent(
        'tenant_id=tenant-b-uuid',
      ),
    );
    const params = new URLSearchParams(
      screen.getByTestId('location').textContent ?? '',
    );
    expect(params.get('tab')).toBe('tools');
    expect(params.get('tenant_id')).toBe(tenantB.id);
    await waitFor(() =>
      expect(screen.getByTestId('scope-tenant-id')).toHaveTextContent(
        tenantB.id,
      ),
    );
    expect(screen.getByTestId('selected-slug')).toHaveTextContent('tenant-b');

    expect(setItemSpy).not.toHaveBeenCalled();
    const tenantRequests = fetchMock.mock.calls.filter(([url]) =>
      String(url).startsWith('/api/admin/v1/tenants'),
    );
    expect(tenantRequests.length).toBeGreaterThanOrEqual(1);
  });

  it('resolves an explicit URL tenant_id immediately even before tenants finish loading', async () => {
    const fetchMock = stubTenantsFetch();
    renderScope(
      ['platform_admin'],
      `/admin/mcp?tab=policy&tenant_id=${tenantB.id}`,
    );

    expect(screen.getByTestId('scope-tenant-id')).toHaveTextContent(tenantB.id);
    expect(screen.getByTestId('scope-key')).toHaveTextContent(tenantB.id);
    await waitFor(() =>
      expect(screen.getByTestId('selected-slug')).toHaveTextContent('tenant-b'),
    );
    expect(fetchMock).toHaveBeenCalled();
  });

  it('hides selector and skips /tenants requests for non-platform_admin roles', async () => {
    const fetchMock = stubTenantsFetch();
    renderScope(
      ['auditor'],
      `/admin/assets?tab=route&tenant_id=${tenantB.id}`,
    );

    expect(screen.queryByLabelText('租户范围')).not.toBeInTheDocument();
    expect(screen.getByTestId('scope-tenant-id')).toHaveTextContent(
      'default-scope',
    );
    expect(screen.getByTestId('location')).toHaveTextContent(
      `tenant_id=${tenantB.id}`,
    );
    // Give effects a tick to prove no tenants request is fired.
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('clears tenant_id back to default scope when hook setTenantId is undefined', async () => {
    stubTenantsFetch();
    renderScope(
      ['platform_admin'],
      `/admin/assets?tab=route&tenant_id=${tenantB.id}`,
      <ScopeProbeWithReset />,
    );

    await waitFor(() =>
      expect(screen.getByTestId('scope-tenant-id')).toHaveTextContent(
        tenantB.id,
      ),
    );
    fireEvent.click(screen.getByRole('button', { name: '重置默认' }));
    await waitFor(() => {
      const params = new URLSearchParams(
        screen.getByTestId('location').textContent ?? '',
      );
      expect(params.get('tab')).toBe('route');
      expect(params.has('tenant_id')).toBe(false);
    });
    expect(screen.getByTestId('scope-tenant-id')).toHaveTextContent(
      'default-scope',
    );
  });
});

function ScopeProbeWithReset() {
  const scope = useTenantScope();
  return (
    <div>
      <ScopeProbe />
      <button type="button" onClick={() => scope.setTenantId(undefined)}>
        重置默认
      </button>
    </div>
  );
}
