import { fireEvent, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../shared/api/errors';
import { SessionContext } from '../auth/session-context';
import type { Role, Session } from '../auth/types';
import { renderWithProviders } from '../../test/render';
import { listGroups } from '../governance/api';
import { fetchTenantScopeOptions } from '../tenant-scope/api';
import {
  disableAsset,
  getAsset,
  listChannelCredentials,
} from './api';
import { AssetDetailPage } from './AssetDetailPage';
import type { Asset, AssetKind, RouteDefinition } from './types';

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>();
  return {
    ...actual,
    getAsset: vi.fn(),
    disableAsset: vi.fn(),
    listChannelCredentials: vi.fn(),
  };
});

vi.mock('./AssetFormModal', () => ({
  AssetFormModal: ({
    kind,
    open,
    mode,
    asset,
    tenantId,
  }: {
    kind: AssetKind;
    open: boolean;
    mode: 'edit';
    asset: Asset;
    tenantId?: string;
    onClose: () => void;
    onSuccess: () => void;
  }) =>
    open ? (
      <div
        data-testid="asset-form-modal"
        data-kind={kind}
        data-mode={mode}
        data-asset-id={asset.id}
        data-tenant-id={tenantId}
      />
    ) : null,
}));

vi.mock('../governance/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../governance/api')>()),
  listGroups: vi.fn(),
}));

vi.mock('../tenant-scope/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../tenant-scope/api')>()),
  fetchTenantScopeOptions: vi.fn(),
}));

const getAssetMock = vi.mocked(getAsset);
const disableAssetMock = vi.mocked(disableAsset);
const listCredentialsMock = vi.mocked(listChannelCredentials);
const listGroupsMock = vi.mocked(listGroups);
const fetchTenantScopeOptionsMock = vi.mocked(fetchTenantScopeOptions);

function modelAsset(disabledAt?: string): Asset {
  return {
    id: 'asset-1',
    kind: 'model',
    name: 'support-chat',
    tenant: 'default',
    disabled_at: disabledAt ?? null,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T03:00:00Z',
    definition: {
      display_name: 'Support Chat',
      max_context_tokens: 8192,
      max_request_bytes: 4096,
      pricing: {
        currency: 'CNY',
        input_micros_per_million_tokens: 2_000_000,
        output_micros_per_million_tokens: 8_000_000,
        cache_creation_input_micros_per_million_tokens: 250_000,
        cache_read_input_micros_per_million_tokens: 200_000,
      },
    },
  };
}

function providerAsset(): Asset {
  return {
    id: 'provider-1',
    kind: 'provider',
    name: 'provider-a',
    tenant: 'default',
    disabled_at: null,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T03:00:00Z',
    definition: {
      display_name: 'Provider A',
      protocol: 'openai_compatible',
      base_url: 'https://provider.example.com/v1',
      models: [
        {
          provider_model_id: 'provider-model-1',
          upstream_model: 'upstream-chat',
          display_name: 'Upstream Chat',
          max_context_tokens: 32_000,
          max_output_tokens: 8_000,
          input_modalities: ['text'],
          reasoning: {
            levels: [{ level: 'low', api_value: 'low' }],
          },
          position: 0,
        },
      ],
    },
  };
}

function channelAsset(): Asset {
  return {
    id: 'channel-1',
    kind: 'channel',
    name: 'channel-a',
    tenant: 'default',
    disabled_at: null,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T03:00:00Z',
    definition: {
      provider_id: 'provider-1',
      account_label: 'team-a',
      plan_label: 'coding-plan',
      models: [
        {
          channel_model_id: 'channel-model-1',
          provider_model_id: 'provider-model-1',
          upstream_model: 'upstream-chat',
          disabled: false,
          position: 0,
        },
      ],
    },
  };
}

function routeAsset(): Asset {
  return {
    id: 'route-1',
    kind: 'route',
    name: 'route-a',
    tenant: 'default',
    disabled_at: null,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T03:00:00Z',
    definition: {
      model_id: 'model-1',
      candidates: [
        {
          channel_id: 'channel-1',
          channel_model_id: 'channel-model-1',
          weight: 10,
        },
      ],
    },
  };
}

function session(role: Role): Session {
  return {
    expires_at: '2026-12-13T00:00:00Z',
    user: {
      id: 'user-1',
      subject: 'subject-1',
      email: 'admin@example.com',
      display_name: 'Admin',
      status: 'active',
      roles: [role],
      last_login_at: null,
    },
  };
}

