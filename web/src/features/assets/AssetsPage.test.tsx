import { act, fireEvent, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { SessionContext } from '../auth/session-context';
import type { Role } from '../auth/types';
import { AssetsPage } from './AssetsPage';
import type {
  AssetKind,
  AssetListResponse,
  AssetMutationResponse,
  AssetSnapshot,
  AssetSummary,
} from './types';

interface MockAssetFormModalProps {
  kind: AssetKind;
  open: true;
  mode: 'create';
  tenantId?: string;
  onClose: () => void;
  onSuccess: (response: AssetMutationResponse) => void | Promise<void>;
}

const formModalMock = vi.hoisted(() => ({
  props: null as MockAssetFormModalProps | null,
}));

vi.mock('./AssetFormModal', () => ({
  AssetFormModal: (props: MockAssetFormModalProps) => {
    formModalMock.props = props;
    return (
      <div role="dialog" aria-label="模拟资产表单">
        {props.mode}:{props.kind}:{String(props.open)}
      </div>
    );
  },
}));

const model: AssetSummary = {
  id: '11111111-1111-4111-8111-111111111111',
  kind: 'model',
  name: 'support-chat',
  tenant: 'default',
  disabled_at: null,
  status: 'enabled',
  created_at: '2026-12-12T01:00:00Z',
  updated_at: '2026-12-12T02:00:00Z',
};

const providerSummary: AssetSummary = {
  id: '33333333-3333-4333-8333-333333333333',
  kind: 'provider',
  name: 'provider-a',
  tenant: 'default',
  display_name: 'Provider Display',
  disabled_at: null,
  status: 'enabled',
  created_at: '2026-12-12T01:00:00Z',
  updated_at: '2026-12-12T02:00:00Z',
};

const channelSummary: AssetSummary = {
  id: '44444444-4444-4444-8444-444444444444',
  kind: 'channel',
  name: 'channel-a',
  tenant: 'default',
  display_name: 'team-a',
  disabled_at: null,
  status: 'enabled',
  created_at: '2026-12-12T01:00:00Z',
  updated_at: '2026-12-12T02:00:00Z',
};

const readySnapshot: AssetSnapshot = {
  health: 'ready',
  revision: 8,
  refreshed_at: '2026-12-12T02:00:00Z',
  max_staleness_seconds: 120,
  last_failure: null,
};

function listResponse(
  items: AssetSummary[] = [model],
  overrides: Partial<AssetListResponse> = {},
): AssetListResponse {
  return {
    items,
    page: 1,
    page_size: 20,
    total: items.length,
    ...overrides,
  };
}

interface AssetApiHandlers {
  models?: (url: URL) => Response;
  providers?: (url: URL) => Response;
  channels?: (url: URL) => Response;
  routes?: (url: URL) => Response;
  groups?: (url: URL) => Response;
  snapshot?: () => Response;
}

function stubAssetApi(handlers: AssetApiHandlers = {}) {
  const {
    models = (url) =>
      jsonResponse(
        listResponse([model], {
          page: Number(url.searchParams.get('page') ?? 1),
          total: 45,
        }),
      ),
    providers = () => jsonResponse(listResponse([])),
    channels = () => jsonResponse(listResponse([])),
    routes = () => jsonResponse(listResponse([])),
    groups = () => jsonResponse({ items: [] }),
    snapshot = () => jsonResponse(readySnapshot),
  } = handlers;
  const fetchMock = vi.fn((input: RequestInfo | URL) => {
    const url = new URL(String(input), 'http://localhost');
    if (url.pathname === '/api/admin/v1/asset-snapshot') {
      return Promise.resolve(snapshot());
    }
    if (url.pathname === '/api/admin/v1/models') {
      return Promise.resolve(models(url));
    }
    if (url.pathname === '/api/admin/v1/providers') {
      return Promise.resolve(providers(url));
    }
    if (url.pathname === '/api/admin/v1/channels') {
      return Promise.resolve(channels(url));
    }
    if (url.pathname === '/api/admin/v1/routes') {
      return Promise.resolve(routes(url));
    }
    if (url.pathname === '/api/admin/v1/groups') {
      return Promise.resolve(groups(url));
    }
    if (url.pathname === '/api/admin/v1/tenants') {
      return Promise.resolve(
        jsonResponse({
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
        }),
      );
    }
    return Promise.resolve(
      jsonResponse(
        { error: { code: 'not_found', message: 'Unexpected test request.' } },
        404,
      ),
    );
  });
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

function renderPage(roles: Role[] = ['viewer'], initialEntry = '/admin/assets') {
  return renderWithProviders(
    <SessionContext.Provider
      value={{
        user: {
          id: 'user-1',
          subject: 'subject-1',
          email: 'user@example.com',
          display_name: 'Test User',
          status: 'active',
          roles,
          last_login_at: '2026-12-12T01:00:00Z',
        },
        expires_at: '2026-12-13T01:00:00Z',
      }}
    >
      <MemoryRouter initialEntries={[initialEntry]}>
        <AssetsPage />
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

function lastModelRequest(fetchMock: ReturnType<typeof vi.fn>) {
  const requests = fetchMock.mock.calls
    .map((call) => new URL(String(call[0]), 'http://localhost'))
    .filter((url) => url.pathname === '/api/admin/v1/models');
  return requests.at(-1);
}

const createdMutation: AssetMutationResponse = {
  changed: true,
  asset: {
    id: '22222222-2222-4222-8222-222222222222',
    tenant: 'default',
    kind: 'model',
    name: 'new-support-chat',
    disabled_at: null,
    created_at: '2026-12-12T03:00:00Z',
    updated_at: '2026-12-12T03:00:00Z',
    definition: {
      display_name: null,
      max_context_tokens: 8192,
      max_request_bytes: 1024,
      pricing: {
        currency: 'CNY',
        input_micros_per_million_tokens: 2_000_000,
        output_micros_per_million_tokens: 8_000_000,
        cache_creation_input_micros_per_million_tokens: 250_000,
        cache_read_input_micros_per_million_tokens: 200_000,
      },
    },
  },
};

describe('AssetsPage', () => {
  beforeEach(() => {
    formModalMock.props = null;
  });

  it('renders loading cards while the list and snapshot are pending', () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockReturnValue(new Promise<Response>(() => {})),
    );

    renderPage();

    expect(document.querySelectorAll('.ant-card-loading')).toHaveLength(2);
    expect(screen.getByText('当前实例资产快照')).toBeInTheDocument();
    expect(screen.getByText('模型资产')).toBeInTheDocument();
  });

  it('loads assets, links to details, and keeps search and status in the query', async () => {
    const user = userEvent.setup();
    const fetchMock = stubAssetApi();
    renderPage(['auditor']);

    const name = await screen.findByRole('link', { name: 'support-chat' });
    expect(name).toHaveAttribute('href', `/admin/assets/model/${model.id}`);
    expect(screen.getByText('已启用')).toBeInTheDocument();
    expect(screen.queryByText('v2')).not.toBeInTheDocument();
    expect(screen.getByText('就绪（ready）')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Page 2' }));
    await vi.waitFor(() => {
      expect(lastModelRequest(fetchMock)?.searchParams.get('page')).toBe('2');
    });

    await user.type(screen.getByLabelText('搜索模型'), ' support {Enter}');
    await vi.waitFor(() => {
      const url = lastModelRequest(fetchMock);
      expect(url?.searchParams.get('query')).toBe('support');
      expect(url?.searchParams.get('page')).toBe('1');
    });

    await user.click(screen.getByLabelText('按模型状态筛选'));
    await user.click(await screen.findByText('已禁用'));

    await vi.waitFor(() => {
      const url = lastModelRequest(fetchMock);
      expect(url?.searchParams.get('query')).toBe('support');
      expect(url?.searchParams.get('status')).toBe('disabled');
      expect(url?.searchParams.get('page')).toBe('1');
      expect(url?.searchParams.get('page_size')).toBe('20');
    });
  }, 15000);

  it('renders an explicit empty state', async () => {
    stubAssetApi({ models: () => jsonResponse(listResponse([])) });

    renderPage();

    expect(await screen.findByText('暂无模型资产')).toBeInTheDocument();
  });

  it('renders model and Provider display names and Channel records in their tabs', async () => {
    const user = userEvent.setup();
    stubAssetApi({
      models: () =>
        jsonResponse(listResponse([{ ...model, display_name: 'Support Chat' }])),
      providers: () => jsonResponse(listResponse([providerSummary])),
      channels: () => jsonResponse(listResponse([channelSummary])),
    });
    renderPage(['viewer']);

    const modelLink = await screen.findByRole('link', { name: 'Support Chat' });
    expect(modelLink).toHaveAttribute(
      'href',
      `/admin/assets/model/${model.id}`,
    );
    expect(screen.getByText('support-chat')).toBeInTheDocument();

    expect(screen.getByRole('tab', { name: '渠道' })).toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: 'Provider' }));
    const providerLink = await screen.findByRole('link', {
      name: 'Provider Display',
    });
    expect(providerLink).toHaveAttribute(
      'href',
      `/admin/assets/provider/${providerSummary.id}`,
    );
    expect(screen.getByText('provider-a')).toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: '渠道' }));
    const channelLink = await screen.findByRole('link', {
      name: 'channel-a',
    });
    expect(channelLink).toHaveAttribute(
      'href',
      `/admin/assets/channel/${channelSummary.id}`,
    );
    expect(
      await screen.findByText('账号标签：team-a'),
    ).toBeInTheDocument();
    expect(screen.getAllByText('更新时间').length).toBeGreaterThan(0);
  });

  it('shows stale snapshot details with an explicit current-instance warning', async () => {
    stubAssetApi({
      models: () => jsonResponse(listResponse([])),
      snapshot: () =>
        jsonResponse({
          health: 'stale',
          revision: 41,
          refreshed_at: '2026-12-12T01:00:00Z',
          max_staleness_seconds: 120,
          last_failure: 'load',
        } satisfies AssetSnapshot),
    });

    renderPage();

    expect(
      await screen.findByText('警告：当前实例快照已陈旧'),
    ).toBeInTheDocument();
    expect(document.querySelector('.ant-alert-warning')).toBeInTheDocument();
    expect(screen.getByText('41')).toBeInTheDocument();
    expect(screen.getByText('120 秒')).toBeInTheDocument();
    expect(screen.getByText('load（快照加载失败）')).toBeInTheDocument();
    expect(
      screen.getByText(/不代表其他节点或多节点聚合状态/),
    ).toBeInTheDocument();
  });

  it('does not show the create action to a non-admin session', async () => {
    stubAssetApi({ models: () => jsonResponse(listResponse([])) });

    renderPage(['viewer']);
    await screen.findByText('暂无模型资产');

    expect(
      screen.queryByRole('button', { name: '登记模型' }),
    ).not.toBeInTheDocument();
    expect(screen.getByText('当前为只读视图')).toBeInTheDocument();
    expect(
      screen.getByText(/只有 platform_admin 可以创建资产/),
    ).toBeInTheDocument();
  });

  it('opens the create modal for an admin and handles its saved response', async () => {
    const user = userEvent.setup();
    const fetchMock = stubAssetApi();
    renderPage(['viewer', 'platform_admin']);
    await screen.findByRole('link', { name: 'support-chat' });

    await user.click(screen.getByRole('button', { name: '登记模型' }));

    expect(
      screen.getByRole('dialog', { name: '模拟资产表单' }),
    ).toBeInTheDocument();
    expect(formModalMock.props).toMatchObject({
      kind: 'model',
      open: true,
      mode: 'create',
    });
    expect(formModalMock.props?.onClose).toBeTypeOf('function');
    const onSuccess = formModalMock.props?.onSuccess;
    expect(onSuccess).toBeTypeOf('function');
    const initialModelRequestCount = fetchMock.mock.calls.filter((call) =>
      String(call[0]).includes('/api/admin/v1/models?'),
    ).length;

    await act(async () => {
      await onSuccess?.(createdMutation);
    });

    const successTitle = await screen.findByText('已保存并生效');
    expect(successTitle).toHaveClass('ant-alert-title');
    const successAlert = successTitle.closest('.ant-alert');
    expect(successAlert).toHaveClass('ant-alert-success');
    expect(successAlert).toHaveTextContent('模型「new-support-chat」已保存');
    expect(
      screen.queryByRole('dialog', { name: '模拟资产表单' }),
    ).not.toBeInTheDocument();
    expect(screen.getByRole('tab', { name: '模型' })).toHaveAttribute(
      'aria-selected',
      'true',
    );
    await vi.waitFor(() => {
      const currentModelRequestCount = fetchMock.mock.calls.filter((call) =>
        String(call[0]).includes('/api/admin/v1/models?'),
      ).length;
      expect(currentModelRequestCount).toBeGreaterThan(
        initialModelRequestCount,
      );
    });
  }, 15000);

  const defaultRouteSummary: AssetSummary = {
    id: 'route-default-1',
    kind: 'route',
    name: 'default-route',
    tenant: 'default',
    status: 'enabled',
    created_at: '2026-12-12T01:00:00Z',
    updated_at: '2026-12-12T02:00:00Z',
    disabled_at: null,
    model_id: '11111111-1111-4111-8111-111111111111',
    group_id: null,
    route_group_name: null,
    route_priority: null,
  };

  const groupRouteSummary: AssetSummary = {
    ...defaultRouteSummary,
    id: 'route-group-1',
    name: 'group-route',
    group_id: 'group-a',
    route_group_name: 'Team A',
    route_priority: 5,
  };

  function groupRequests(fetchMock: ReturnType<typeof vi.fn>) {
    return fetchMock.mock.calls
      .map((call) => String(call[0]))
      .filter((url) => url.includes('/api/admin/v1/groups'));
  }

  function visibleDropdownOption(text: string) {
    return Array.from(
      document.querySelectorAll<HTMLElement>(
        '.ant-select-item-option-content',
      ),
    ).find(
      (element) =>
        element.textContent === text &&
        !element.closest('.ant-select-dropdown-hidden'),
    );
  }

  async function selectDropdownOption(
    user: ReturnType<typeof userEvent.setup>,
    text: string,
  ) {
    await vi.waitFor(
      () => expect(visibleDropdownOption(text)).toBeDefined(),
      { timeout: 10_000 },
    );
    const option = visibleDropdownOption(text);
    if (!option) throw new Error(`Dropdown option not found: ${text}`);
    await user.click(option);
  }

  it('shows route scope summaries and never requests groups for non-admin viewers', async () => {
    const user = userEvent.setup();
    const fetchMock = stubAssetApi({
      routes: () =>
        jsonResponse(
          listResponse([
            defaultRouteSummary,
            groupRouteSummary,
            {
              ...groupRouteSummary,
              id: 'route-group-2',
              name: 'group-route-fallback',
              group_id: 'group-b',
              route_group_name: null,
              route_priority: 20,
            },
          ]),
        ),
    });
    renderPage(['viewer']);

    await screen.findByRole('link', { name: 'support-chat' });
    await user.click(screen.getByRole('tab', { name: '路由' }));

    expect(
      await screen.findByRole('link', { name: 'default-route' }),
    ).toBeInTheDocument();
    expect(screen.getByText('默认')).toBeInTheDocument();
    expect(screen.getByText('Team A · 优先级 5')).toBeInTheDocument();
    expect(screen.getByText('group-b · 优先级 20')).toBeInTheDocument();
    expect(screen.getByText('当前为只读视图')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '创建路由' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByLabelText('按用户组筛选路由'),
    ).not.toBeInTheDocument();
    expect(groupRequests(fetchMock)).toHaveLength(0);
  }, 15000);

  it('filters routes by model_id and group_id for platform admins', async () => {
    const user = userEvent.setup();
    const fetchMock = stubAssetApi({
      models: () =>
        jsonResponse(listResponse([model], { page_size: 100, total: 1 })),
      routes: () => jsonResponse(listResponse([defaultRouteSummary])),
      groups: () =>
        jsonResponse({
          items: [
            {
              id: 'group-a',
              name: 'Team A',
              source: 'idp',
              member_count: 0,
              model_ids: [],
              created_at: '2026-12-12T00:00:00Z',
              updated_at: '2026-12-12T00:00:00Z',
            },
          ],
        }),
    });
    renderPage(['platform_admin']);

    await screen.findByRole('link', { name: 'support-chat' });
    await user.click(screen.getByRole('tab', { name: '路由' }));
    await screen.findByRole('link', { name: 'default-route' });

    await user.click(screen.getByLabelText('按模型筛选路由'));
    await selectDropdownOption(user, 'support-chat');
    await vi.waitFor(
      () => {
        const routeUrls = fetchMock.mock.calls
          .map((call) => new URL(String(call[0]), 'http://localhost'))
          .filter((url) => url.pathname === '/api/admin/v1/routes');
        expect(routeUrls.at(-1)?.searchParams.get('model_id')).toBe(model.id);
      },
      { timeout: 10_000 },
    );

    await user.click(screen.getByLabelText('按用户组筛选路由'));
    await selectDropdownOption(user, 'Team A');
    await vi.waitFor(
      () => {
        const routeUrls = fetchMock.mock.calls
          .map((call) => new URL(String(call[0]), 'http://localhost'))
          .filter((url) => url.pathname === '/api/admin/v1/routes');
        expect(routeUrls.at(-1)?.searchParams.get('group_id')).toBe('group-a');
        expect(routeUrls.at(-1)?.searchParams.get('model_id')).toBe(model.id);
        expect(routeUrls.at(-1)?.searchParams.get('page')).toBe('1');
      },
      { timeout: 10_000 },
    );
    expect(groupRequests(fetchMock).length).toBeGreaterThan(0);
  }, 30_000);

  it('scopes model list requests and create modal by URL tenant_id for platform_admin', async () => {
    const fetchMock = stubAssetApi();
    renderPage(
      ['platform_admin'],
      '/admin/assets?tab=model&tenant_id=tenant-b-uuid',
    );

    await vi.waitFor(() =>
      expect(
        lastModelRequest(fetchMock)?.searchParams.get('tenant_id'),
      ).toBe('tenant-b-uuid'),
    );
    expect(screen.getByLabelText('租户范围')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '登记模型' }));
    expect(formModalMock.props).toMatchObject({
      tenantId: 'tenant-b-uuid',
    });
  });

  it('keeps non-platform_admin on default tenant requests without /tenants or selector', async () => {
    const fetchMock = stubAssetApi();
    renderPage(['viewer'], '/admin/assets?tenant_id=tenant-b-uuid');

    await screen.findByRole('link', { name: 'support-chat' });
    expect(lastModelRequest(fetchMock)?.searchParams.has('tenant_id')).toBe(
      false,
    );
    expect(screen.queryByLabelText('租户范围')).not.toBeInTheDocument();
    const tenantCalls = fetchMock.mock.calls.filter((call) =>
      String(call[0]).includes('/api/admin/v1/tenants'),
    );
    expect(tenantCalls).toHaveLength(0);
  });
});
