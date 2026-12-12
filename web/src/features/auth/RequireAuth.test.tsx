import { screen } from '@testing-library/react';
import {
  RouterProvider,
  createMemoryRouter,
  useOutlet,
} from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  buildLoginUrl,
  getCurrentReturnTo,
  redirectToLogin,
} from '../../shared/api/navigation';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { RequireAuth } from './RequireAuth';
import { useSession } from './session-context';
import type { Session } from './types';

vi.mock('../../shared/api/navigation', async (importOriginal) => {
  const actual =
    await importOriginal<typeof import('../../shared/api/navigation')>();
  return { ...actual, redirectToLogin: vi.fn() };
});

const session: Session = {
  user: {
    id: 'user-1',
    subject: 'oidc-subject-1',
    email: 'admin@example.com',
    display_name: '平台管理员',
    status: 'active',
    roles: ['platform_admin'],
    last_login_at: '2026-12-12T01:00:00Z',
  },
  expires_at: '2026-12-12T02:00:00Z',
};

function ProtectedContent() {
  const outlet = useOutlet();
  return outlet ?? <div>受保护内容</div>;
}

function SessionIdentity() {
  const { user } = useSession();
  return <div>当前身份：{user.display_name}</div>;
}

function renderProtectedRoute() {
  const router = createMemoryRouter(
    [
      {
        path: '/admin',
        element: <RequireAuth />,
        children: [
          {
            path: 'users',
            element: <ProtectedContent />,
            children: [{ index: true, element: <SessionIdentity /> }],
          },
        ],
      },
    ],
    { initialEntries: ['/admin/users?status=active'] },
  );
  return renderWithProviders(<RouterProvider router={router} />);
}

describe('RequireAuth', () => {
  beforeEach(() => {
    window.history.pushState({}, '', '/admin/users?status=active#roles');
  });

  it('redirects a 401 to the full-page login with the current internal path', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse(
          { error: { code: 'unauthenticated', message: 'Login required.' } },
          401,
        ),
      ),
    );

    renderProtectedRoute();

    await screen.findByText('登录状态已失效');
    expect(redirectToLogin).toHaveBeenCalledTimes(1);
    expect(buildLoginUrl(getCurrentReturnTo())).toBe(
      '/auth/login?return_to=%2Fadmin%2Fusers%3Fstatus%3Dactive%23roles',
    );
    expect(screen.queryByText('当前身份：平台管理员')).not.toBeInTheDocument();
  });

  it('renders an explicit forbidden page instead of protected content on 403', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse(
          { error: { code: 'forbidden', message: 'Administrator role required.' } },
          403,
        ),
      ),
    );

    renderProtectedRoute();

    expect(await screen.findByText('无权访问')).toBeInTheDocument();
    expect(screen.getByText('Administrator role required.')).toBeInTheDocument();
    expect(redirectToLogin).not.toHaveBeenCalled();
    expect(screen.queryByText('当前身份：平台管理员')).not.toBeInTheDocument();
  });

  it('provides the same-origin HttpOnly session user to protected routes', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(jsonResponse(session)),
    );

    renderProtectedRoute();

    expect(await screen.findByText('当前身份：平台管理员')).toBeInTheDocument();
    expect(fetch).toHaveBeenCalledWith(
      '/auth/session',
      expect.objectContaining({ credentials: 'same-origin' }),
    );
    expect(window.localStorage.length).toBe(0);
  });
});
