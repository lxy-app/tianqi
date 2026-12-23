import { configure, fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../../test/render';
import { SessionContext } from '../auth/session-context';
import type { Session } from '../auth/types';
import { listGroups } from '../governance/api';
import { AssetFormModal } from './AssetFormModal';
import type { AssetFormModalProps } from './AssetFormModal';
import { createAsset, getAsset, listAssets, updateAsset } from './api';
import type {
  Asset,
  AssetListResponse,
  AssetSummary,
  RouteDefinition,
} from './types';

vi.mock('./api', () => ({
  createAsset: vi.fn(),
  updateAsset: vi.fn(),
  discoverChannelModels: vi.fn(),
  listAssets: vi.fn(),
  getAsset: vi.fn(),
  getAssetSnapshot: vi.fn(),
}));

vi.mock('../governance/api', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../governance/api')>()),
  listGroups: vi.fn(),
}));

configure({ asyncUtilTimeout: 12_000 });

const createAssetMock = vi.mocked(createAsset);
const updateAssetMock = vi.mocked(updateAsset);
const listAssetsMock = vi.mocked(listAssets);
const getAssetMock = vi.mocked(getAsset);
const listGroupsMock = vi.mocked(listGroups);

const session: Session = {
  expires_at: '2026-12-31T00:00:00Z',
  user: {
    id: 'admin-1',
    subject: 'admin-sub',
    email: 'admin@example.com',
    display_name: 'Admin',
    status: 'active',
    roles: ['platform_admin'],
    last_login_at: null,
  },
};

function summary(
  kind: AssetSummary['kind'],
  id: string,
  name: string,
): AssetSummary {
  return {
    id,
    kind,
    name,
    tenant: 'default',
    status: 'enabled',
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
    disabled_at: null,
  };
}

function listResponse(items: AssetSummary[]): AssetListResponse {
  return {
    items,
    page: 1,
    page_size: 100,
    total: items.length,
  };
}

const channelAsset: Asset = {
  id: 'channel-a',
  kind: 'channel',
  name: 'Channel A',
  tenant: 'default',
  created_at: '2026-12-12T00:00:00Z',
  updated_at: '2026-12-12T00:00:00Z',
  disabled_at: null,
  definition: {
    provider_id: 'provider-a',
    account_label: null,
    plan_label: null,
    models: [
      {
        channel_model_id: 'cm-1',
        provider_model_id: 'pm-1',
        upstream_model: 'upstream-a',
        disabled: false,
        position: 0,
      },
    ],
  },
};

const groups = [
  {
    id: 'group-target',
    name: '本地研发组',
    source: 'local' as const,
    member_count: 0,
    model_ids: ['model-a'],
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
  },
  {
    id: 'group-other',
    name: '其他组',
    source: 'idp' as const,
    member_count: 0,
    model_ids: ['model-a'],
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
  },
];

function renderRouteModal(overrides: Partial<AssetFormModalProps> = {}) {
  const onClose = vi.fn();
  const onSuccess = vi.fn();
  renderWithProviders(
    <SessionContext.Provider value={session}>
      <AssetFormModal
        kind="route"
        open
        mode="create"
        onClose={onClose}
        onSuccess={onSuccess}
        {...overrides}
      />
    </SessionContext.Provider>,
  );
  return { onClose, onSuccess };
}

async function fillRouteBasics(user: ReturnType<typeof userEvent.setup>) {
  fireEvent.change(screen.getByLabelText('名称'), {
    target: { value: 'preset-route' },
  });

  await user.click(screen.getByLabelText('已启用的 Model'));
  const modelTexts = await screen.findAllByText('model-a');
  const modelOption = modelTexts.find((el) =>
    el.closest('.ant-select-item-option-content'),
  );
  await user.click(modelOption ?? modelTexts[modelTexts.length - 1]);

  await user.click(screen.getByLabelText('候选 Provider 1'));
  const providerTexts = await screen.findAllByText('Provider A');
  const providerOption = providerTexts.find((el) =>
    el.closest('.ant-select-item-option-content'),
  );
  await user.click(providerOption ?? providerTexts[providerTexts.length - 1]);

  await waitFor(() =>
    expect(screen.getByLabelText('候选渠道 1')).toBeEnabled(),
  );
  await user.click(screen.getByLabelText('候选渠道 1'));
  const channelTexts = await screen.findAllByText('Channel A');
  const channelOption = channelTexts.find((el) =>
    el.closest('.ant-select-item-option-content'),
  );
  await user.click(channelOption ?? channelTexts[channelTexts.length - 1]);

  await waitFor(() =>
    expect(screen.getByLabelText('候选渠道模型 1')).toBeEnabled(),
  );
  await user.click(screen.getByLabelText('候选渠道模型 1'));
  const upstreamTexts = await screen.findAllByText('upstream-a');
  const upstreamOption = upstreamTexts.find((el) =>
    el.closest('.ant-select-item-option-content'),
  );
  await user.click(upstreamOption ?? upstreamTexts[upstreamTexts.length - 1]);

  await user.type(screen.getByLabelText('候选权重 1'), '10');
}

