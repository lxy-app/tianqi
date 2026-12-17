import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../shared/api/errors';
import { SessionContext } from '../auth/session-context';
import type { Role, Session } from '../auth/types';
import { renderWithProviders } from '../../test/render';
import { disableAsset, getAsset } from './api';
import { AssetDetailPage } from './AssetDetailPage';
import type { Asset, AssetKind } from './types';

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>();
  return {
    ...actual,
    getAsset: vi.fn(),
    disableAsset: vi.fn(),
  };
});

vi.mock('./AssetFormModal', () => ({
  AssetFormModal: ({
    kind,
    open,
    mode,
    asset,
  }: {
    kind: AssetKind;
    open: boolean;
    mode: 'edit';
    asset: Asset;
    onClose: () => void;
    onSuccess: () => void;
  }) =>
    open ? (
      <div
        data-testid="asset-form-modal"
        data-kind={kind}
        data-mode={mode}
        data-asset-id={asset.id}
      />
    ) : null,
}));

const getAssetMock = vi.mocked(getAsset);
const disableAssetMock = vi.mocked(disableAsset);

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
      capabilities: ['text_chat'],
      max_context_tokens: 8192,
      max_request_bytes: 4096,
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
    credential: {
      configured: false,
      origin: null,
      updated_at: null,
    },
    definition: {
      protocol: 'openai_compatible',
      base_url: 'https://provider.example.com',
      display_name: 'Provider A',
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

function renderDetail(kind = 'model', id = 'asset-1', role: Role = 'platform_admin') {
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

  it('renders the provider field whitelist and hides every write action for viewers', async () => {
    const provider = providerAsset();
    getAssetMock.mockResolvedValue(provider);
    renderDetail('provider', provider.id, 'viewer');

    expect(await screen.findByText('https://provider.example.com')).toBeInTheDocument();
    expect(screen.getByText('openai_compatible')).toBeInTheDocument();
    expect(screen.getByText('未配置')).toBeInTheDocument();
    expect(screen.getByText('当前为只读模式')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /编辑/ })).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: /禁用资产/ }),
    ).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /发布/ })).not.toBeInTheDocument();
  });

  it('renders NotFound for an invalid asset kind without querying the API', async () => {
    renderDetail('unknown', 'asset-1');

    expect(await screen.findByText('页面不存在')).toBeInTheDocument();
    expect(getAssetMock).not.toHaveBeenCalled();
  });
});
