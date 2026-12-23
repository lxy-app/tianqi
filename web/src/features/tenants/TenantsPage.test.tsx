import { configure, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import { formatDateTime } from '../../shared/format';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { SessionContext } from '../auth/session-context';
import type { Role, Session } from '../auth/types';
import { TenantsPage } from './TenantsPage';
import type { TenantListResponse, TenantResponse } from './types';

configure({ asyncUtilTimeout: 20_000 });
vi.setConfig({ testTimeout: 60_000 });

vi.mock('../../shared/api/navigation', () => ({
  redirectToLogin: vi.fn(),
}));

const defaultTenant: TenantResponse = {
  id: 'tenant-default',
  slug: 'default',
  name: '默认租户',
  description: null,
  status: 'active',
  api_keys_enabled: true,
  counts: {
    user_count: 5,
    active_user_count: 4,
    model_count: 8,
    channel_count: 6,
    mcp_service_count: 2,
  },
  created_at: '2026-12-12T01:00:00Z',
  updated_at: '2026-12-13T02:00:00Z',
  disabled_at: null,
};

function sessionWithRoles(roles: Role[]): Session {
  return {
    expires_at: '2026-12-31T00:00:00Z',
    user: {
      id: 'session-user',
      subject: 'session-subject',
      email: 'user@example.com',
      display_name: '当前用户',
      status: 'active',
      roles,
      last_login_at: null,
    },
  };
}

function pageResponse(
  items: TenantResponse[],
  overrides: Partial<TenantListResponse> = {},
): TenantListResponse {
  return {
    items,
    page: 1,
    page_size: 20,
    total: items.length,
    ...overrides,
  };
}

function renderPage(roles: Role[] = ['platform_admin']) {
  return renderWithProviders(
    <SessionContext.Provider value={sessionWithRoles(roles)}>
      <MemoryRouter initialEntries={['/admin/tenants']}>
        <TenantsPage />
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

function lastRequestedUrl(fetchMock: ReturnType<typeof vi.fn>) {
  const call = fetchMock.mock.calls.at(-1);
  return new URL(String(call?.[0]), 'http://localhost');
}

function postsTo(fetchMock: ReturnType<typeof vi.fn>, path: string) {
  return fetchMock.mock.calls.filter(
    ([url, init]) =>
      String(url) === path && (init as RequestInit | undefined)?.method === 'POST',
  );
}

describe('TenantsPage', () => {
  it('renders ForbiddenPage for non platform_admin and sends no requests', () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    renderPage(['auditor', 'viewer']);

    expect(screen.getByText('无权访问')).toBeInTheDocument();
    expect(screen.queryByText('新建租户')).not.toBeInTheDocument();
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('renders tenant list with links, status, counts and formatted dates', async () => {
    vi.stubGlobal(
      'fetch',
      vi
        .fn()
        .mockResolvedValue(
          jsonResponse(pageResponse([defaultTenant], { total: 45 })),
        ),
    );
    renderPage();

    const link = await screen.findByRole('link', { name: '默认租户' });
    expect(link).toHaveAttribute('href', '/admin/tenants/tenant-default');
    expect(screen.getByText('default')).toBeInTheDocument();
    expect(screen.getByText('4 / 5')).toBeInTheDocument();
    expect(screen.getByText('已开启')).toBeInTheDocument();
    expect(screen.getAllByText('正常').length).toBeGreaterThan(0);
    expect(
      screen.getByText(formatDateTime(defaultTenant.created_at)),
    ).toBeInTheDocument();
    expect(
      screen.getByText(formatDateTime(defaultTenant.updated_at)),
    ).toBeInTheDocument();
    expect(screen.getAllByText('共 45 个租户').length).toBeGreaterThan(0);
  });

  it('combines search, status filter and pagination with page reset', async () => {
    const user = userEvent.setup({ delay: null });
    const fetchMock = vi.fn().mockResolvedValue(
      jsonResponse(pageResponse([defaultTenant], { total: 45 })),
    );
    vi.stubGlobal('fetch', fetchMock);
    renderPage();
    await screen.findByRole('link', { name: '默认租户' });

    await user.click(screen.getByRole('button', { name: 'Page 2' }));
    await waitFor(() => {
      expect(lastRequestedUrl(fetchMock).searchParams.get('page')).toBe('2');
    });

    await user.type(
      screen.getByLabelText('搜索租户'),
      '  team-a  {Enter}',
    );
    await waitFor(() => {
      const url = lastRequestedUrl(fetchMock);
      expect(url.searchParams.get('query')).toBe('team-a');
      expect(url.searchParams.get('page')).toBe('1');
    });

    await user.click(screen.getByLabelText('按状态筛选'));
    await user.click(await screen.findByText('已禁用'));
    await waitFor(() => {
      const url = lastRequestedUrl(fetchMock);
      expect(url.pathname).toBe('/api/admin/v1/tenants');
      expect(url.searchParams.get('query')).toBe('team-a');
      expect(url.searchParams.get('status')).toBe('disabled');
      expect(url.searchParams.get('page')).toBe('1');
      expect(url.searchParams.get('page_size')).toBe('20');
    });
  });

  it('shows ApiErrorState on list failure and retries on demand', async () => {
    const user = userEvent.setup({ delay: null });
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(
        jsonResponse(
          { error: { code: 'tenant_unavailable', message: '数据库暂不可用' } },
          503,
        ),
      )
      .mockResolvedValueOnce(jsonResponse(pageResponse([defaultTenant])));
    vi.stubGlobal('fetch', fetchMock);
    renderPage();

    expect(await screen.findByText('无法加载租户列表')).toBeInTheDocument();
    expect(screen.getByText('数据库暂不可用')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /重\s*试/ }));
    expect(
      await screen.findByRole('link', { name: '默认租户' }),
    ).toBeInTheDocument();
  });

  it('validates create form before sending and creates with trimmed payload', async () => {
    const user = userEvent.setup({ delay: null });
    const createdTenant: TenantResponse = {
      ...defaultTenant,
      id: 'tenant-new',
      slug: 'team-b',
      name: '研发二组',
      description: '新团队',
      api_keys_enabled: false,
    };
    let serverItems: TenantResponse[] = [];
    const fetchMock = vi.fn(
      async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = new URL(String(input), 'http://localhost');
        if (url.pathname === '/api/admin/v1/tenants' && init?.method === 'POST') {
          const body = JSON.parse(String(init.body)) as {
            slug: string;
            name: string;
            description?: string;
          };
          serverItems = [createdTenant];
          return jsonResponse(
            {
              tenant: {
                ...createdTenant,
                slug: body.slug,
                name: body.name,
                description: body.description ?? null,
              },
            },
            200,
          );
        }
        return jsonResponse(pageResponse(serverItems));
      },
    );
    vi.stubGlobal('fetch', fetchMock);
    renderPage();
    await screen.findByText('暂无租户');

    await user.click(screen.getByRole('button', { name: '新建租户' }));
    const dialog = await screen.findByRole('dialog', undefined, { timeout: 10_000 });
    expect(within(dialog).getByText('新建租户')).toBeInTheDocument();

    await user.click(
      within(dialog).getByRole('button', { name: '创建租户' }),
    );
    expect(within(dialog).getByText('请输入 Slug。')).toBeInTheDocument();
    expect(within(dialog).getByText('请输入租户名称。')).toBeInTheDocument();
    expect(postsTo(fetchMock, '/api/admin/v1/tenants')).toHaveLength(0);

    fireEvent.change(within(dialog).getByLabelText('Slug'), {
      target: { value: 'Bad_Slug' },
    });
    fireEvent.change(within(dialog).getByLabelText('租户名称'), {
      target: { value: '研发二组' },
    });
    await user.click(
      within(dialog).getByRole('button', { name: '创建租户' }),
    );
    expect(
      within(dialog).getByText(/Slug 须以小写字母开头/),
    ).toBeInTheDocument();
    expect(postsTo(fetchMock, '/api/admin/v1/tenants')).toHaveLength(0);

    fireEvent.change(within(dialog).getByLabelText('Slug'), {
      target: { value: ' team-b ' },
    });
    fireEvent.change(within(dialog).getByLabelText('租户名称'), {
      target: { value: '  研发二组  ' },
    });
    fireEvent.change(within(dialog).getByLabelText('租户描述'), {
      target: { value: '  新团队  ' },
    });

    await user.click(
      within(dialog).getByRole('button', { name: '创建租户' }),
    );

    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    const postCalls = postsTo(fetchMock, '/api/admin/v1/tenants');
    expect(postCalls).toHaveLength(1);
    expect(JSON.parse(String(postCalls[0][1]?.body))).toEqual({
      slug: 'team-b',
      name: '研发二组',
      description: '新团队',
    });
    expect(
      await screen.findByText('租户「研发二组」已由后端确认创建。'),
    ).toBeInTheDocument();
    expect(
      await screen.findByRole('link', { name: '研发二组' }),
    ).toHaveAttribute('href', '/admin/tenants/tenant-new');
  });

  it('keeps modal and inputs on 409 conflict without auto-retry', async () => {
    const user = userEvent.setup({ delay: null });
    const fetchMock = vi.fn(
      async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = new URL(String(input), 'http://localhost');
        if (url.pathname === '/api/admin/v1/tenants' && init?.method === 'POST') {
          return jsonResponse(
            {
              error: {
                code: 'tenant_slug_conflict',
                message: 'slug default 已存在',
              },
            },
            409,
          );
        }
        return jsonResponse(pageResponse([defaultTenant]));
      },
    );
    vi.stubGlobal('fetch', fetchMock);
    renderPage();
    await screen.findByRole('link', { name: '默认租户' });

    await user.click(screen.getByRole('button', { name: '新建租户' }));
    const dialog = await screen.findByRole('dialog', undefined, { timeout: 10_000 });
    expect(within(dialog).getByText('新建租户')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Slug'), {
      target: { value: 'default' },
    });
    fireEvent.change(within(dialog).getByLabelText('租户名称'), {
      target: { value: '另一个默认' },
    });
    fireEvent.change(within(dialog).getByLabelText('租户描述'), {
      target: { value: '保留这段描述' },
    });

    await user.click(
      within(dialog).getByRole('button', { name: '创建租户' }),
    );

    expect(
      await within(dialog).findByText('创建租户失败，输入已保留'),
    ).toBeInTheDocument();
    expect(within(dialog).getByText('slug default 已存在')).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Slug')).toHaveValue('default');
    expect(within(dialog).getByLabelText('租户名称')).toHaveValue('另一个默认');
    expect(within(dialog).getByLabelText('租户描述')).toHaveValue('保留这段描述');
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(postsTo(fetchMock, '/api/admin/v1/tenants')).toHaveLength(1);
  });

  it('warns on unknown create outcome, keeps inputs and prompts refresh to verify', async () => {
    const user = userEvent.setup({ delay: null });
    const fetchMock = vi.fn(
      async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = new URL(String(input), 'http://localhost');
        if (url.pathname === '/api/admin/v1/tenants' && init?.method === 'POST') {
          throw new TypeError('Failed to fetch');
        }
        return jsonResponse(pageResponse([defaultTenant], { total: 1 }));
      },
    );
    vi.stubGlobal('fetch', fetchMock);
    renderPage();
    await screen.findByRole('link', { name: '默认租户' });
    const initialGetCount = fetchMock.mock.calls.length;

    await user.click(screen.getByRole('button', { name: '新建租户' }));
    const dialog = await screen.findByRole('dialog', undefined, { timeout: 10_000 });
    expect(within(dialog).getByText('新建租户')).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Slug'), {
      target: { value: 'team-c' },
    });
    fireEvent.change(within(dialog).getByLabelText('租户名称'), {
      target: { value: '研发三组' },
    });
    await user.click(
      within(dialog).getByRole('button', { name: '创建租户' }),
    );

    expect(
      await within(dialog).findByText('创建结果未知，请先刷新核对'),
    ).toBeInTheDocument();
    expect(within(dialog).getByText(/不会自动重试/)).toBeInTheDocument();
    expect(within(dialog).getByLabelText('Slug')).toHaveValue('team-c');
    expect(within(dialog).getByLabelText('租户名称')).toHaveValue('研发三组');
    expect(postsTo(fetchMock, '/api/admin/v1/tenants')).toHaveLength(1);

    await user.click(within(dialog).getByRole('button', { name: '刷新核对' }));
    await waitFor(() => {
      expect(fetchMock.mock.calls.length).toBeGreaterThan(initialGetCount + 1);
    });
    expect(
      within(dialog).getByText(/已请求刷新最新数据/),
    ).toBeInTheDocument();
    expect(postsTo(fetchMock, '/api/admin/v1/tenants')).toHaveLength(1);
  });
});
