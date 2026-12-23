import { configure, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { formatDateTime } from '../../shared/format';
import { emptyResponse, jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { SessionContext } from '../auth/session-context';
import type { Role, Session } from '../auth/types';
import { apiKeyPolicyRule } from '../governance/policy';
import { TenantDetailPage } from './TenantDetailPage';
import type { IdentityBindingResponse, TenantResponse } from './types';

configure({ asyncUtilTimeout: 20_000 });
vi.setConfig({ testTimeout: 60_000 });

vi.mock('../../shared/api/navigation', () => ({
  redirectToLogin: vi.fn(),
}));

const baseTenant: TenantResponse = {
  id: 'tenant-1',
  slug: 'team-a',
  name: '研发一组',
  description: '核心研发部门',
  status: 'active',
  api_keys_enabled: false,
  counts: {
    user_count: 42,
    active_user_count: 37,
    model_count: 11,
    channel_count: 6,
    mcp_service_count: 3,
  },
  created_at: '2026-12-12T01:00:00Z',
  updated_at: '2026-12-13T02:30:00Z',
  disabled_at: null,
};

const existingBinding: IdentityBindingResponse = {
  id: 'binding-1',
  tenant_id: 'tenant-1',
  issuer: 'https://dex.example.com',
  subject: 'existing-sub',
  created_at: '2026-12-15T03:00:00Z',
};

function sessionWithRoles(roles: Role[]): Session {
  return {
    expires_at: '2026-12-31T00:00:00Z',
    user: {
      id: 'admin-1',
      subject: 'admin-sub',
      email: 'admin@example.com',
      display_name: '平台管理员',
      status: 'active',
      roles,
      last_login_at: null,
    },
  };
}

interface ServerOptions {
  tenant?: TenantResponse;
  bindings?: IdentityBindingResponse[];
  policyEnabled?: boolean;
  onRequest?: (
    url: URL,
    init?: RequestInit,
  ) => Response | Promise<Response> | undefined | Promise<Response | undefined>;
}

function stubDetailServer(options: ServerOptions = {}) {
  let tenant = options.tenant ?? baseTenant;
  let bindings = options.bindings ?? [existingBinding];
  const policyEnabled = options.policyEnabled ?? tenant.api_keys_enabled;
  let bindingSeq = 100;

  const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input), 'http://localhost');
    const method = init?.method ?? 'GET';

    const custom = await options.onRequest?.(url, init);
    if (custom) return custom;

    const base = `/api/admin/v1/tenants/${tenant.id}`;
    if (url.pathname === base) {
      if (method === 'GET') return jsonResponse(tenant);
      if (method === 'PUT') {
        const body = JSON.parse(String(init?.body)) as {
          name: string;
          description?: string;
        };
        tenant = {
          ...tenant,
          name: body.name,
          description: body.description ?? null,
          updated_at: '2026-12-23T02:00:00Z',
        };
        return jsonResponse({ tenant });
      }
    }
    if (url.pathname === `${base}/disable` && method === 'POST') {
      tenant = {
        ...tenant,
        status: 'disabled',
        disabled_at: '2026-12-23T03:00:00Z',
      };
      return jsonResponse({ tenant });
    }
    if (url.pathname === `${base}/enable` && method === 'POST') {
      tenant = {
        ...tenant,
        status: 'active',
        disabled_at: null,
      };
      return jsonResponse({ tenant });
    }
    if (url.pathname === `${base}/api-key-policy` && method === 'GET') {
      return jsonResponse({ enabled: policyEnabled });
    }
    if (url.pathname === `${base}/identity-bindings`) {
      if (method === 'GET') return jsonResponse({ items: bindings });
      if (method === 'POST') {
        const body = JSON.parse(String(init?.body)) as {
          issuer: string;
          subject: string;
        };
        bindingSeq += 1;
        const binding: IdentityBindingResponse = {
          id: `binding-${bindingSeq}`,
          tenant_id: tenant.id,
          issuer: body.issuer,
          subject: body.subject,
          created_at: '2026-12-23T04:00:00Z',
        };
        bindings = [binding, ...bindings];
        return jsonResponse(binding);
      }
    }
    if (
      url.pathname.startsWith(`${base}/identity-bindings/`) &&
      method === 'DELETE'
    ) {
      const bindingId = decodeURIComponent(
        url.pathname.slice(`${base}/identity-bindings/`.length),
      );
      bindings = bindings.filter((binding) => binding.id !== bindingId);
      return emptyResponse(204);
    }
    throw new Error(`Unexpected request: ${method} ${url.pathname}`);
  });

  vi.stubGlobal('fetch', fetchMock);
  return {
    fetchMock,
    currentTenant: () => tenant,
  };
}

