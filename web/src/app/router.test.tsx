import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import {
  MemoryRouter,
  Navigate,
  Route,
  Routes,
} from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { HomeRedirect } from './HomeRedirect';
import { ConsoleLayout } from './layouts/ConsoleLayout';
import { AdminLayout } from './layouts/AdminLayout';
import { RequireAuth } from '../features/auth/RequireAuth';
import type { Session } from '../features/auth/types';
import { jsonResponse } from '../test/http';
import { renderWithProviders } from '../test/render';
import { setMockViewportWidth } from '../test/setup';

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

function renderApp(initialPath: string, roles: Session['user']['roles']) {
  vi.stubGlobal(
    'fetch',
    vi.fn().mockResolvedValue(jsonResponse(session(roles))),
  );
  return renderWithProviders(
    <MemoryRouter initialEntries={[initialPath]}>
      <Routes>
        <Route element={<RequireAuth />}>
          <Route path="/" element={<HomeRedirect />} />
          <Route path="/console" element={<ConsoleLayout />}>
            <Route index element={<Navigate to="models" replace />} />
            <Route path="models" element={<div>我的模型内容</div>} />
            <Route path="api-keys" element={<div>访问密钥内容</div>} />
            <Route path="usage" element={<div>额度与用量内容</div>} />
          </Route>
          <Route path="/admin" element={<AdminLayout />}>
            <Route path="overview" element={<div>管理概览内容</div>} />
          </Route>
        </Route>
      </Routes>
    </MemoryRouter>,
  );
}

describe('account console routing', () => {
  beforeEach(() => {
    window.localStorage.clear();
    setMockViewportWidth(1280);
  });

  it('redirects a user without management roles from root to their models', async () => {
    const user = userEvent.setup();
    renderApp('/', []);

    expect(await screen.findByText('我的模型内容')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '返回管理后台' }),
    ).not.toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: '我的模型' })).toHaveAttribute(
      'aria-current',
      'page',
    );

    await user.click(screen.getByRole('menuitem', { name: '访问密钥' }));
    expect(await screen.findByText('访问密钥内容')).toBeInTheDocument();
    await user.click(screen.getByRole('menuitem', { name: '额度与用量' }));
    expect(await screen.findByText('额度与用量内容')).toBeInTheDocument();
  });

  it('redirects a user without management roles away from AdminLayout', async () => {
    renderApp('/admin/overview', []);

    expect(await screen.findByText('我的模型内容')).toBeInTheDocument();
    expect(screen.queryByText('管理概览内容')).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '用户控制台' }),
    ).not.toBeInTheDocument();
  });

  it('lets management users switch between the admin and user consoles', async () => {
    const user = userEvent.setup();
    renderApp('/', ['viewer']);

    expect(await screen.findByText('管理概览内容')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '当前用户菜单' }));
    await user.click(
      await screen.findByRole('menuitem', { name: '用户控制台' }),
    );
    expect(await screen.findByText('我的模型内容')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '当前用户菜单' }));
    await user.click(
      await screen.findByRole('menuitem', { name: '返回管理后台' }),
    );
    expect(await screen.findByText('管理概览内容')).toBeInTheDocument();
  });

  it('uses models as the default console page', async () => {
    renderApp('/console', []);

    expect(await screen.findByText('我的模型内容')).toBeInTheDocument();
  });
});