function renderDetail(
  kind = 'model',
  id = 'asset-1',
  role: Role = 'platform_admin',
) {
  return renderWithProviders(
    <SessionContext.Provider value={session(role)}>
      <MemoryRouter initialEntries={[`/admin/assets/${kind}/${id}`]}>
        <Routes>
          <Route
            path="/admin/assets/:kind/:id"
            element={<AssetDetailPage />}
          />
        </Routes>
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

describe('AssetDetailPage', () => {
  beforeEach(() => {
    getAssetMock.mockReset();
    disableAssetMock.mockReset();
    listCredentialsMock.mockReset();
    listCredentialsMock.mockResolvedValue({ items: [] });
    listGroupsMock.mockReset();
    listGroupsMock.mockResolvedValue({ items: [] });
    fetchTenantScopeOptionsMock.mockReset();
    fetchTenantScopeOptionsMock.mockResolvedValue([
      {
        id: 'tenant-default-uuid',
        slug: 'default',
        name: '默认租户',
        status: 'active',
      },
    ]);
  });

  it('opens the direct edit form and disables the asset after confirmation', async () => {
    const user = userEvent.setup();
    let current = modelAsset();
    getAssetMock.mockImplementation(async () => current);
    disableAssetMock.mockImplementation(async () => {
      current = modelAsset('2026-12-12T04:00:00Z');
      return { asset: current, changed: true };
    });
    renderDetail();

    expect(await screen.findByText('模型：support-chat')).toBeInTheDocument();
    expect(screen.getByText('8192')).toBeInTheDocument();
    expect(screen.getByText('Support Chat')).toBeInTheDocument();
    expect(screen.queryByText('最大请求字节数')).not.toBeInTheDocument();
    expect(screen.queryByText('能力')).not.toBeInTheDocument();
    expect(screen.queryByText(/全部版本/)).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /编\s*辑/ }));
    const form = screen.getByTestId('asset-form-modal');
    expect(form).toHaveAttribute('data-mode', 'edit');
    expect(form).toHaveAttribute('data-kind', 'model');
    expect(form).toHaveAttribute('data-asset-id', 'asset-1');

    await user.click(screen.getByRole('button', { name: '禁用资产' }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('确认禁用资产')).toBeInTheDocument();
    expect(
      within(dialog).getByText(/此模型及其关联路由在快照刷新后不可用/),
    ).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: '确认禁用' }));

    expect(await screen.findByText('已禁用，后端已确认。')).toBeInTheDocument();
    expect(disableAssetMock).toHaveBeenCalledWith('model', 'asset-1');
    expect(screen.getAllByText('已禁用').length).toBeGreaterThan(0);
    expect(
      screen.queryByRole('button', { name: '禁用资产' }),
    ).not.toBeInTheDocument();
  }, 15000);

  it('keeps the disable confirmation open and shows backend failures', async () => {
    const user = userEvent.setup();
    getAssetMock.mockResolvedValue(modelAsset());
    disableAssetMock.mockRejectedValue(
      new ApiError('backend rejected', 409, 'asset_conflict'),
    );
    renderDetail();

    await user.click(await screen.findByRole('button', { name: '禁用资产' }));
    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: '确认禁用' }));

    expect(await within(dialog).findByText('backend rejected')).toBeInTheDocument();
    expect(
      within(dialog).getByRole('button', { name: '确认禁用' }),
    ).toBeEnabled();
    expect(within(dialog).getByText(/未自动重试写操作/)).toBeInTheDocument();
    expect(screen.queryByText('已禁用，后端已确认。')).not.toBeInTheDocument();
    expect(disableAssetMock).toHaveBeenCalledTimes(1);
  }, 15000);

  it('renders provider connection and catalog without credentials or write actions for viewers', async () => {
    const provider = providerAsset();
    getAssetMock.mockResolvedValue(provider);
    renderDetail('provider', provider.id, 'viewer');

    expect(await screen.findByText('Provider A')).toBeInTheDocument();
    expect(screen.getByText(/Upstream Chat/)).toBeInTheDocument();
    expect(screen.getByText(/upstream-chat/)).toBeInTheDocument();
    expect(screen.getByText('当前为只读模式')).toBeInTheDocument();
    expect(screen.getByText('Base URL')).toBeInTheDocument();
    expect(screen.getByText('https://provider.example.com/v1')).toBeInTheDocument();
    expect(screen.getByText('openai_compatible')).toBeInTheDocument();
    expect(screen.queryByText('API Key')).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /编辑/ })).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: /禁用资产/ }),
    ).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /发布/ })).not.toBeInTheDocument();
  });

  it('renders channel definition, credential empty state, and channel disable impact', async () => {
    const user = userEvent.setup();
    const channel = channelAsset();
    getAssetMock.mockResolvedValue(channel);
    listCredentialsMock.mockResolvedValue({ items: [] });
    renderDetail('channel', channel.id, 'platform_admin');

    expect(await screen.findByText('渠道：channel-a')).toBeInTheDocument();
    expect(screen.getByText('provider-1')).toBeInTheDocument();
    expect(screen.queryByText('Base URL')).not.toBeInTheDocument();
    expect(screen.queryByText('协议')).not.toBeInTheDocument();
    expect(screen.getByText('team-a')).toBeInTheDocument();
    expect(screen.getByText('coding-plan')).toBeInTheDocument();
    expect(screen.getByText(/upstream-chat/)).toBeInTheDocument();
    expect(screen.getByText(/channel_model_id channel-model-1/)).toBeInTheDocument();
    expect(await screen.findByText('渠道凭证')).toBeInTheDocument();
    expect(
      await screen.findByText(/请新增至少一个与当前 Provider Origin 匹配的启用凭证/),
    ).toBeInTheDocument();
    expect(listCredentialsMock).toHaveBeenCalledWith(
      'channel-1',
      expect.anything(),
    );

    await user.click(screen.getByRole('button', { name: '禁用资产' }));
    const dialog = await screen.findByRole('dialog');
    expect(
      within(dialog).getByText(
        /该渠道候选从路由中移除，Provider 的其他 Channel 不受影响/,
      ),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(/未自动重试写操作|审计说明/),
    ).toBeInTheDocument();
  });

  it('renders route candidates with channel and channel_model identifiers for viewers', async () => {
    const route = routeAsset();
    getAssetMock.mockResolvedValue(route);
    renderDetail('route', route.id, 'viewer');

    expect(await screen.findByText('路由：route-a')).toBeInTheDocument();
    expect(
      screen.getByText(/渠道 channel-1 · 渠道模型 channel-model-1（权重 10）/),
    ).toBeInTheDocument();
    expect(screen.getByText('当前为只读模式')).toBeInTheDocument();
    expect(screen.queryByText('渠道凭证')).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: /编辑/ }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: /禁用资产/ }),
    ).not.toBeInTheDocument();
  });

  it('renders NotFound for an invalid asset kind without querying the API', async () => {
    renderDetail('unknown', 'asset-1');

    expect(await screen.findByText('页面不存在')).toBeInTheDocument();
    expect(getAssetMock).not.toHaveBeenCalled();
  });

  function groupRouteAsset(
    groupId: string | null = 'group-a',
    priority: number | null = 10,
  ): Asset {
    const definition: RouteDefinition = {
      model_id: 'model-1',
      group_id: groupId,
      priority,
      candidates: [
        {
          channel_id: 'channel-1',
          channel_model_id: 'channel-model-1',
          weight: 10,
        },
      ],
    };
    return {
      id: 'route-group-1',
      kind: 'route',
      name: 'route-group-a',
      tenant: 'default',
      disabled_at: null,
      created_at: '2026-12-12T00:00:00Z',
      updated_at: '2026-12-12T03:00:00Z',
      definition,
    };
  }

  it('shows default route scope in detail without requesting groups', async () => {
    const route = groupRouteAsset(null, null);
    getAssetMock.mockResolvedValue(route);
    renderDetail('route', route.id, 'viewer');

    expect(await screen.findByText('路由：route-group-a')).toBeInTheDocument();
    expect(screen.getByText('作用域')).toBeInTheDocument();
    expect(screen.getByText('默认路由')).toBeInTheDocument();
    expect(screen.getByText('优先级')).toBeInTheDocument();
    expect(screen.queryByText('用户组路由')).not.toBeInTheDocument();
    expect(listGroupsMock).not.toHaveBeenCalled();
  });

  it('shows group scope, resolved group name and priority on detail for admins', async () => {
    const route = groupRouteAsset('group-a', 10);
    getAssetMock.mockResolvedValue(route);
    listGroupsMock.mockResolvedValue({
      items: [
        {
          id: 'group-a',
          name: 'Team A',
          source: 'idp',
          member_count: 0,
          model_ids: ['model-1'],
          created_at: '2026-12-12T00:00:00Z',
          updated_at: '2026-12-12T00:00:00Z',
        },
      ],
    });
    renderDetail('route', route.id, 'platform_admin');

    expect(await screen.findByText('路由：route-group-a')).toBeInTheDocument();
    expect(screen.getByText('用户组路由')).toBeInTheDocument();
    expect(await screen.findByText('Team A（group-a）')).toBeInTheDocument();
    expect(screen.getByText('优先级')).toBeInTheDocument();
    expect(screen.getByText('10')).toBeInTheDocument();
    await vi.waitFor(() => expect(listGroupsMock).toHaveBeenCalledTimes(1));
    expect(screen.queryByText(/组路由当前不生效/)).not.toBeInTheDocument();
  });

  it('warns when a group route belongs to a group missing the model grant', async () => {
    const route = groupRouteAsset('group-a', 10);
    getAssetMock.mockResolvedValue(route);
    listGroupsMock.mockResolvedValue({
      items: [
        {
          id: 'group-a',
          name: 'Team A',
          source: 'idp',
          member_count: 0,
          model_ids: ['model-other'],
          created_at: '2026-12-12T00:00:00Z',
          updated_at: '2026-12-12T00:00:00Z',
        },
      ],
    });
    renderDetail('route', route.id, 'platform_admin');

    expect(
      await screen.findByText('该组尚未授权此模型，组路由当前不生效'),
    ).toBeInTheDocument();
  });

  it('shows group id fallback and read-only actions to viewers without requesting groups', async () => {
    const route = groupRouteAsset('group-a', 10);
    getAssetMock.mockResolvedValue(route);
    renderDetail('route', route.id, 'viewer');

    expect(await screen.findByText('路由：route-group-a')).toBeInTheDocument();
    expect(screen.getByText('用户组路由')).toBeInTheDocument();
    expect(screen.getByText('group-a')).toBeInTheDocument();
    expect(screen.getByText('10')).toBeInTheDocument();
    expect(screen.getByText('当前为只读模式')).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: /编辑/ }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: /禁用资产/ }),
    ).not.toBeInTheDocument();
    expect(listGroupsMock).not.toHaveBeenCalled();
  });

  it('explains re-matching instead of failover when disabling a group route', async () => {
    const user = userEvent.setup();
    let current = groupRouteAsset('group-a', 10);
    getAssetMock.mockImplementation(async () => current);
    disableAssetMock.mockImplementation(async () => {
      current = { ...current, disabled_at: '2026-12-12T05:00:00Z' };
      return { asset: current, changed: true };
    });
    renderDetail('route', current.id, 'platform_admin');

    await user.click(await screen.findByRole('button', { name: '禁用资产' }));
    const dialog = await screen.findByRole('dialog');
    expect(
      within(dialog).getByText(
        /重新匹配其他已授权组 Route 或默认 Route/,
      ),
    ).toBeInTheDocument();
    expect(within(dialog).getByText(/不是故障转移/)).toBeInTheDocument();
    expect(within(dialog).getByText(/不会跨组降级/)).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '确认禁用' }));
    expect(await screen.findByText('已禁用，后端已确认。')).toBeInTheDocument();
    expect(disableAssetMock).toHaveBeenCalledWith('route', current.id);
  });

  it('keeps default route disable impact focused on default routing', async () => {
    const user = userEvent.setup();
    const route = groupRouteAsset(null, null);
    getAssetMock.mockResolvedValue(route);
    renderDetail('route', route.id, 'platform_admin');

    await user.click(await screen.findByRole('button', { name: '禁用资产' }));
    const dialog = await screen.findByRole('dialog');
    expect(
      within(dialog).getByText('禁用后，此路由在快照刷新后不再参与数据面解析。'),
    ).toBeInTheDocument();
    expect(
      within(dialog).queryByText(/重新匹配其他已授权组 Route/),
    ).not.toBeInTheDocument();
    expect(listGroupsMock).toHaveBeenCalledTimes(1);
  });

  it('resolves edit scope from asset.tenant slug to tenant UUID for non-default assets', async () => {
    const baseRoute = groupRouteAsset('group-b', 10);
    const route: Asset = {
      ...baseRoute,
      id: 'route-tenant-b',
      tenant: 'tenant-b',
    };
    fetchTenantScopeOptionsMock.mockResolvedValue([
      {
        id: 'tenant-default-uuid',
        slug: 'default',
        name: '默认租户',
        status: 'active',
      },
      {
        id: 'tenant-b-uuid',
        slug: 'tenant-b',
        name: '租户B',
        status: 'active',
      },
    ]);
    getAssetMock.mockResolvedValue(route);
    renderDetail('route', route.id, 'platform_admin');

    await screen.findByText(`路由：${route.name}`);
    await vi.waitFor(() =>
      expect(listGroupsMock).toHaveBeenCalledWith(
        expect.any(AbortSignal),
        'tenant-b-uuid',
      ),
    );
    expect(
      listGroupsMock.mock.calls.every(
        (call) => call[1] === 'tenant-b-uuid',
      ),
    ).toBe(true);

    fireEvent.click(screen.getByRole('button', { name: /编\s*辑/ }));
    expect(await screen.findByTestId('asset-form-modal')).toHaveAttribute(
      'data-tenant-id',
      'tenant-b-uuid',
    );
  });
});
