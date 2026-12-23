import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { SessionContext } from '../auth/session-context';
import type { Session } from '../auth/types';
import { GroupDetailPage } from './GroupDetailPage';
import { GroupsPage } from './GroupsPage';

const TENANT_B_ID = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb';
const DEFAULT_TENANT_ID = 'dddddddd-dddd-4ddd-8ddd-dddddddddddd';

vi.mock('../assets/AssetFormModal', () => ({
  AssetFormModal: (props: {
    mode: string;
    tenantId?: string;
    routeGroupId?: string;
  }) => (
    <div
      data-testid="asset-form-modal-stub"
      data-mode={props.mode}
      data-tenant-id={props.tenantId ?? ''}
      data-group-id={props.routeGroupId ?? ''}
    />
  ),
}));

function session(): Session {
  return {
    user: {
      id: 'admin-1',
      subject: 'admin-sub',
      email: 'admin@example.com',
      display_name: 'Admin',
      status: 'active',
      roles: ['platform_admin'],
      last_login_at: null,
    },
    expires_at: '2026-12-24T00:00:00Z',
  };
}

function groupFixture(id: string, name: string, modelIds: string[] = []) {
  return {
    id,
    name,
    source: 'local' as const,
    member_count: 0,
    model_ids: modelIds,
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-20T00:00:00Z',
  };
}

function installFetchStub(
  overrides: { tenantsGate?: Promise<void> } = {},
) {
  const fetchMock = vi.fn(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), 'http://localhost');
      const method = init?.method ?? 'GET';
      const scope = url.searchParams.get('tenant_id');

      if (url.pathname === '/api/admin/v1/tenants' && method === 'GET') {
        if (overrides.tenantsGate) await overrides.tenantsGate;
        return jsonResponse({
          items: [
            {
              id: DEFAULT_TENANT_ID,
              slug: 'default',
              name: '默认租户',
              status: 'active',
            },
            {
              id: TENANT_B_ID,
              slug: 'tenant-b',
              name: '租户B',
              status: 'active',
            },
          ],
          page: 1,
          page_size: 100,
          total: 2,
        });
      }

      if (url.pathname === '/api/admin/v1/groups' && method === 'GET') {
        const items =
          scope === TENANT_B_ID
            ? [groupFixture('g-b', 'B租户组', ['m-b'])]
            : [groupFixture('g-default', '默认租户组', ['m-d'])];
        return jsonResponse({ items });
      }
      if (url.pathname === '/api/admin/v1/groups' && method === 'POST') {
        const body = JSON.parse(String(init?.body)) as {
          name: string;
          tenant_id?: string;
        };
        return jsonResponse(
          groupFixture('g-created', body.name),
          201,
        );
      }

      if (url.pathname.endsWith('/members') && method === 'GET') {
        return jsonResponse({
          items: [],
          page: 1,
          page_size: 100,
          total: 0,
          complete: true,
        });
      }
      if (url.pathname === '/api/admin/v1/users' && method === 'GET') {
        return jsonResponse({
          items: [
            {
              id: 'user-b-1',
              subject: 'user-b-sub',
              email: 'b@example.com',
              display_name: '租户B成员',
              source: 'oidc',
              tenant: 'tenant-b',
              status: 'active',
              roles: [],
              groups: [],
              session_count: 0,
              last_login_at: null,
            },
          ],
          page: 1,
          page_size: 100,
          total: 1,
        });
      }
      if (url.pathname === '/api/admin/v1/models' && method === 'GET') {
        const id = scope === TENANT_B_ID ? 'm-b' : 'm-d';
        return jsonResponse({
          items: [
            {
              id,
              kind: 'model',
              name: `model-${id}`,
              tenant: scope ?? 'default',
              status: 'enabled',
              created_at: '2026-12-01T00:00:00Z',
              updated_at: '2026-12-01T00:00:00Z',
            },
          ],
          page: 1,
          page_size: 100,
          total: 1,
        });
      }
      if (url.pathname === '/api/admin/v1/routes' && method === 'GET') {
        return jsonResponse({ items: [], page: 1, page_size: 20, total: 0 });
      }
      if (url.pathname.startsWith('/api/admin/v1/channels')) {
        return jsonResponse({ items: [], page: 1, page_size: 100, total: 0 });
      }

      throw new Error(`Unexpected fetch ${method} ${url}`);
    },
  );
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

