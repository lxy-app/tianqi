import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { SessionContext } from '../../features/auth/session-context';
import type { Session } from '../../features/auth/types';
import { redirectToLogin } from '../../shared/api/navigation';
import { emptyResponse, jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { AdminLayout } from './AdminLayout';

vi.mock('../../shared/api/navigation', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('../../shared/api/navigation')>();
  return { ...actual, redirectToLogin: vi.fn() };
});

const session: Session = {
  user: {
    id: 'user-1',
    subject: 'subject-1',
    email: 'admin@example.com',
    display_name: '当前管理员',
    status: 'active',
    roles: ['platform_admin'],
    last_login_at: null,
  },
  expires_at: '2026-12-12T02:00:00Z',
};

function renderLayout() {
  return renderWithProviders(
    <SessionContext.Provider value={session}>
      <MemoryRouter initialEntries={['/admin/overview']}>
        <Routes>
          <Route element={<AdminLayout />}>
            <Route
              path="/admin/overview"
              element={<div>概览内容</div>}
            />
          </Route>
        </Routes>
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

describe('AdminLayout', () => {
  it('shows the current user and logs out through a same-origin POST', async () => {
    const user = userEvent.setup();
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(emptyResponse()));
    renderLayout();

    expect(screen.getByText('当前管理员')).toBeInTheDocument();
    expect(screen.getByText('admin@example.com')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /登出/ }));

    expect(await vi.waitFor(() => expect(redirectToLogin).toHaveBeenCalled()));
    const [path, init] = vi.mocked(fetch).mock.calls[0];
    expect(path).toBe('/auth/logout');
    expect(init).toMatchObject({
      method: 'POST',
      credentials: 'same-origin',
    });
    expect(new Headers(init?.headers).has('Origin')).toBe(false);
  });

  it('does not report a successful logout when the backend rejects it', async () => {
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

    await user.click(screen.getByRole('button', { name: /登出/ }));

    expect(
      await screen.findByText('登出失败：Session is still valid.'),
    ).toBeInTheDocument();
    expect(redirectToLogin).not.toHaveBeenCalled();
  });
});