describe('AssetFormModal route presets', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    createAssetMock.mockReset();
    updateAssetMock.mockReset();
    listAssetsMock.mockReset();
    getAssetMock.mockReset();
    listGroupsMock.mockReset();

    listGroupsMock.mockResolvedValue({ items: groups });
    listAssetsMock.mockImplementation(async (kind) => {
      if (kind === 'model') return listResponse([summary('model', 'model-a', 'model-a')]);
      if (kind === 'provider') return listResponse([summary('provider', 'provider-a', 'Provider A')]);
      if (kind === 'channel') return listResponse([summary('channel', 'channel-a', 'Channel A')]);
      return listResponse([]);
    });
    getAssetMock.mockImplementation(async (kind, id) => {
      if (kind === 'channel' && id === 'channel-a') return channelAsset;
      throw new Error(`unexpected getAsset ${kind}/${id}`);
    });
  });

  it('preselects routeGroupId and routePriority on create and submits them without editing group fields', async () => {
    const user = userEvent.setup();
    const createdAsset: Asset = {
      ...channelAsset,
      id: 'route-created-1',
      kind: 'route',
      name: 'preset-route',
      definition: {
        model_id: 'model-a',
        group_id: 'group-target',
        priority: 42,
        candidates: [
          { channel_id: 'channel-a', channel_model_id: 'cm-1', weight: 10 },
        ],
      },
    };
    createAssetMock.mockResolvedValue({
      asset: createdAsset,
      changed: true,
    });

    renderRouteModal({
      mode: 'create',
      routeGroupId: 'group-target',
      routePriority: 42,
    });

    expect(screen.getByRole('radio', { name: '用户组路由' })).toBeChecked();
    expect(screen.getByLabelText('优先级')).toHaveDisplayValue('42');
    await waitFor(() =>
      expect(
        screen.getByLabelText('用户组').closest('.ant-select'),
      ).toHaveTextContent('本地研发组'),
    );

    await fillRouteBasics(user);
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await waitFor(() => expect(createAssetMock).toHaveBeenCalledTimes(1));
    expect(createAssetMock).toHaveBeenCalledWith(
      'route',
      expect.objectContaining({
        name: 'preset-route',
        model_id: 'model-a',
        group_id: 'group-target',
        priority: 42,
      }),
    );
  }, 60_000);

  it('ignores routeGroupId/routePriority presets in edit mode and uses asset definition', async () => {
    const user = userEvent.setup();
    const definition: RouteDefinition = {
      model_id: 'model-a',
      group_id: 'group-other',
      priority: 25,
      candidates: [
        { channel_id: 'channel-a', channel_model_id: 'cm-1', weight: 10 },
      ],
    };
    const asset: Asset = {
      ...channelAsset,
      id: 'route-existing',
      kind: 'route',
      name: 'existing-route',
      definition,
    };
    updateAssetMock.mockResolvedValue({ asset, changed: true });

    renderRouteModal({
      mode: 'edit',
      asset,
      routeGroupId: 'group-target',
      routePriority: 999,
    });

    expect(screen.getByRole('radio', { name: '用户组路由' })).toBeChecked();
    expect(screen.getByLabelText('优先级')).toHaveDisplayValue('25');
    await waitFor(() =>
      expect(
        screen.getByLabelText('用户组').closest('.ant-select'),
      ).toHaveTextContent('其他组'),
    );

    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    await waitFor(() => expect(updateAssetMock).toHaveBeenCalledTimes(1));
    expect(updateAssetMock).toHaveBeenCalledWith(
      'route',
      'route-existing',
      expect.objectContaining({ group_id: 'group-other', priority: 25 }),
    );
    expect(createAssetMock).not.toHaveBeenCalled();
  }, 60_000);
});
