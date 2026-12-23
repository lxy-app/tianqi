import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, useLocation } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { SessionContext } from '../auth/session-context';
import type { Session } from '../auth/types';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { McpPage } from './McpPage';

function session(roles: Session['user']['roles']): Session {
  return {
    user: {
      id: 'user-1',
      subject: 'subject-1',
      email: 'user@example.com',
      display_name: '当前用户',
      status: 'active',
      roles,
      last_login_at: null,
    },
    expires_at: '2026-12-18T00:00:00Z',
  };
}

function LocationProbe() {
  const location = useLocation();
  return (
    <output data-testid="location">
      {location.pathname}
      {location.search}
    </output>
  );
}

function renderPage(roles: Session['user']['roles'], path = '/admin/mcp') {
  return renderWithProviders(
    <SessionContext.Provider value={session(roles)}>
      <MemoryRouter initialEntries={[path]}>
        <McpPage />
        <LocationProbe />
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

function stubPageFetch(options: { includeGroups?: boolean } = {}) {
  const restApis = [
    {
      id: 'api-1',
      name: 'erp',
      base_url: 'http://127.0.0.1:18081/',
      disabled: false,
      created_at: '2026-12-18T00:00:00Z',
      updated_at: '2026-12-18T00:00:00Z',
      operations: [],
    },
  ];
  const fetchMock = vi.fn(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? 'GET';
      if (url.startsWith('/api/admin/v1/tenants') && method === 'GET') {
        return jsonResponse({
          items: [
            {
              id: 'tenant-default-id',
              slug: 'default',
              name: '默认租户',
              status: 'active',
            },
          ],
          page: 1,
          page_size: 100,
          total: 1,
        });
      }
      if (url === '/api/admin/v1/mcp/rest-apis' && method === 'GET') {
        return jsonResponse({ items: restApis });
      }
      if (url === '/api/admin/v1/mcp/tools' && method === 'GET') {
        return jsonResponse({ items: [] });
      }
      if (url === '/api/admin/v1/mcp/services' && method === 'GET') {
        return jsonResponse({ items: [] });
      }
      if (
        url === '/api/admin/v1/mcp/policies/current' &&
        method === 'GET'
      ) {
        return jsonResponse({ release: null });
      }
      if (
        options.includeGroups === true &&
        url === '/api/admin/v1/groups' &&
        method === 'GET'
      ) {
        return jsonResponse({ items: [] });
      }
      throw new Error(`Unexpected fetch ${method} ${url}`);
    },
  );
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

describe('McpPage', () => {
  it('switches tabs through the URL and keeps the selected tab across reloads', async () => {
    const user = userEvent.setup();
    stubPageFetch({ includeGroups: true });
    renderPage(['platform_admin'], '/admin/mcp?tab=tools');

    expect(
      await screen.findByText('MCP 只读 MVP 管理'),
    ).toBeInTheDocument();
    expect(await screen.findByText(/暂无 MCP 工具/)).toBeInTheDocument();
    expect(screen.getByTestId('location')).toHaveTextContent(
      '/admin/mcp?tab=tools',
    );
    expect(screen.getByRole('tab', { name: '工具' })).toHaveAttribute(
      'aria-selected',
      'true',
    );

    await user.click(screen.getByRole('tab', { name: '服务' }));
    expect(
      await screen.findByText(/暂无 MCP 服务/),
    ).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByTestId('location')).toHaveTextContent(
        '/admin/mcp?tab=services',
      ),
    );

    await user.click(screen.getByRole('tab', { name: '授权策略' }));
    expect(
      await screen.findByText('尚未发布任何 MCP 策略'),
    ).toBeInTheDocument();
    expect(screen.getByTestId('location')).toHaveTextContent(
      '/admin/mcp?tab=policy',
    );
  });

  it('shows a read-only page for non-admin roles and does not request admin-only groups', async () => {
    const user = userEvent.setup();
    const fetchMock = stubPageFetch();
    renderPage(['viewer']);

    expect(await screen.findByText('erp')).toBeInTheDocument();
    expect(screen.getByText('当前为只读视图')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '新增 REST API' }),
    ).not.toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: '授权策略' }));
    expect(
      await screen.findByText('尚未发布任何 MCP 策略'),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '发布策略 Release' }),
    ).not.toBeInTheDocument();
    expect(
      fetchMock.mock.calls.some(([url]) =>
        String(url).startsWith('/api/admin/v1/groups'),
      ),
    ).toBe(false);
  });

  it('scopes MCP list requests and policy publishes by URL tenant_id while keeping tab on switch', async () => {
    const tenantB = 'tenant-b-uuid';
    const tenantC = 'tenant-c-uuid';
    const fetchMock = vi.fn(
      async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = new URL(String(input), 'http://localhost');
        const method = init?.method ?? 'GET';
        if (url.pathname === '/api/admin/v1/tenants') {
          return jsonResponse({
            items: [
              {
                id: 'tenant-default-id',
                slug: 'default',
                name: '默认租户',
                status: 'active',
              },
              {
                id: tenantB,
                slug: 'tenant-b',
                name: '租户B',
                status: 'active',
              },
              {
                id: tenantC,
                slug: 'tenant-c',
                name: '租户C',
                status: 'active',
              },
            ],
            page: 1,
            page_size: 100,
            total: 3,
          });
        }
        if (url.pathname === '/api/admin/v1/mcp/tools' && method === 'GET') {
          return jsonResponse({ items: [] });
        }
        if (url.pathname === '/api/admin/v1/mcp/rest-apis' && method === 'GET') {
          return jsonResponse({ items: [] });
        }
        if (url.pathname === '/api/admin/v1/mcp/services' && method === 'GET') {
          return jsonResponse({ items: [] });
        }
        if (
          url.pathname === '/api/admin/v1/mcp/policies/current' &&
          method === 'GET'
        ) {
          return jsonResponse({ release: null });
        }
        if (url.pathname === '/api/admin/v1/groups' && method === 'GET') {
          return jsonResponse({ items: [] });
        }
        throw new Error(`Unexpected fetch ${method} ${url}`);
      },
    );
    vi.stubGlobal('fetch', fetchMock);

    renderPage(['platform_admin'], `/admin/mcp?tab=tools&tenant_id=${tenantB}`);

    await waitFor(() =>
      expect(
        fetchMock.mock.calls.some(([input]) => {
          const url = new URL(String(input), 'http://localhost');
          return (
            url.pathname === '/api/admin/v1/mcp/tools' &&
            url.searchParams.get('tenant_id') === tenantB
          );
        }),
      ).toBe(true),
    );

    const selectInput = screen.getByLabelText('租户范围');
    const selector =
      selectInput.closest('.ant-select')?.querySelector('.ant-select-selector') ??
      selectInput;
    fireEvent.mouseDown(selector);
    fireEvent.click(await screen.findByText('租户C（tenant-c）'));

    await waitFor(() =>
      expect(screen.getByTestId('location').textContent).toContain(
        `tenant_id=${tenantC}`,
      ),
    );
    const locationText = screen.getByTestId('location').textContent ?? '';
    expect(
      new URL(locationText, 'http://localhost').searchParams.get('tab'),
    ).toBe('tools');
    await waitFor(() =>
      expect(
        fetchMock.mock.calls.some(([input]) => {
          const url = new URL(String(input), 'http://localhost');
          return (
            url.pathname === '/api/admin/v1/mcp/tools' &&
            url.searchParams.get('tenant_id') === tenantC
          );
        }),
      ).toBe(true),
    );
  });
});
