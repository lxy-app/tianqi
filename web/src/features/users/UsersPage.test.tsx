import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { redirectToLogin } from '../../shared/api/navigation';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { UsersPage } from './UsersPage';
import type { AdminUser, UserListResponse } from './types';

vi.mock('../../shared/api/navigation', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('../../shared/api/navigation')>();
  return { ...actual, redirectToLogin: vi.fn() };
});

const alice: AdminUser = {
  id: 'user-1',
  subject: 'oidc-alice',
  email: 'alice@example.com',
  display_name: 'Alice',
  source: 'oidc',
  tenant: 'tenant-a',
  status: 'active',
  roles: ['platform_admin', 'viewer'],
  groups: ['admins'],
  last_login_at: '2026-12-12T01:00:00Z',
  session_count: 2,
};

function pageResponse(
  items: AdminUser[] = [],
  overrides: Partial<UserListResponse> = {},
): UserListResponse {
  return {
    items,
    page: 1,
    page_size: 20,
    total: items.length,
    ...overrides,
  };
}

function renderPage() {
  return renderWithProviders(
    <MemoryRouter>
      <UsersPage />
    </MemoryRouter>,
  );
}

function lastRequestedUrl(fetchMock: ReturnType<typeof vi.fn>) {
  const call = fetchMock.mock.calls.at(-1);
  return new URL(String(call?.[0]), 'http://localhost');
}

describe('UsersPage', () => {
  it('renders a loading state before the request resolves', () => {
    vi.stubGlobal('fetch', vi.fn().mockReturnValue(new Promise(() => {})));

    renderPage();

    expect(screen.getByText('用户管理')).toBeInTheDocument();
    expect(document.querySelector('.ant-card-loading')).toBeInTheDocument();
  });

  it('renders users and requests the selected page', async () => {
    const user = userEvent.setup();
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse(pageResponse([alice], { total: 45 })))
      .mockResolvedValueOnce(
        jsonResponse(pageResponse([], { page: 2, total: 45 })),
      );
    vi.stubGlobal('fetch', fetchMock);
    renderPage();

    expect(await screen.findByText('alice@example.com')).toBeInTheDocument();
    expect(screen.getByText('oidc-alice')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Page 2' }));

    await vi.waitFor(() => {
      expect(fetchMock).toHaveBeenCalledTimes(2);
    });
    expect(lastRequestedUrl(fetchMock).searchParams.get('page')).toBe('2');
  });

  it('keeps search and status together in the backend query', async () => {
    const user = userEvent.setup();
    const fetchMock = vi.fn().mockResolvedValue(jsonResponse(pageResponse()));
    vi.stubGlobal('fetch', fetchMock);
    renderPage();
    await screen.findByText('暂无用户');

    await user.type(screen.getByLabelText('搜索用户'), 'alice{Enter}');
    await vi.waitFor(() => {
      expect(lastRequestedUrl(fetchMock).searchParams.get('query')).toBe(
        'alice',
      );
    });

    await user.click(screen.getByLabelText('按状态筛选'));
    await user.click(await screen.findByText('已禁用'));

    await vi.waitFor(() => {
      const url = lastRequestedUrl(fetchMock);
      expect(url.pathname).toBe('/api/admin/v1/users');
      expect(url.searchParams.get('query')).toBe('alice');
      expect(url.searchParams.get('status')).toBe('disabled');
      expect(url.searchParams.get('page')).toBe('1');
      expect(url.searchParams.get('page_size')).toBe('20');
    });
  }, 15000);

  it('renders an explicit empty state', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(jsonResponse(pageResponse())),
    );

    renderPage();

    expect(await screen.findByText('暂无用户')).toBeInTheDocument();
  });

  it('shows a retryable backend error', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse(
          { error: { code: 'unavailable', message: 'User store unavailable.' } },
          503,
        ),
      ),
    );

    renderPage();

    expect(await screen.findByText('无法加载用户列表')).toBeInTheDocument();
    expect(screen.getByText('User store unavailable.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /重\s*试/ })).toBeEnabled();
  });

  it('renders a forbidden page on 403', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse(
          { error: { code: 'forbidden', message: 'User administration denied.' } },
          403,
        ),
      ),
    );

    renderPage();

    expect(await screen.findByText('无权访问')).toBeInTheDocument();
    expect(screen.getByText('User administration denied.')).toBeInTheDocument();
  });

  it('recovers an expired session through the full-page login redirect', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse(
          { error: { code: 'unauthenticated', message: 'Session expired.' } },
          401,
        ),
      ),
    );

    renderPage();

    expect(await screen.findByText('登录状态已失效')).toBeInTheDocument();
    expect(redirectToLogin).toHaveBeenCalledTimes(1);
    expect(screen.queryByText('用户管理')).not.toBeInTheDocument();
  });
});