function renderAt(initialEntry: string, detail = false) {
  return renderWithProviders(
    <SessionContext.Provider value={session()}>
      <MemoryRouter initialEntries={[initialEntry]}>
        <Routes>
          {detail ? (
            <Route path="/admin/groups/:groupId" element={<GroupDetailPage />} />
          ) : (
            <Route path="/admin/groups" element={<GroupsPage />} />
          )}
        </Routes>
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

describe('groups feature tenant scope', () => {
  it('GroupsPage lists and creates groups in scoped tenant and carries tenant_id into detail links', async () => {
    const fetchMock = installFetchStub();
    renderAt(`/admin/groups?tenant_id=${TENANT_B_ID}`);

    expect(await screen.findByText('B租户组')).toBeInTheDocument();
    expect(screen.queryByText('默认租户组')).not.toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: 'B租户组' })[0]).toHaveAttribute(
      'href',
      `/admin/groups/g-b?tenant_id=${TENANT_B_ID}`,
    );

    fireEvent.click(screen.getByRole('button', { name: '新建本地组' }));
    fireEvent.change(await screen.findByLabelText('组名称'), {
      target: { value: 'B新建组' },
    });
    const dialog = screen.getByRole('dialog');
    fireEvent.click(
      within(dialog).getByRole('button', { name: /^创\s*建$/ }),
    );

    await waitFor(() => {
      const postCall = fetchMock.mock.calls.find(
        ([, init]) => init?.method === 'POST',
      );
      expect(postCall).toBeDefined();
      expect(JSON.parse(String(postCall?.[1]?.body))).toEqual({
        name: 'B新建组',
        tenant_id: TENANT_B_ID,
      });
    });

    const groupListUrls = fetchMock.mock.calls
      .filter(([, init]) => (init?.method ?? 'GET') === 'GET')
      .map(([input]) => new URL(String(input), 'http://localhost'))
      .filter(
        (url) =>
          url.pathname === '/api/admin/v1/groups' &&
          !url.searchParams.has('page'),
      );
    expect(groupListUrls.length).toBeGreaterThan(0);
    expect(
      groupListUrls.every(
        (url) => url.searchParams.get('tenant_id') === TENANT_B_ID,
      ),
    ).toBe(true);
  });

  it('GroupDetailPage and GroupModelsRoutesTab load non-default group detail, models, routes and AssetFormModal by scope', async () => {
    const fetchMock = installFetchStub();
    renderAt(`/admin/groups/g-b?tenant_id=${TENANT_B_ID}`, true);

    expect(await screen.findByText('B租户组')).toBeInTheDocument();
    expect(screen.queryByText('未找到该分组')).not.toBeInTheDocument();

    // User directory on explicit scope uses the explicit tenant UUID.
    await waitFor(() => {
      const userUrls = fetchMock.mock.calls
        .map(([input]) => new URL(String(input), 'http://localhost'))
        .filter((url) => url.pathname === '/api/admin/v1/users');
      expect(userUrls.length).toBeGreaterThan(0);
      expect(
        userUrls.every(
          (url) => url.searchParams.get('tenant_id') === TENANT_B_ID,
        ),
      ).toBe(true);
    });

    fireEvent.click(
      screen.getByRole('tab', { name: '模型与渠道' }),
    );

    await waitFor(() => {
      const urls = fetchMock.mock.calls
        .map((call) => new URL(String(call[0]), 'http://localhost'))
        .filter(() => true);
      expect(
        urls.some(
          (url) =>
            url.pathname === '/api/admin/v1/models' &&
            url.searchParams.get('tenant_id') === TENANT_B_ID,
        ),
      ).toBe(true);
      expect(
        urls.some(
          (url) =>
            url.pathname === '/api/admin/v1/routes' &&
            url.searchParams.get('tenant_id') === TENANT_B_ID &&
            url.searchParams.get('group_id') === 'g-b',
        ),
      ).toBe(true);
    });

    fireEvent.click(
      screen.getByRole('button', { name: '创建组路由' }),
    );
    const modal = await screen.findByTestId('asset-form-modal-stub');
    expect(modal).toHaveAttribute('data-mode', 'create');
    expect(modal).toHaveAttribute('data-group-id', 'g-b');
    expect(modal).toHaveAttribute('data-tenant-id', TENANT_B_ID);
  });

  it('member directory never falls back to all-platform users while default tenant UUID is unresolved', async () => {
    let releaseTenants!: () => void;
    const tenantsGate = new Promise<void>((resolve) => {
      releaseTenants = resolve;
    });
    const fetchMock = installFetchStub({ tenantsGate });
    renderAt('/admin/groups/g-default', true);

    // Group list itself defaults via backend None=default; member directory
    // must stay idle until /tenants supplies the default tenant UUID.
    await screen.findByText('默认租户组');
    await new Promise((resolve) => setTimeout(resolve, 30));
    const usersBefore = fetchMock.mock.calls.filter(
      ([input]) =>
        new URL(String(input), 'http://localhost').pathname ===
        '/api/admin/v1/users',
    );
    expect(usersBefore).toHaveLength(0);

    releaseTenants();
    await waitFor(() => {
      const userUrls = fetchMock.mock.calls
        .map(([input]) => new URL(String(input), 'http://localhost'))
        .filter((url) => url.pathname === '/api/admin/v1/users');
      expect(userUrls.length).toBeGreaterThan(0);
      expect(
        userUrls.every(
          (url) =>
            url.searchParams.get('tenant_id') === DEFAULT_TENANT_ID,
        ),
      ).toBe(true);
    });
  });
});
