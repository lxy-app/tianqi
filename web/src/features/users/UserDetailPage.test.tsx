import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { SessionContext } from '../auth/session-context';
import type { Role, Session } from '../auth/types';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { UserDetailPage } from './UserDetailPage';
import type { AdminQuota, AdminUser, UserDetailResponse } from './types';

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

const initialQuota: AdminQuota = {
  accounts: [
    {
      currency: 'CNY',
      balance_micros: 100_000_000,
      reserved_micros: 20_000_000,
      available_micros: 80_000_000,
    },
    {
      currency: 'USD',
      balance_micros: 0,
      reserved_micros: 0,
      available_micros: 0,
    },
  ],
};

const emptyUsageSummary = {
  range: {
    from: '2026-11-23T00:00:00+08:00',
    to: '2026-12-23T00:00:00+08:00',
    granularity: 'day',
    timezone: 'Asia/Shanghai',
  },
  generated_at: '2026-12-22T02:00:00Z',
  totals: {
    calls: {
      total: 0,
      succeeded: 0,
      failed: 0,
      incomplete: 0,
      unknown: 0,
      pending: 0,
      missing_usage: 0,
      partial_usage: 0,
    },
    tokens: {
      input: 0,
      output: 0,
      cache_creation_input: 0,
      cache_read_input: 0,
      total: 0,
      calls_with_usage: 0,
    },
    amounts: [],
    performance: {
      ttft_p50_ms: null,
      ttft_p95_ms: null,
      duration_p50_ms: null,
      duration_p95_ms: null,
    },
    success_rate: null,
    cache_hit_rate: null,
  },
  series: [],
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

function sessionWithRoles(roles: Role[]): Session {
  return {
    user: {
      id: 'current-admin',
      subject: 'current-admin',
      email: 'current@example.com',
      display_name: '当前管理员',
      status: 'active',
      roles,
      last_login_at: null,
    },
    expires_at: '2026-12-17T23:00:00Z',
  };
}

type FetchHandler = (
  path: string,
  init?: RequestInit,
) => Response | Promise<Response> | undefined;

function stubDetailFetch(
  handler?: FetchHandler,
  options?: {
    user?: AdminUser;
    tenantEnabled?: boolean;
    userEnabled?: boolean;
    quota?: AdminQuota;
  },
) {
  const user = options?.user ?? admin;
  const fetchMock = vi.fn(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      const path = String(input);
      const custom = await handler?.(path, init);
      if (custom) return custom;
      const url = new URL(path, 'http://localhost');
      switch (url.pathname) {
        case '/api/admin/v1/users/user-1':
          return jsonResponse(detailResponse(user));
        case '/api/admin/v1/users/user-1/api-key-policy': {
          const enabled =
            init?.method === 'PUT'
              ? (JSON.parse(String(init.body)) as { enabled: boolean }).enabled
              : (options?.userEnabled ?? false);
          return jsonResponse({ enabled });
        }
        case `/api/admin/v1/users/${user.id}/tenant-api-key-policy`:
          return jsonResponse({ enabled: options?.tenantEnabled ?? true });
        case '/api/admin/v1/users/user-1/quota':
          return jsonResponse(options?.quota ?? initialQuota);
        case '/api/admin/v1/usage/summary':
          return jsonResponse(emptyUsageSummary);
        case '/api/admin/v1/users/user-1/usage':
          return jsonResponse({ items: [], page: 1, page_size: 20, total: 0 });
        default:
          throw new Error(
            `Unexpected request: ${init?.method ?? 'GET'} ${path}`,
          );
      }
    },
  );
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

function renderDetail(roles: Role[] = ['platform_admin']) {
  return renderWithProviders(
    <SessionContext.Provider value={sessionWithRoles(roles)}>
      <MemoryRouter initialEntries={['/admin/users/user-1']}>
        <Routes>
          <Route path="/admin/users/:userId" element={<UserDetailPage />} />
        </Routes>
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

function callsTo(
  fetchMock: ReturnType<typeof stubDetailFetch>,
  path: string,
  method?: string,
) {
  return fetchMock.mock.calls.filter(
    ([actualPath, init]) =>
      actualPath === path && (!method || init?.method === method),
  );
}

async function submitQuota(user: ReturnType<typeof userEvent.setup>, value: string) {
  await user.click(await screen.findByRole('button', { name: '调整额度' }));
  const dialog = await screen.findByRole('dialog', {
    name: '调整用户余额',
  });
  await user.type(within(dialog).getByLabelText('调额金额'), value);
  await user.click(within(dialog).getByRole('button', { name: '提交调额' }));
}

describe('UserDetailPage', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('updates status using the backend response and renders recent audit events', async () => {
    const user = userEvent.setup();
    const disabled = { ...admin, status: 'disabled' as const };
    const fetchMock = stubDetailFetch((path, init) => {
      if (
        path === '/api/admin/v1/users/user-1/status' &&
        init?.method === 'PUT'
      ) {
        return jsonResponse({ user: disabled });
      }
      return undefined;
    });
    renderDetail();

    expect(await screen.findByText('user.roles.updated')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '禁用用户' }));

    expect(
      await screen.findByText('用户状态已由后端确认更新'),
    ).toBeInTheDocument();
    const statusCalls = callsTo(
      fetchMock,
      '/api/admin/v1/users/user-1/status',
      'PUT',
    );
    expect(statusCalls).toHaveLength(1);
    const [, init] = statusCalls[0];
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
    const fetchMock = stubDetailFetch((path, init) => {
      if (
        path === '/api/admin/v1/users/user-1/roles' &&
        init?.method === 'PUT'
      ) {
        return jsonResponse({ user: updated });
      }
      return undefined;
    });
    renderDetail();

    const roleEditor = await screen.findByLabelText('编辑角色');
    await user.click(roleEditor);
    await user.click(await screen.findByText('审计员'));
    await user.click(screen.getByRole('button', { name: '保存角色' }));

    expect(
      await screen.findByText('用户角色已由后端确认更新'),
    ).toBeInTheDocument();
    const roleCalls = callsTo(
      fetchMock,
      '/api/admin/v1/users/user-1/roles',
      'PUT',
    );
    expect(roleCalls).toHaveLength(1);
    expect(JSON.parse(String(roleCalls[0][1]?.body))).toEqual({
      roles: ['platform_admin', 'auditor'],
    });
  }, 15000);

  it('shows the last-platform-admin backend error without faking success', async () => {
    const user = userEvent.setup();
    const fetchMock = stubDetailFetch((path, init) => {
      if (
        path === '/api/admin/v1/users/user-1/status' &&
        init?.method === 'PUT'
      ) {
        return jsonResponse(
          {
            error: {
              code: 'last_platform_admin',
              message: 'Cannot disable the last platform administrator.',
            },
          },
          409,
        );
      }
      return undefined;
    });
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
    expect(fetchMock).toHaveBeenCalled();
  });

  it('uses the returned raw user policy and computes effective access with tenant OR user', async () => {
    const user = userEvent.setup();
    const fetchMock = stubDetailFetch(undefined, {
      tenantEnabled: false,
      userEnabled: true,
    });
    renderDetail();

    const policySwitch = await screen.findByRole('switch', {
      name: '用户 API Key 策略',
    });
    expect(policySwitch).toBeChecked();
    expect(screen.getByText('有效状态（租户 OR 用户）')).toBeInTheDocument();
    expect(screen.getByText('允许创建与调用')).toBeInTheDocument();
    expect(screen.getByText(/租户或用户任一开启即可创建/)).toBeInTheDocument();

    await user.click(policySwitch);

    expect(
      await screen.findByText('用户 API Key 策略已由后端确认更新'),
    ).toBeInTheDocument();
    const writes = callsTo(
      fetchMock,
      '/api/admin/v1/users/user-1/api-key-policy',
      'PUT',
    );
    expect(writes).toHaveLength(1);
    expect(JSON.parse(String(writes[0][1]?.body))).toEqual({ enabled: false });
    expect(
      screen.getByRole('switch', { name: '用户 API Key 策略' }),
    ).not.toBeChecked();
    expect(screen.getByText('禁止创建与调用')).toBeInTheDocument();
  });

  it('keeps operation_id stable for a manual retry after a network failure', async () => {
    const user = userEvent.setup();
    const operationId = '00000000-0000-4000-8000-000000000001';
    vi.spyOn(globalThis.crypto, 'randomUUID').mockReturnValue(operationId);
    let attempts = 0;
    const fetchMock = stubDetailFetch((path, init) => {
      if (
        path === '/api/admin/v1/users/user-1/quota-adjustments' &&
        init?.method === 'POST'
      ) {
        attempts += 1;
        if (attempts === 1) throw new TypeError('network down');
        return jsonResponse({
          accounts: [
            {
              currency: 'CNY',
              balance_micros: 150_000_000,
              reserved_micros: 20_000_000,
              available_micros: 130_000_000,
            },
            {
              currency: 'USD',
              balance_micros: 0,
              reserved_micros: 0,
              available_micros: 0,
            },
          ],
        });
      }
      return undefined;
    });
    renderDetail();
    await submitQuota(user, '50');

    expect(await screen.findByText('调额结果未知')).toBeInTheDocument();
    expect(screen.getByText(/系统不会自动重试/)).toBeInTheDocument();
    expect(
      callsTo(
        fetchMock,
        '/api/admin/v1/users/user-1/quota-adjustments',
        'POST',
      ),
    ).toHaveLength(1);

    const dialog = screen.getByRole('dialog', {
      name: '调整用户余额',
    });
    await user.click(within(dialog).getByRole('button', { name: /取\s*消/ }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    await user.click(screen.getByRole('button', { name: '调整额度' }));
    const reopenedDialog = screen.getByRole('dialog', {
      name: '调整用户余额',
    });
    expect(
      within(reopenedDialog).getByLabelText('调额金额'),
    ).toHaveDisplayValue('50');
    expect(within(reopenedDialog).getByText(new RegExp(operationId))).toBeInTheDocument();
    await user.click(
      within(reopenedDialog).getByRole('button', { name: '提交调额' }),
    );

    expect(
      await screen.findByText('额度已由后端确认调整，余额已更新'),
    ).toBeInTheDocument();
    expect(screen.getByText('¥150.00')).toBeInTheDocument();
    const posts = callsTo(
      fetchMock,
      '/api/admin/v1/users/user-1/quota-adjustments',
      'POST',
    );
    expect(posts).toHaveLength(2);
    const bodies = posts.map(([, init]) => JSON.parse(String(init?.body)));
    expect(bodies).toEqual([
      { currency: 'CNY', delta_micros: 50_000_000, operation_id: operationId },
      { currency: 'CNY', delta_micros: 50_000_000, operation_id: operationId },
    ]);
  }, 60000);

  it('does not replace an unknown operation when the token delta changes', async () => {
    const user = userEvent.setup();
    const operationId = '00000000-0000-4000-8000-000000000002';
    const randomUUID = vi
      .spyOn(globalThis.crypto, 'randomUUID')
      .mockReturnValue(operationId);
    const fetchMock = stubDetailFetch((path, init) => {
      if (
        path === '/api/admin/v1/users/user-1/quota-adjustments' &&
        init?.method === 'POST'
      ) {
        throw new TypeError('network down');
      }
      return undefined;
    });
    renderDetail();
    await submitQuota(user, '50');

    const dialog = await screen.findByRole('dialog', {
      name: '调整用户余额',
    });
    const input = within(dialog).getByLabelText('调额金额');
    await user.clear(input);
    await user.type(input, '75');
    await user.click(within(dialog).getByRole('button', { name: '提交调额' }));

    expect(
      await within(dialog).findByText(/上一次调额结果未知，请保持原币种和金额重试/),
    ).toBeInTheDocument();
    expect(randomUUID).toHaveBeenCalledTimes(1);
    expect(
      callsTo(
        fetchMock,
        '/api/admin/v1/users/user-1/quota-adjustments',
        'POST',
      ),
    ).toHaveLength(1);
  });

  it.each([
    { status: 503, title: '调额结果未知' },
    { status: 409, title: '调额操作冲突' },
  ])('handles HTTP $status without automatic write retries', async ({ status, title }) => {
    const user = userEvent.setup();
    const fetchMock = stubDetailFetch((path, init) => {
      if (
        path === '/api/admin/v1/users/user-1/quota-adjustments' &&
        init?.method === 'POST'
      ) {
        return jsonResponse(
          { error: { code: 'quota_rejected', message: 'quota rejected' } },
          status,
        );
      }
      return undefined;
    });
    renderDetail();
    await submitQuota(user, '-25');

    expect(await screen.findByText(title)).toBeInTheDocument();
    expect(screen.getByText('quota rejected')).toBeInTheDocument();
    const posts = callsTo(
      fetchMock,
      '/api/admin/v1/users/user-1/quota-adjustments',
      'POST',
    );
    expect(posts).toHaveLength(1);
    expect(JSON.parse(String(posts[0][1]?.body))).toMatchObject({
      currency: 'CNY',
      delta_micros: -25_000_000,
    });

    if (status === 503) {
      await user.click(
        screen.getByRole('button', { name: '刷新余额与审计' }),
      );
      await waitFor(() => {
        expect(
          callsTo(fetchMock, '/api/admin/v1/users/user-1/quota').length,
        ).toBeGreaterThan(1);
      });
      expect(
        callsTo(
          fetchMock,
          '/api/admin/v1/users/user-1/quota-adjustments',
          'POST',
        ),
      ).toHaveLength(1);
    }
  });

  it('hides all write controls from non-platform-admin roles', async () => {
    stubDetailFetch();
    renderDetail(['auditor']);

    expect(await screen.findByText('当前为只读模式')).toBeInTheDocument();
    expect(await screen.findByText('¥100.00')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '调整额度' })).toBeNull();
    expect(screen.queryByRole('button', { name: '禁用用户' })).toBeNull();
    expect(screen.queryByRole('button', { name: '保存角色' })).toBeNull();
    expect(screen.queryByRole('switch')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('编辑角色')).not.toBeInTheDocument();
  });

  it('shows the read-only usage summary to auditors', async () => {
    const user = userEvent.setup();
    stubDetailFetch();
    renderDetail(['auditor']);

    expect(await screen.findByText('用量与 Token 统计')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '加载用量' }));
    expect(await screen.findByText('已确认 Token')).toBeInTheDocument();
    expect(screen.getByText('当前筛选条件下没有调用记录')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '调整额度' })).toBeNull();
  });
});
