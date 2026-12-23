import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import type { AssetSummary } from '../assets/types';
import { SessionContext } from '../auth/session-context';
import type { Role, Session } from '../auth/types';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { AccessGovernancePage } from './AccessGovernancePage';
import { apiKeyPolicyRule } from './policy';
import {
  groupsQueryKeyFor,
  routeCoverageQueryKeyFor,
  scopedTenantApiKeyPolicyQueryKey,
} from './queries';
import type { Group, RouteScopeSummary } from './types';

const enabledModel: AssetSummary = {
  id: 'model-enabled',
  kind: 'model',
  name: 'model-enabled',
  tenant: 'default',
  status: 'enabled',
  created_at: '2026-12-12T00:00:00Z',
  updated_at: '2026-12-12T00:00:00Z',
};

const disabledModel: AssetSummary = {
  ...enabledModel,
  id: 'model-disabled',
  name: 'model-disabled',
  status: 'disabled',
  disabled_at: '2026-12-13T00:00:00Z',
};

const thirdModel: AssetSummary = {
  ...enabledModel,
  id: 'model-third',
  name: 'model-third',
};

const financeGroup: Group = {
  id: 'group-finance',
  name: '财务组',
  source: 'idp',
  member_count: 0,
  model_ids: ['model-disabled'],
  created_at: '2026-12-12T00:00:00Z',
  updated_at: '2026-12-12T00:00:00Z',
};

function makeRoute(
  id: string,
  overrides: Partial<RouteScopeSummary> = {},
): RouteScopeSummary {
  return {
    id,
    kind: 'route',
    name: id,
    tenant: 'default',
    status: 'enabled',
    model_id: null,
    group_id: null,
    route_priority: null,
    created_at: '2026-12-22T00:00:00Z',
    updated_at: '2026-12-22T00:00:00Z',
    ...overrides,
  };
}

async function groupCoverage(groupName: string) {
  return screen.findByLabelText(`${groupName} 路由覆盖`);
}