function renderDetail(
  tenantId = 'tenant-1',
  roles: Role[] = ['platform_admin'],
) {
  return renderWithProviders(
    <SessionContext.Provider value={sessionWithRoles(roles)}>
      <MemoryRouter initialEntries={[`/admin/tenants/${tenantId}`]}>
        <Routes>
          <Route path="/admin/tenants/:tenantId" element={<TenantDetailPage />} />
        </Routes>
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

function callsMatching(
  fetchMock: ReturnType<typeof vi.fn>,
  predicate: (url: URL, init: RequestInit) => boolean,
) {
  return fetchMock.mock.calls.filter(([input, init]) => {
    const url = new URL(String(input), 'http://localhost');
    return predicate(url, (init ?? {}) as RequestInit);
  });
}

describe('TenantDetailPage', () => {
  it('blocks non-platform_admin before issuing any detail/policy/binding requests', () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    renderDetail('tenant-1', ['auditor']);

    expect(screen.getByText('无权访问')).toBeInTheDocument();
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('renders basic info, nested counts stats, policy card and bindings', async () => {
    stubDetailServer();
    renderDetail();

    expect(await screen.findByText('核心研发部门', undefined, { timeout: 10_000 })).toBeInTheDocument();
    expect(screen.getByText('基础信息')).toBeInTheDocument();
    expect(screen.getByText('租户统计')).toBeInTheDocument();
    expect(screen.getByText('用户总数')).toBeInTheDocument();
    expect(screen.getByText('42')).toBeInTheDocument();
    expect(screen.getByText('37')).toBeInTheDocument();
    expect(screen.getByText('11')).toBeInTheDocument();
    expect(screen.getByText('6')).toBeInTheDocument();
    expect(screen.getByText('3')).toBeInTheDocument();

    expect(await screen.findByText(apiKeyPolicyRule)).toBeInTheDocument();
    expect(screen.getByText('existing-sub')).toBeInTheDocument();
    expect(screen.getByText('https://dex.example.com')).toBeInTheDocument();
    expect(
      screen.getByText(formatDateTime(existingBinding.created_at)),
    ).toBeInTheDocument();
    expect(
      screen.getByText(formatDateTime(baseTenant.updated_at)),
    ).toBeInTheDocument();
    expect(
      screen.getAllByText(/不影响已存在用户/).length,
    ).toBeGreaterThan(0);
  });

  it('edits name and clears description via PUT without slug, then updates cache', async () => {
    const user = userEvent.setup({ delay: null });
    const { fetchMock } = stubDetailServer();
    renderDetail();

    await screen.findByText('核心研发部门', undefined, { timeout: 10_000 });
    await user.click(screen.getByRole('button', { name: '编辑租户' }));

    const dialog = await screen.findByRole('dialog', { name: '编辑租户' });
    const slugInput = within(dialog).getByLabelText('Slug');
    expect(slugInput).toBeDisabled();
    expect(slugInput).toHaveValue('team-a');
    expect(within(dialog).getByLabelText('租户名称')).toHaveValue('研发一组');

    fireEvent.change(within(dialog).getByLabelText('租户名称'), {
      target: { value: '  新研发部  ' },
    });
    fireEvent.change(within(dialog).getByLabelText('租户描述'), {
      target: { value: '' },
    });
    await user.click(within(dialog).getByRole('button', { name: '保存修改' }));

    await waitFor(() =>
      expect(screen.queryByRole('dialog', { name: '编辑租户' })).toBeNull(),
    );
    const puts = callsMatching(
      fetchMock,
      (url, init) =>
        url.pathname === '/api/admin/v1/tenants/tenant-1' && init.method === 'PUT',
    );
    expect(puts).toHaveLength(1);
    const body = JSON.parse(String(puts[0][1]?.body)) as Record<string, unknown>;
    expect(body).toEqual({ name: '新研发部' });
    expect('slug' in body).toBe(false);
    expect('description' in body).toBe(false);

    expect(await screen.findByText('租户信息已由后端确认更新。')).toBeInTheDocument();
    expect(screen.getAllByText('新研发部').length).toBeGreaterThan(0);
    expect(screen.queryByText('核心研发部门')).toBeNull();
    expect(screen.getAllByText('—').length).toBeGreaterThan(0);
  });

  it('keeps edited inputs on PUT failure and warns on unknown outcome without retry', async () => {
    const user = userEvent.setup({ delay: null });
    let mode: '400' | '503' = '400';
    let putAttempts = 0;
    const { fetchMock } = stubDetailServer({
      onRequest: (url, init) => {
        if (url.pathname === '/api/admin/v1/tenants/tenant-1' && init?.method === 'PUT') {
          putAttempts += 1;
          return mode === '400'
            ? jsonResponse({ error: { code: 'invalid_tenant', message: '名称不合法' } }, 400)
            : jsonResponse({ error: { code: 'tenant_unavailable', message: '服务超时' } }, 503);
        }
        return undefined;
      },
    });
    renderDetail();
    await screen.findByText('核心研发部门', undefined, { timeout: 10_000 });

    await user.click(screen.getByRole('button', { name: '编辑租户' }));
    const dialog = await screen.findByRole('dialog', { name: '编辑租户' });
    fireEvent.change(within(dialog).getByLabelText('租户名称'), {
      target: { value: '保留的草稿名称' },
    });
    await user.click(within(dialog).getByRole('button', { name: '保存修改' }));

    expect(
      await within(dialog).findByText('保存租户失败，输入已保留'),
    ).toBeInTheDocument();
    expect(within(dialog).getByText('名称不合法')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('租户名称')).toHaveValue('保留的草稿名称');
    expect(putAttempts).toBe(1);

    mode = '503';
    await user.click(within(dialog).getByRole('button', { name: '保存修改' }));
    expect(
      await within(dialog).findByText('保存结果未知，请先刷新核对'),
    ).toBeInTheDocument();
    expect(within(dialog).getByText(/不会自动重试/)).toBeInTheDocument();
    expect(within(dialog).getByLabelText('租户名称')).toHaveValue('保留的草稿名称');
    expect(putAttempts).toBe(2);

    const getBefore = callsMatching(
      fetchMock,
      (url, init) => url.pathname === '/api/admin/v1/tenants/tenant-1' && !init.method,
    ).length;
    await user.click(within(dialog).getByRole('button', { name: '刷新核对' }));
    await waitFor(() => {
      const after = callsMatching(
        fetchMock,
        (url, init) => url.pathname === '/api/admin/v1/tenants/tenant-1' && !init.method,
      ).length;
      expect(after).toBeGreaterThan(getBefore);
    });
  });

  it('confirms disable with impact copy, allows default tenant attempt and posts disable', async () => {
    const user = userEvent.setup({ delay: null });
    const defaultTenant: TenantResponse = {
      ...baseTenant,
      id: '00000000-0000-0000-0000-000000000001',
      slug: 'default',
      name: '默认租户',
    };
    const { fetchMock } = stubDetailServer({ tenant: defaultTenant });
    renderDetail(defaultTenant.id);

    await screen.findAllByText('默认租户');
    const disableButton = screen.getByRole('button', { name: '禁用租户' });
    expect(disableButton).toBeEnabled();
    await user.click(disableButton);

    const dialog = await screen.findByRole('dialog', { name: '确认禁用租户' });
    expect(dialog).toHaveTextContent(/新会话和调用将被阻断/);
    expect(dialog).toHaveTextContent(/历史会话记录/);
    expect(dialog).toHaveTextContent(/保留/);
    expect(
      callsMatching(fetchMock, (url) => url.pathname.endsWith('/disable')),
    ).toHaveLength(0);

    await user.click(within(dialog).getByRole('button', { name: '确认禁用' }));

    expect(
      await screen.findByText('租户已禁用，新会话和调用已被阻断；历史数据已保留。'),
    ).toBeInTheDocument();
    const disables = callsMatching(
      fetchMock,
      (url, init) =>
        url.pathname.endsWith('/disable') && init.method === 'POST',
    );
    expect(disables).toHaveLength(1);
    expect(disables[0][1]?.body).toBeUndefined();
    await waitFor(() =>
      expect(screen.getByRole('button', { name: '启用租户' })).toBeInTheDocument(),
    );
    expect(screen.getByText(formatDateTime('2026-12-23T03:00:00Z'))).toBeInTheDocument();
  });

  it('surfaces backend 409 last_platform_admin on disable without hardcoded pre-block and does not retry', async () => {
    const user = userEvent.setup({ delay: null });
    let disableCalls = 0;
    stubDetailServer({
      onRequest: (url, init) => {
        if (url.pathname.endsWith('/disable') && init?.method === 'POST') {
          disableCalls += 1;
          return jsonResponse(
            {
              error: {
                code: 'last_platform_admin',
                message: '其他活跃租户中没有可用的平台管理员',
              },
            },
            409,
          );
        }
        return undefined;
      },
    });
    renderDetail();
    await screen.findByText('核心研发部门', undefined, { timeout: 10_000 });

    await user.click(screen.getByRole('button', { name: '禁用租户' }));
    const dialog = await screen.findByRole('dialog', { name: '确认禁用租户' });
    await user.click(within(dialog).getByRole('button', { name: '确认禁用' }));

    expect(
      await within(dialog).findByText('租户状态更新失败'),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText('其他活跃租户中没有可用的平台管理员'),
    ).toBeInTheDocument();
    expect(disableCalls).toBe(1);
    expect(screen.getAllByText('正常').length).toBeGreaterThan(0);
  });

  it('prompts to refresh and verify on unknown disable outcome with retry:false', async () => {
    const user = userEvent.setup({ delay: null });
    let disableCalls = 0;
    const { fetchMock } = stubDetailServer({
      onRequest: (url, init) => {
        if (url.pathname.endsWith('/disable') && init?.method === 'POST') {
          disableCalls += 1;
          throw new TypeError('network lost');
        }
        return undefined;
      },
    });
    renderDetail();
    await screen.findByText('核心研发部门', undefined, { timeout: 10_000 });

    await user.click(screen.getByRole('button', { name: '禁用租户' }));
    const dialog = await screen.findByRole('dialog', { name: '确认禁用租户' });
    await user.click(within(dialog).getByRole('button', { name: '确认禁用' }));

    expect(
      await within(dialog).findByText('状态变更结果未知，请先刷新核对'),
    ).toBeInTheDocument();
    expect(disableCalls).toBe(1);

    const getBefore = callsMatching(
      fetchMock,
      (url, init) => url.pathname === '/api/admin/v1/tenants/tenant-1' && !init.method,
    ).length;
    await user.click(within(dialog).getByRole('button', { name: '刷新详情核对' }));
    await waitFor(() => {
      const after = callsMatching(
        fetchMock,
        (url, init) => url.pathname === '/api/admin/v1/tenants/tenant-1' && !init.method,
      ).length;
      expect(after).toBeGreaterThan(getBefore);
    });
    expect(disableCalls).toBe(1);
  });

  it('confirms enable on a disabled tenant and posts enable', async () => {
    const user = userEvent.setup({ delay: null });
    const disabledTenant: TenantResponse = {
      ...baseTenant,
      status: 'disabled',
      disabled_at: '2026-12-20T05:00:00Z',
    };
    const { fetchMock } = stubDetailServer({ tenant: disabledTenant });
    renderDetail();
    await screen.findByText('核心研发部门', undefined, { timeout: 10_000 });

    await user.click(screen.getByRole('button', { name: '启用租户' }));
    const dialog = await screen.findByRole('dialog', { name: '确认启用租户' });
    await user.click(within(dialog).getByRole('button', { name: '确认启用' }));

    expect(await screen.findByText('租户已启用。')).toBeInTheDocument();
    const enables = callsMatching(
      fetchMock,
      (url, init) =>
        url.pathname.endsWith('/enable') && init.method === 'POST',
    );
    expect(enables).toHaveLength(1);
  });

  it('validates and adds identity bindings with trimmed values and bare response', async () => {
    const user = userEvent.setup({ delay: null });
    const { fetchMock } = stubDetailServer();
    renderDetail();
    await screen.findByText('existing-sub', undefined, { timeout: 10_000 });

    await user.click(screen.getByRole('button', { name: '添加身份绑定' }));
    expect(screen.getByText('请输入签发方（Issuer）。')).toBeInTheDocument();
    expect(screen.getByText('请输入主体（Subject）。')).toBeInTheDocument();
    expect(
      callsMatching(fetchMock, (url, init) => url.pathname.endsWith('/identity-bindings') && init.method === 'POST'),
    ).toHaveLength(0);

    fireEvent.change(screen.getByLabelText('Issuer'), {
      target: { value: '  https://idp.example.com  ' },
    });
    fireEvent.change(screen.getByLabelText('Subject'), {
      target: { value: '  new-sub-1  ' },
    });
    await user.click(screen.getByRole('button', { name: '添加身份绑定' }));

    expect(await screen.findByText('new-sub-1')).toBeInTheDocument();
    expect(screen.getByText('身份绑定已添加')).toBeInTheDocument();
    expect(screen.getByLabelText('Issuer')).toHaveValue('');
    expect(screen.getByLabelText('Subject')).toHaveValue('');
    const posts = callsMatching(
      fetchMock,
      (url, init) => url.pathname.endsWith('/identity-bindings') && init.method === 'POST',
    );
    expect(posts).toHaveLength(1);
    expect(JSON.parse(String(posts[0][1]?.body))).toEqual({
      issuer: 'https://idp.example.com',
      subject: 'new-sub-1',
    });
  });

  it('keeps binding inputs on 409 identity conflict and explains existing users are unchanged', async () => {
    const user = userEvent.setup({ delay: null });
    let postCount = 0;
    stubDetailServer({
      onRequest: (url, init) => {
        if (url.pathname.endsWith('/identity-bindings') && init?.method === 'POST') {
          postCount += 1;
          return jsonResponse(
            {
              error: {
                code: 'identity_binding_conflict',
                message: 'identity already belongs to another tenant',
              },
            },
            409,
          );
        }
        return undefined;
      },
    });
    renderDetail();
    await screen.findByText('existing-sub', undefined, { timeout: 10_000 });

    fireEvent.change(screen.getByLabelText('Issuer'), {
      target: { value: 'https://other-idp.example.com' },
    });
    fireEvent.change(screen.getByLabelText('Subject'), {
      target: { value: 'already-bound-sub' },
    });
    await user.click(screen.getByRole('button', { name: '添加身份绑定' }));

    expect(
      await screen.findByText('添加身份绑定失败，输入已保留'),
    ).toBeInTheDocument();
    expect(
      screen.getByText('identity already belongs to another tenant'),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/系统不会通过绑定修改已存在用户的租户/),
    ).toBeInTheDocument();
    expect(screen.getByText(/目标租户当前已禁用/)).toBeInTheDocument();
    expect(screen.getByLabelText('Issuer')).toHaveValue('https://other-idp.example.com');
    expect(screen.getByLabelText('Subject')).toHaveValue('already-bound-sub');
    expect(postCount).toBe(1);
    expect(screen.queryByText('身份绑定已添加')).toBeNull();
  });

  it('warns on unknown identity binding create outcome and offers list refresh', async () => {
    const user = userEvent.setup({ delay: null });
    let postCount = 0;
    const { fetchMock } = stubDetailServer({
      onRequest: (url, init) => {
        if (url.pathname.endsWith('/identity-bindings') && init?.method === 'POST') {
          postCount += 1;
          return jsonResponse({ error: { code: 'tenant_unavailable', message: '超时' } }, 503);
        }
        return undefined;
      },
    });
    renderDetail();
    await screen.findByText('existing-sub', undefined, { timeout: 10_000 });

    fireEvent.change(screen.getByLabelText('Issuer'), {
      target: { value: 'https://idp.example.com' },
    });
    fireEvent.change(screen.getByLabelText('Subject'), {
      target: { value: 'maybe-created-sub' },
    });
    await user.click(screen.getByRole('button', { name: '添加身份绑定' }));

    expect(
      await screen.findByText('添加绑定结果未知，请先刷新核对'),
    ).toBeInTheDocument();
    expect(postCount).toBe(1);
    expect(screen.getByLabelText('Subject')).toHaveValue('maybe-created-sub');

    const beforeGet = callsMatching(
      fetchMock,
      (url, init) => url.pathname.endsWith('/identity-bindings') && !init.method,
    ).length;
    await user.click(screen.getByRole('button', { name: '刷新绑定列表核对' }));
    await waitFor(() => {
      const afterGet = callsMatching(
        fetchMock,
        (url, init) => url.pathname.endsWith('/identity-bindings') && !init.method,
      ).length;
      expect(afterGet).toBeGreaterThan(beforeGet);
    });
    expect(postCount).toBe(1);
  });

  it('confirms before deleting a binding and handles 204 response', async () => {
    const user = userEvent.setup({ delay: null });
    const { fetchMock } = stubDetailServer();
    renderDetail();
    await screen.findByText('existing-sub', undefined, { timeout: 10_000 });

    await user.click(
      screen.getByRole('button', { name: '删除绑定 existing-sub' }),
    );
    expect(await screen.findByText('确认删除该身份绑定？')).toBeInTheDocument();
    expect(
      callsMatching(fetchMock, (_url, init) => init.method === 'DELETE'),
    ).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: '确认删除' }));
    await waitFor(() =>
      expect(screen.queryByText('existing-sub')).toBeNull(),
    );
    const deletes = callsMatching(
      fetchMock,
      (url, init) =>
        url.pathname.endsWith('/identity-bindings/binding-1') &&
        init.method === 'DELETE',
    );
    expect(deletes).toHaveLength(1);
    expect(screen.getByText('身份绑定已删除（不影响已存在用户）')).toBeInTheDocument();
    expect(screen.getByText('暂无身份绑定')).toBeInTheDocument();
  });

  it('keeps binding visible and shows error when delete is rejected', async () => {
    const user = userEvent.setup({ delay: null });
    stubDetailServer({
      onRequest: (url, init) => {
        if (init?.method === 'DELETE' && url.pathname.includes('/identity-bindings/')) {
          return jsonResponse({ error: { code: 'tenant_not_found', message: '绑定不存在' } }, 404);
        }
        return undefined;
      },
    });
    renderDetail();
    await screen.findByText('existing-sub', undefined, { timeout: 10_000 });

    await user.click(
      screen.getByRole('button', { name: '删除绑定 existing-sub' }),
    );
    await user.click(await screen.findByRole('button', { name: '确认删除' }));

    expect(await screen.findByText('删除身份绑定失败')).toBeInTheDocument();
    expect(screen.getByText('绑定不存在')).toBeInTheDocument();
    expect(screen.getByText('existing-sub')).toBeInTheDocument();
  });
});
