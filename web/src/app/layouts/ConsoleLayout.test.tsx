import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SessionContext } from '../../features/auth/session-context';
import type { Session } from '../../features/auth/types';
import { redirectToLogin } from '../../shared/api/navigation';
import { emptyResponse, jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { setMockViewportWidth } from '../../test/setup';
import { ConsoleLayout } from './ConsoleLayout';

vi.mock('../../shared/api/navigation', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('../../shared/api/navigation')>();
  return { ...actual, redirectToLogin: vi.fn() };
});

interface RenderOptions {
  roles?: Session['user']['roles'];
  displayName?: string | null;
  email?: string;
}

function renderLayout({
  roles = [],
  displayName = '当前用户',
  email = 'user@example.com',
}: RenderOptions = {}) {
  const session: Session = {
    user: {
      id: 'user-1',
      subject: 'subject-1',
      email,
      display_name: displayName ?? '',
      status: 'active',
      roles,
      last_login_at: null,
    },
    expires_at: '2026-12-23T02:00:00Z',
  };

  return renderWithProviders(
    <SessionContext.Provider value={session}>
      <MemoryRouter initialEntries={['/console/models']}>
        <Routes>
          <Route path="/console" element={<ConsoleLayout />}>
            <Route path="models" element={<div>我的模型内容</div>} />
            <Route path="api-keys" element={<div>访问密钥内容</div>} />
            <Route path="usage" element={<div>额度与用量内容</div>} />
          </Route>
          <Route
            path="/admin/overview"
            element={<div>管理概览内容</div>}
          />
        </Routes>
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

describe('ConsoleLayout', () => {
  beforeEach(() => {
    window.localStorage.clear();
    vi.clearAllMocks();
    setMockViewportWidth(1280);
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('places the product brand before navigation and the account on the right', () => {
    renderLayout();

    const header = screen.getByRole('banner');
    const brand = within(header).getByLabelText('天启 AI 网关用户控制台');
    const navigation = within(header).getByRole('menu', {
      name: '用户控制台导航',
    });
    const identity = within(header).getByRole('button', {
      name: '当前用户菜单',
    });

    expect(within(brand).getByText('天启 AI 网关')).toBeInTheDocument();
    expect(within(brand).getByText('天启 AI 网关')).toHaveClass(
      'console-brand__title',
    );
    expect(within(brand).getByText('用户控制台')).toBeInTheDocument();
    expect(within(brand).queryByText('user@example.com')).not.toBeInTheDocument();
    expect(identity).toHaveTextContent('当前用户');
    expect(identity).toHaveTextContent('user@example.com');
    expect(
      brand.compareDocumentPosition(navigation) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      navigation.compareDocumentPosition(identity) &
        Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(
      within(header).queryByRole('button', { name: '登出' }),
    ).not.toBeInTheDocument();
    expect(
      within(header).queryByRole('button', { name: '返回管理后台' }),
    ).not.toBeInTheDocument();
  });

  it('shows the admin menu item only to management users', async () => {
    const user = userEvent.setup();
    renderLayout({ roles: ['viewer'] });

    await user.click(screen.getByRole('button', { name: '当前用户菜单' }));

    expect(
      await screen.findByRole('menuitem', { name: '返回管理后台' }),
    ).toBeInTheDocument();
  });

  it('hides the admin menu item from users without management roles', async () => {
    const user = userEvent.setup();
    renderLayout();

    await user.click(screen.getByRole('button', { name: '当前用户菜单' }));

    expect(
      await screen.findByRole('menuitem', { name: '退出登录' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('menuitem', { name: '返回管理后台' }),
    ).not.toBeInTheDocument();
  });

  it('logs out through a same-origin POST', async () => {
    const user = userEvent.setup();
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(emptyResponse()));
    renderLayout();

    await user.click(screen.getByRole('button', { name: '当前用户菜单' }));
    await user.click(await screen.findByRole('menuitem', { name: '退出登录' }));

    expect(await vi.waitFor(() => expect(redirectToLogin).toHaveBeenCalled()));
    const [path, init] = vi.mocked(fetch).mock.calls[0];
    expect(path).toBe('/auth/logout');
    expect(init).toMatchObject({
      method: 'POST',
      credentials: 'same-origin',
    });
    expect(new Headers(init?.headers).has('Origin')).toBe(false);
  });

  it('keeps the session open and reports a failed logout', async () => {
    const user = userEvent.setup();
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse(
          { error: { code: 'logout_failed', message: 'Session is still valid.' } },
          500,
        ),
      ),
    );
    renderLayout();

    await user.click(screen.getByRole('button', { name: '当前用户菜单' }));
    await user.click(await screen.findByRole('menuitem', { name: '退出登录' }));

    expect(
      await screen.findByText('登出失败：Session is still valid.'),
    ).toBeInTheDocument();
    expect(redirectToLogin).not.toHaveBeenCalled();
  });

  it('falls back to the email when the display name is absent', () => {
    renderLayout({ displayName: null });

    expect(
      within(
        screen.getByRole('button', { name: '当前用户菜单' }),
      ).getAllByText('user@example.com'),
    ).toHaveLength(2);
  });

  it('keeps the admin shortcut accessible on mobile', async () => {
    const user = userEvent.setup();
    setMockViewportWidth(375);
    renderLayout({ roles: ['viewer'] });

    await user.click(screen.getByRole('button', { name: '当前用户菜单' }));
    await user.click(
      await screen.findByRole('menuitem', { name: '返回管理后台' }),
    );

    expect(await screen.findByText('管理概览内容')).toBeInTheDocument();
  });

  it('returns to the top when switching console pages', async () => {
    const user = userEvent.setup();
    renderLayout();
    document.documentElement.scrollTop = 160;
    document.body.scrollTop = 160;

    await user.click(screen.getByRole('menuitem', { name: '额度与用量' }));

    expect(await screen.findByText('额度与用量内容')).toBeInTheDocument();
    expect(document.documentElement.scrollTop).toBe(0);
    expect(document.body.scrollTop).toBe(0);
  });
});