function sessionWithRoles(roles: Role[]): Session {
  return {
    user: {
      id: 'current-admin',
      subject: 'current-admin',
      email: 'admin@example.com',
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

function stubGovernanceFetch(
  handler?: FetchHandler,
  options?: {
    groups?: Group[];
    tenantEnabled?: boolean;
    routes?: RouteScopeSummary[];
    routesTotal?: number;
  },
) {
  const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    const custom = await handler?.(path, init);
    if (custom) return custom;
    const url = new URL(path, 'http://localhost');
    if (url.pathname === '/api/admin/v1/tenant/api-key-policy') {
      return jsonResponse({ enabled: options?.tenantEnabled ?? true });
    }
    if (url.pathname === '/api/admin/v1/groups') {
      return jsonResponse({ items: options?.groups ?? [financeGroup] });
    }
    if (url.pathname === '/api/admin/v1/models') {
      return jsonResponse({
        items: [enabledModel, disabledModel, thirdModel],
        page: 1,
        page_size: 100,
        total: 3,
      });
    }
    if (url.pathname === '/api/admin/v1/routes') {
      const items = options?.routes ?? [];
      return jsonResponse({
        items,
        page: 1,
        page_size: 100,
        total: options?.routesTotal ?? items.length,
      });
    }
    if (url.pathname === '/api/admin/v1/tenants') {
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
    throw new Error(`Unexpected request: ${init?.method ?? 'GET'} ${path}`);
  });
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

function renderPage(
  roles: Role[] = ['platform_admin'],
  initialEntry = '/admin/access',
) {
  return renderWithProviders(
    <SessionContext.Provider value={sessionWithRoles(roles)}>
      <MemoryRouter initialEntries={[initialEntry]}>
        <AccessGovernancePage />
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

describe('AccessGovernancePage', () => {
  it('explains OR semantics and confirms before disabling the tenant policy', async () => {
    const user = userEvent.setup();
    const fetchMock = stubGovernanceFetch((path, init) => {
      if (
        path === '/api/admin/v1/tenant/api-key-policy' &&
        init?.method === 'PUT'
      ) {
        return jsonResponse({ enabled: false });
      }
      return undefined;
    });
    renderPage();

    expect(await screen.findByText(apiKeyPolicyRule)).toBeInTheDocument();
    const policySwitch = await screen.findByRole('switch', {
      name: '租户 API Key 策略',
    });
    expect(policySwitch).toBeChecked();
    await user.click(policySwitch);

    expect(
      await screen.findByText('确认关闭租户访问密钥策略'),
    ).toBeInTheDocument();
    expect(
      fetchMock.mock.calls.filter(([, init]) => init?.method === 'PUT'),
    ).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: '确认关闭' }));

    expect(
      await screen.findByText('租户策略已由后端确认更新'),
    ).toBeInTheDocument();
    const put = fetchMock.mock.calls.find(([, init]) => init?.method === 'PUT');
    expect(put?.[0]).toBe('/api/admin/v1/tenant/api-key-policy');
    expect(JSON.parse(String(put?.[1]?.body))).toEqual({ enabled: false });
    expect(
      screen.getByRole('switch', { name: '租户 API Key 策略' }),
    ).not.toBeChecked();
  });

  it('includes disabled models and preserves the complete draft across save failure', async () => {
    const user = userEvent.setup();
    let saveAttempts = 0;
    const fetchMock = stubGovernanceFetch((path, init) => {
      if (
        path === '/api/admin/v1/groups/group-finance/model-grants' &&
        init?.method === 'PUT'
      ) {
        saveAttempts += 1;
        if (saveAttempts === 1) {
          return jsonResponse(
            { error: { code: 'unavailable', message: 'store unavailable' } },
            503,
          );
        }
        return jsonResponse({
          ...financeGroup,
          model_ids: ['model-disabled', 'model-enabled'],
        });
      }
      return undefined;
    });
    renderPage();

    expect(
      (await screen.findAllByText(/model-disabled（已禁用）/)).length,
    ).toBeGreaterThan(0);
    const modelRequest = fetchMock.mock.calls.find(([path]) =>
      String(path).startsWith('/api/admin/v1/models?'),
    );
    expect(
      new URL(
        String(modelRequest?.[0]),
        'http://localhost',
      ).searchParams.has('status'),
    ).toBe(false);

    const editor = await screen.findByLabelText('编辑 财务组 模型授权');
    await user.click(editor);
    await user.click(
      await screen.findByText('model-enabled', {
        selector: '.ant-select-item-option-content',
      }),
    );
    await user.click(screen.getByRole('button', { name: '保存 财务组 授权' }));

    expect(
      await screen.findByText('财务组 授权保存失败，草稿已保留'),
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '保存 财务组 授权' }));
    expect(
      await screen.findByText('财务组 授权已由后端确认更新'),
    ).toBeInTheDocument();

    const saves = fetchMock.mock.calls.filter(
      ([path, init]) =>
        path === '/api/admin/v1/groups/group-finance/model-grants' &&
        init?.method === 'PUT',
    );
    expect(saves).toHaveLength(2);
    for (const [, init] of saves) {
      expect(JSON.parse(String(init?.body))).toEqual({
        model_ids: ['model-disabled', 'model-enabled'],
      });
    }
  }, 15000);

  it('shows an explicit empty-group state and hides writes from non-admins', async () => {
    const fetchMock = stubGovernanceFetch(undefined, { groups: [] });
    renderPage(['auditor']);

    expect(
      await screen.findByText('当前角色不能查看用户组模型授权'),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('switch', { name: '租户 API Key 策略' }),
    ).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /保存.*授权/ })).toBeNull();
    expect(
      fetchMock.mock.calls.some(([path]) =>
        String(path).startsWith('/api/admin/v1/groups'),
      ),
    ).toBe(false);
    expect(
      fetchMock.mock.calls.some(([path]) =>
        String(path).startsWith('/api/admin/v1/models'),
      ),
    ).toBe(false);
    expect(
      fetchMock.mock.calls.some(([path]) =>
        String(path).startsWith('/api/admin/v1/routes'),
      ),
    ).toBe(false);
  });

  it('does not request routes, groups, or models for any non-platform_admin role', async () => {
    for (const role of ['auditor', 'viewer'] as const) {
      const fetchMock = stubGovernanceFetch(undefined, { groups: [] });
      const view = renderPage([role]);

      expect(
        await screen.findByText('当前角色不能查看用户组模型授权'),
      ).toBeInTheDocument();
      await waitFor(() => {
        expect(
          fetchMock.mock.calls.some(([path]) =>
            String(path).startsWith('/api/admin/v1/tenant/api-key-policy'),
          ),
        ).toBe(true);
      });
      expect(
        fetchMock.mock.calls.filter(([path]) => {
          const pathname = new URL(String(path), 'http://localhost').pathname;
          return (
            pathname.startsWith('/api/admin/v1/routes') ||
            pathname.startsWith('/api/admin/v1/groups') ||
            pathname.startsWith('/api/admin/v1/models')
          );
        }),
      ).toHaveLength(0);

      view.unmount();
      vi.unstubAllGlobals();
    }
  });

  it('keeps unknown existing grant IDs visible instead of dropping them', async () => {
    stubGovernanceFetch(undefined, {
      groups: [{ ...financeGroup, model_ids: ['removed-model'] }],
    });
    renderPage();

    expect(
      (await screen.findAllByText(/removed-model（目录中不存在）/)).length,
    ).toBeGreaterThan(0);
    expect(
      await screen.findByText('存在目录外的历史模型授权'),
    ).toBeInTheDocument();
    expect(screen.getByText(/显式移除这些历史授权后再保存/)).toBeInTheDocument();
    await waitFor(() => {
      expect(
        screen.getByLabelText('编辑 财务组 模型授权'),
      ).toBeInTheDocument();
    });
  });

  it('shows group-specific routes with priority, default routes, and uncovered grants per group', async () => {
    const finance: Group = {
      ...financeGroup,
      model_ids: ['model-enabled', 'model-disabled', 'model-third'],
    };
    const ops: Group = {
      ...financeGroup,
      id: 'group-ops',
      name: '运维组',
      model_ids: ['model-enabled'],
    };
    const fetchMock = stubGovernanceFetch(undefined, {
      groups: [finance, ops],
      routes: [
        makeRoute('r-finance-specific', {
          name: 'finance-dedicated',
          model_id: 'model-enabled',
          group_id: 'group-finance',
          route_group_name: '财务组',
          route_priority: 10,
        }),
        makeRoute('r-default-enabled', {
          name: 'default-enabled',
          model_id: 'model-enabled',
          group_id: null,
        }),
        makeRoute('r-default-disabled', {
          name: 'default-disabled',
          model_id: 'model-disabled',
          group_id: null,
        }),
        makeRoute('r-ops-other-model', {
          name: 'ops-only-other-model',
          model_id: 'model-disabled',
          group_id: 'group-ops',
          route_priority: 3,
        }),
      ],
    });
    renderPage();

    const financeCoverage = await groupCoverage('财务组');
    await within(financeCoverage).findByText('组专属 Route');
    expect(
      within(financeCoverage).getByText(
        /model-enabled → finance-dedicated（优先级 10）/,
      ),
    ).toBeInTheDocument();
    expect(
      within(financeCoverage).queryByText(/default-enabled/),
    ).not.toBeInTheDocument();
    expect(
      within(financeCoverage).getByText('使用默认 Route'),
    ).toBeInTheDocument();
    expect(
      within(financeCoverage).getByText(/model-disabled（已禁用）（default-disabled）/),
    ).toBeInTheDocument();
    expect(
      within(financeCoverage).getByText('已授权但未覆盖'),
    ).toBeInTheDocument();
    expect(
      within(financeCoverage).getByText('model-third'),
    ).toBeInTheDocument();
    expect(
      within(financeCoverage).queryByText('已配置 Route 但缺少模型授权'),
    ).not.toBeInTheDocument();

    const opsCoverage = await groupCoverage('运维组');
    await within(opsCoverage).findByText('使用默认 Route');
    expect(
      within(opsCoverage).getByText(/model-enabled（default-enabled）/),
    ).toBeInTheDocument();
    expect(
      within(opsCoverage).queryByText('组专属 Route'),
    ).not.toBeInTheDocument();
    expect(
      within(opsCoverage).getByText('已配置 Route 但缺少模型授权'),
    ).toBeInTheDocument();
    expect(
      within(opsCoverage).getByText(/ops-only-other-model/),
    ).toBeInTheDocument();

    const routeRequests = fetchMock.mock.calls.filter(([path]) =>
      String(path).startsWith('/api/admin/v1/routes'),
    );
    expect(routeRequests).toHaveLength(1);
    expect(
      routeRequests.every(
        ([, init]) => init?.method === undefined || init.method === 'GET',
      ),
    ).toBe(true);
    const routeUrl = new URL(
      String(routeRequests[0]?.[0]),
      'http://localhost',
    );
    expect(routeUrl.searchParams.get('page')).toBe('1');
    expect(routeUrl.searchParams.get('page_size')).toBe('100');
  });

  it('warns about group routes lacking grants and updates coverage consistently after saving grants', async () => {
    const user = userEvent.setup();
    stubGovernanceFetch(
      (path, init) => {
        if (
          path === '/api/admin/v1/groups/group-finance/model-grants' &&
          init?.method === 'PUT'
        ) {
          return jsonResponse({
            ...financeGroup,
            model_ids: ['model-disabled', 'model-enabled'],
          });
        }
        return undefined;
      },
      {
        routes: [
          makeRoute('r-ungranted', {
            name: 'finance-extra-route',
            model_id: 'model-enabled',
            group_id: 'group-finance',
            route_priority: 5,
          }),
          makeRoute('r-default-disabled', {
            name: 'default-disabled',
            model_id: 'model-disabled',
            group_id: null,
          }),
        ],
      },
    );
    renderPage();

    const coverage = await groupCoverage('财务组');
    expect(
      await within(coverage).findByText('已配置 Route 但缺少模型授权'),
    ).toBeInTheDocument();
    expect(
      within(coverage).getByText(/有 Route 无授权/),
    ).toBeInTheDocument();
    expect(
      within(coverage).getByText(/finance-extra-route（模型：model-enabled，优先级 5）/),
    ).toBeInTheDocument();
    expect(
      within(coverage).getByText('使用默认 Route'),
    ).toBeInTheDocument();
    expect(
      within(coverage).queryByText('组专属 Route'),
    ).not.toBeInTheDocument();

    // Unsaved draft changes must not mix with the saved grant baseline.
    const editor = await screen.findByLabelText('编辑 财务组 模型授权');
    await user.click(editor);
    await user.click(
      await screen.findByText('model-enabled', {
        selector: '.ant-select-item-option-content',
      }),
    );
    expect(
      within(coverage).getByText('已配置 Route 但缺少模型授权'),
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '保存 财务组 授权' }));

    expect(
      await screen.findByText('财务组 授权已由后端确认更新'),
    ).toBeInTheDocument();
    expect(
      await within(coverage).findByText('组专属 Route'),
    ).toBeInTheDocument();
    expect(
      within(coverage).getByText(/model-enabled → finance-extra-route（优先级 5）/),
    ).toBeInTheDocument();
    expect(
      within(coverage).queryByText('已配置 Route 但缺少模型授权'),
    ).not.toBeInTheDocument();
    expect(
      within(coverage).getByText('使用默认 Route'),
    ).toBeInTheDocument();
  }, 15000);

  it('keeps authorization editing and saving working when route query fails and supports retry', async () => {
    const user = userEvent.setup();
    let routeFails = true;
    const fetchMock = stubGovernanceFetch((path, init) => {
      const url = new URL(path, 'http://localhost');
      if (url.pathname === '/api/admin/v1/routes') {
        if (routeFails) {
          return jsonResponse(
            { error: { code: 'unavailable', message: 'route store down' } },
            503,
          );
        }
        return jsonResponse({
          items: [
            makeRoute('r-recovered-default', {
              name: 'recovered-default',
              model_id: 'model-disabled',
              group_id: null,
            }),
          ],
          page: 1,
          page_size: 100,
          total: 1,
        });
      }
      if (
        url.pathname === '/api/admin/v1/groups/group-finance/model-grants' &&
        init?.method === 'PUT'
      ) {
        return jsonResponse({
          ...financeGroup,
          model_ids: ['model-disabled', 'model-enabled'],
        });
      }
      return undefined;
    });
    renderPage();

    const coverage = await groupCoverage('财务组');
    expect(
      await within(coverage).findByText('路由覆盖加载失败'),
    ).toBeInTheDocument();
    expect(
      within(coverage).getByText('route store down'),
    ).toBeInTheDocument();
    expect(
      within(coverage).queryByText('已授权但未覆盖'),
    ).not.toBeInTheDocument();

    // Grant editing and saving still work while route coverage is failing.
    const editor = await screen.findByLabelText('编辑 财务组 模型授权');
    await user.click(editor);
    await user.click(
      await screen.findByText('model-enabled', {
        selector: '.ant-select-item-option-content',
      }),
    );
    await user.click(screen.getByRole('button', { name: '保存 财务组 授权' }));
    expect(
      await screen.findByText('财务组 授权已由后端确认更新'),
    ).toBeInTheDocument();
    expect(
      within(coverage).getByText('路由覆盖加载失败'),
    ).toBeInTheDocument();

    routeFails = false;
    await user.click(
      within(coverage).getByRole('button', { name: '重试路由覆盖' }),
    );
    expect(
      await within(coverage).findByText('使用默认 Route'),
    ).toBeInTheDocument();
    expect(
      within(coverage).queryByText('路由覆盖加载失败'),
    ).not.toBeInTheDocument();
    expect(
      fetchMock.mock.calls.filter(
        ([path]) =>
          new URL(String(path), 'http://localhost').pathname ===
          '/api/admin/v1/routes',
      ),
    ).toHaveLength(2);
  }, 15000);

  it('handles route loading independently of grant editors and renders explicit empty states', async () => {
    let resolveRoutes: ((value: Response) => void) | undefined;
    const routesPending = new Promise<Response>((resolve) => {
      resolveRoutes = resolve;
    });
    stubGovernanceFetch(
      (path) => {
        const url = new URL(path, 'http://localhost');
        if (url.pathname === '/api/admin/v1/routes') {
          return routesPending;
        }
        return undefined;
      },
      {
        groups: [
          { ...financeGroup, id: 'g-empty', name: '空授权组', model_ids: [] },
          {
            ...financeGroup,
            id: 'g-grant',
            name: '仅授权组',
            model_ids: ['model-enabled'],
          },
        ],
      },
    );
    renderPage();

    expect(await screen.findAllByText('路由覆盖加载中…')).toHaveLength(2);
    // Grant editors render and stay interactive while routes are still loading.
    expect(
      await screen.findByLabelText('编辑 空授权组 模型授权'),
    ).toBeInTheDocument();
    expect(
      screen.getByLabelText('编辑 仅授权组 模型授权'),
    ).toBeInTheDocument();

    resolveRoutes?.(
      jsonResponse({ items: [], page: 1, page_size: 100, total: 0 }),
    );

    const emptyCoverage = await groupCoverage('空授权组');
    expect(
      await within(emptyCoverage).findByText(
        '暂无模型授权，也未配置该组专属路由',
      ),
    ).toBeInTheDocument();
    expect(
      screen.queryByText('路由覆盖加载中…'),
    ).not.toBeInTheDocument();

    const grantCoverage = await groupCoverage('仅授权组');
    expect(
      within(grantCoverage).getByText('已授权但未覆盖'),
    ).toBeInTheDocument();
    expect(
      within(grantCoverage).getByText('model-enabled'),
    ).toBeInTheDocument();
  });

  it('explicitly flags incomplete pagination instead of falsely reporting complete coverage', async () => {
    const finance: Group = {
      ...financeGroup,
      model_ids: ['model-enabled', 'model-third'],
    };
    stubGovernanceFetch(undefined, {
      groups: [finance],
      routes: [
        makeRoute('r-loaded-default', {
          name: 'loaded-default',
          model_id: 'model-enabled',
          group_id: null,
        }),
      ],
      routesTotal: 101,
    });
    renderPage();

    const coverage = await groupCoverage('财务组');
    expect(
      await within(coverage).findByText('路由结果不完整，覆盖结论仅供参考'),
    ).toBeInTheDocument();
    expect(within(coverage).getByText(/共 101 条 Route/)).toBeInTheDocument();
    expect(
      within(coverage).getByText(/仅加载第 1 页 1 条/),
    ).toBeInTheDocument();
    expect(
      within(coverage).getByText('覆盖待确认'),
    ).toBeInTheDocument();
    expect(
      within(coverage).getByText('model-enabled、model-third'),
    ).toBeInTheDocument();
    expect(
      within(coverage).queryByText('使用默认 Route'),
    ).not.toBeInTheDocument();
    expect(
      within(coverage).queryByText('已授权但未覆盖'),
    ).not.toBeInTheDocument();
  });

  it('scopes groups/models/routes, group creation and tenant policy to URL tenant_id', async () => {
    const tenantId = 'tenant-b-uuid';
    const createdGroup: Group = {
      ...financeGroup,
      id: 'group-new-b',
      name: '新租户组',
      model_ids: [],
    };
    let policyEnabled = false;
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
                id: tenantId,
                slug: 'tenant-b',
                name: '租户B',
                status: 'active',
              },
            ],
            page: 1,
            page_size: 100,
            total: 2,
          });
        }
        if (
          url.pathname === `/api/admin/v1/tenants/${tenantId}/api-key-policy`
        ) {
          if (method === 'PUT') {
            const body = JSON.parse(String(init?.body)) as {
              enabled: boolean;
            };
            policyEnabled = body.enabled;
          }
          return jsonResponse({ enabled: policyEnabled });
        }
        if (url.pathname === '/api/admin/v1/groups' && method === 'POST') {
          return jsonResponse(createdGroup);
        }
        if (url.pathname === '/api/admin/v1/groups' && method === 'GET') {
          return jsonResponse({ items: [financeGroup] });
        }
        if (url.pathname === '/api/admin/v1/models') {
          return jsonResponse({
            items: [enabledModel],
            page: 1,
            page_size: 100,
            total: 1,
          });
        }
        if (url.pathname === '/api/admin/v1/routes') {
          return jsonResponse({
            items: [],
            page: 1,
            page_size: 100,
            total: 0,
          });
        }
        throw new Error(`Unexpected request: ${method} ${url}`);
      },
    );
    vi.stubGlobal('fetch', fetchMock);
    renderPage(['platform_admin'], `/admin/access?tenant_id=${tenantId}`);

    expect(await screen.findByLabelText('租户 API Key 策略')).toBeInTheDocument();
    await groupCoverage('财务组');

    const urls = fetchMock.mock.calls.map(
      (call) => new URL(String(call[0]), 'http://localhost'),
    );
    for (const path of [
      '/api/admin/v1/groups',
      '/api/admin/v1/models',
      '/api/admin/v1/routes',
    ]) {
      const matching = urls.filter((url) => url.pathname === path);
      expect(matching.length).toBeGreaterThan(0);
      expect(
        matching.every(
          (url) => url.searchParams.get('tenant_id') === tenantId,
        ),
      ).toBe(true);
    }
    expect(
      urls.some(
        (url) => url.pathname === '/api/admin/v1/tenant/api-key-policy',
      ),
    ).toBe(false);

    fireEvent.click(screen.getByLabelText('租户 API Key 策略'));
    await screen.findByText('租户策略已由后端确认更新');
    const policyPut = fetchMock.mock.calls.find(
      ([, init]) => init?.method === 'PUT',
    );
    expect(String(policyPut?.[0])).toBe(
      `/api/admin/v1/tenants/${tenantId}/api-key-policy`,
    );

    fireEvent.change(screen.getByLabelText('新建用户组名称'), {
      target: { value: '新租户组' },
    });
    fireEvent.click(screen.getByRole('button', { name: '创建用户组' }));
    await screen.findByText('用户组「新租户组」已创建');
    const groupPost = fetchMock.mock.calls.find(
      ([, init]) => init?.method === 'POST',
    );
    expect(String(groupPost?.[0])).toBe('/api/admin/v1/groups');
    expect(JSON.parse(String(groupPost?.[1]?.body))).toEqual({
      name: '新租户组',
      tenant_id: tenantId,
    });
  });
});

describe('governance query keys include tenant_id', () => {
  it('separates default and per-tenant caches', () => {
    expect(groupsQueryKeyFor()).not.toEqual(groupsQueryKeyFor('tenant-a'));
    expect(groupsQueryKeyFor('tenant-a')).not.toEqual(
      groupsQueryKeyFor('tenant-b'),
    );
    expect(routeCoverageQueryKeyFor()).not.toEqual(
      routeCoverageQueryKeyFor('tenant-a'),
    );
    expect(scopedTenantApiKeyPolicyQueryKey('tenant-a')).not.toEqual(
      scopedTenantApiKeyPolicyQueryKey('tenant-b'),
    );
  });
});
