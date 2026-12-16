import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { UserDetailPage } from './UserDetailPage';
import type { AdminUser, UserDetailResponse } from './types';

const admin: AdminUser = {
  id: 'user-1',
  subject: 'oidc-admin',
  email: 'admin@example.com',
  display_name: 'Admin',
  source: 'oidc',
  tenant: 'tenant-a',
  status: 'active',
  roles: ['platform_admin'],
  groups: ['admins'],
  last_login_at: '2026-12-12T01:00:00Z',
  session_count: 1,
};

function detailResponse(user = admin): UserDetailResponse {
  return {
    user,
    audit_events: [
      {
        id: 'event-1',
        event_type: 'user.roles.updated',
        actor_user_id: 'actor-1',
        subject_user_id: user.id,
        result: 'success',
        request_id: 'request-1',
        occurred_at: '2026-12-12T01:30:00Z',
        details: { roles: user.roles.join(',') },
      },
    ],
  };
}

function renderDetail() {
  return renderWithProviders(
    <MemoryRouter initialEntries={['/admin/users/user-1']}>
      <Routes>
        <Route path="/admin/users/:userId" element={<UserDetailPage />} />
      </Routes>
    </MemoryRouter>,
  );
}

describe('UserDetailPage', () => {
  it('updates status using the backend response and renders recent audit events', async () => {
    const user = userEvent.setup();
    const disabled = { ...admin, status: 'disabled' as const };
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse(detailResponse()))
      .mockResolvedValueOnce(jsonResponse({ user: disabled }));
    vi.stubGlobal('fetch', fetchMock);
    renderDetail();

    expect(await screen.findByText('user.roles.updated')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '禁用用户' }));

    expect(
      await screen.findByText('用户状态已由后端确认更新'),
    ).toBeInTheDocument();
    const [path, init] = fetchMock.mock.calls[1];
    expect(path).toBe('/api/admin/v1/users/user-1/status');
    expect(init).toMatchObject({ method: 'PUT', credentials: 'same-origin' });
    expect(JSON.parse(String(init?.body))).toEqual({ status: 'disabled' });
    expect(new Headers(init?.headers).has('Origin')).toBe(false);
    expect(
      screen.getByRole('button', { name: '启用用户' }),
    ).toBeInTheDocument();
  });

  it('submits edited roles and only confirms after the backend succeeds', async () => {
    const user = userEvent.setup();
    const updated: AdminUser = {
      ...admin,
      roles: ['platform_admin', 'auditor'],
    };
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse(detailResponse()))
      .mockResolvedValueOnce(jsonResponse({ user: updated }));
    vi.stubGlobal('fetch', fetchMock);
    renderDetail();

    const roleEditor = await screen.findByLabelText('编辑角色');
    await user.click(roleEditor);
    await user.click(await screen.findByText('审计员'));
    await user.click(screen.getByRole('button', { name: '保存角色' }));

    expect(
      await screen.findByText('用户角色已由后端确认更新'),
    ).toBeInTheDocument();
    const [path, init] = fetchMock.mock.calls[1];
    expect(path).toBe('/api/admin/v1/users/user-1/roles');
    expect(JSON.parse(String(init?.body))).toEqual({
      roles: ['platform_admin', 'auditor'],
    });
  }, 15000);

  it('shows the last-platform-admin backend error without faking success', async () => {
    const user = userEvent.setup();
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse(detailResponse()))
      .mockResolvedValueOnce(
        jsonResponse(
          {
            error: {
              code: 'last_platform_admin',
              message: 'Cannot disable the last platform administrator.',
            },
          },
          409,
        ),
      );
    vi.stubGlobal('fetch', fetchMock);
    renderDetail();

    await user.click(
      await screen.findByRole('button', { name: '禁用用户' }),
    );

    expect(
      await screen.findByText('Cannot disable the last platform administrator.'),
    ).toBeInTheDocument();
    expect(screen.getByText('用户状态更新失败')).toBeInTheDocument();
    expect(
      screen.queryByText('用户状态已由后端确认更新'),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '禁用用户' }),
    ).toBeInTheDocument();
  });
});
