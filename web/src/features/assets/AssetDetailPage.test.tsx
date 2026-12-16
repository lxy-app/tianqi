import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../shared/api/errors';
import { SessionContext } from '../auth/session-context';
import type { Session } from '../auth/types';
import type { Role } from '../auth/types';
import { renderWithProviders } from '../../test/render';
import { diffAsset, getAsset, mutateAssetVersion } from './api';
import { AssetDetailPage } from './AssetDetailPage';
import type {
  Asset,
  AssetKind,
  AssetVersion,
  AssetVersionAction,
  ReviewState,
} from './types';

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>();
  return {
    ...actual,
    getAsset: vi.fn(),
    diffAsset: vi.fn(),
    mutateAssetVersion: vi.fn(),
  };
});

vi.mock('./AssetFormModal', () => ({
  AssetFormModal: ({
    kind,
    open,
    mode,
    asset,
    version,
  }: {
    kind: AssetKind;
    open: boolean;
    mode: 'edit';
    asset: Asset;
    version: AssetVersion;
    onClose: () => void;
    onSuccess: () => void;
  }) =>
    open ? (
      <div
        data-testid="asset-form-modal"
        data-kind={kind}
        data-mode={mode}
        data-asset-id={asset.id}
        data-version={version.version}
        data-version-state={version.state}
      />
    ) : null,
}));

const getAssetMock = vi.mocked(getAsset);
const diffAssetMock = vi.mocked(diffAsset);
const mutateAssetVersionMock = vi.mocked(mutateAssetVersion);

function modelVersion(version: number, state: ReviewState): AssetVersion {
  return {
    version,
    state,
    definition: {
      capabilities: ['text_chat'],
      max_context_tokens: 8192,
      max_request_bytes: 4096,
    },
    submitted_by: null,
    submitted_at: null,
    reviewed_by: null,
    reviewed_at: null,
    published_by: state === 'published' ? `publisher-${version}` : null,
    published_at: state === 'published' ? '2026-12-12T03:00:00Z' : null,
  };
}

function modelAsset(
  versions: AssetVersion[],
  currentVersion?: number,
  disabledAt?: string,
): Asset {
  return {
    id: 'asset-1',
    kind: 'model',
    name: 'support-chat',
    tenant: 'default',
    current_version: currentVersion ?? null,
    disabled_at: disabledAt ?? null,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T03:00:00Z',
    versions,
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

function expectNoReviewActions() {
  expect(
    screen.queryByRole('button', { name: /送审|审核|拒绝/ }),
  ).not.toBeInTheDocument();
}

describe('AssetDetailPage', () => {
  beforeEach(() => {
    getAssetMock.mockReset();
    diffAssetMock.mockReset();
    mutateAssetVersionMock.mockReset();
    diffAssetMock.mockImplementation(async (_kind, id, fromVersion, toVersion) => ({
      asset_id: id,
      from_version: fromVersion ?? null,
      to_version: toVersion ?? 1,
      changes: [
        {
          field: 'max_context_tokens',
          before: fromVersion == null ? null : '4096',
          after: '8192',
        },
      ],
    }));
  });

  it('completes draft → publish → disable with backend-confirmed releases', async () => {
    const user = userEvent.setup();
    let current = modelAsset([modelVersion(1, 'draft')]);
    getAssetMock.mockImplementation(async () => current);
    mutateAssetVersionMock.mockImplementation(
      async (_kind, _id, action: AssetVersionAction, versionNumber) => {
        const versions = current.versions.map((version) =>
          version.version === versionNumber && action === 'publish'
            ? {
                ...version,
                state: 'published' as const,
                published_by: 'publisher-1',
                published_at: '2026-12-12T03:00:00Z',
              }
            : version,
        );
        current = {
          ...current,
          versions,
          current_version:
            action === 'publish' ? versionNumber : current.current_version,
          disabled_at:
            action === 'disable' ? '2026-12-12T04:00:00Z' : current.disabled_at,
        };
        return {
          asset: current,
          changed: true,
          release_version: action === 'publish' ? 41 : 42,
        };
      },
    );
    renderDetail();

    await user.click(await screen.findByRole('button', { name: '发布 v1' }));
    expectNoReviewActions();
    let dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('max_context_tokens')).toBeInTheDocument();
    expect(within(dialog).getByText(/发布后 v1 成为当前版本/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: '确认发布' }));
    expect(await screen.findByText('发布：后端已确认')).toBeInTheDocument();
    expect(screen.getByText(/后端返回 release_version/)).toHaveTextContent('41');
    expect(screen.getByText(/发布\/禁用审计已同事务写入/)).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '编辑 v1 并发布新版本' }),
    ).toBeInTheDocument();

    await user.click(await screen.findByRole('button', { name: '禁用资产 v1' }));
    dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('max_context_tokens')).toBeInTheDocument();
    expect(within(dialog).getByText(/此模型及其关联路由不可用/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: '确认禁用资产' }));
    expect(await screen.findByText('禁用资产：后端已确认')).toBeInTheDocument();
    expect(screen.getByText(/后端返回 release_version/)).toHaveTextContent('42');
    expect(screen.getAllByText('已禁用').length).toBeGreaterThan(0);
    expectNoReviewActions();

    expect(
      mutateAssetVersionMock.mock.calls.map((call) => call[2]),
    ).toEqual(['publish', 'disable']);
  }, 15000);

  it.each([403, 409])(
    'keeps the publish confirmation and shows backend HTTP %i failures',
    async (status) => {
      const user = userEvent.setup();
      const asset = modelAsset([modelVersion(1, 'draft')]);
      getAssetMock.mockResolvedValue(asset);
      mutateAssetVersionMock.mockRejectedValue(
        new ApiError(`backend rejected with ${status}`, status, 'write_failed'),
      );
      renderDetail();

      await user.click(await screen.findByRole('button', { name: '发布 v1' }));
      const dialog = await screen.findByRole('dialog');
      expect(await within(dialog).findByText('max_context_tokens')).toBeInTheDocument();
      await user.click(within(dialog).getByRole('button', { name: '确认发布' }));

      expect(
        await within(dialog).findByText(`backend rejected with ${status}`),
      ).toBeInTheDocument();
      expect(
        within(dialog).getByRole('button', { name: '确认发布' }),
      ).toBeEnabled();
      expect(within(dialog).getByText(/未自动重试写操作/)).toBeInTheDocument();
      expect(screen.queryByText('发布：后端已确认')).not.toBeInTheDocument();
      expect(mutateAssetVersionMock).toHaveBeenCalledTimes(1);
    },
    15000,
  );

  it('opens a published version in the form to edit and publish a new version', async () => {
    const user = userEvent.setup();
    const asset = modelAsset([modelVersion(1, 'published')], 1);
    getAssetMock.mockResolvedValue(asset);
    renderDetail();

    expect(screen.queryByRole('button', { name: '编辑 v1' })).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '复制 v1 为新草稿' }),
    ).not.toBeInTheDocument();
    expectNoReviewActions();
    const editAndPublish = await screen.findByRole('button', {
      name: '编辑 v1 并发布新版本',
    });
    expect(editAndPublish).toHaveTextContent('编辑并发布新版本');
    await user.click(editAndPublish);

    const form = screen.getByTestId('asset-form-modal');
    expect(form).toHaveAttribute('data-mode', 'edit');
    expect(form).toHaveAttribute('data-version', '1');
    expect(form).toHaveAttribute('data-version-state', 'published');
    expect(form).toHaveAttribute('data-asset-id', asset.id);
    expect(mutateAssetVersionMock).not.toHaveBeenCalled();
  });

  it('does not offer another new-version edit while a draft exists', async () => {
    getAssetMock.mockResolvedValue(
      modelAsset([modelVersion(1, 'published'), modelVersion(2, 'draft')], 1),
    );
    renderDetail();

    expect(
      await screen.findByRole('button', { name: '编辑 v2' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '编辑 v1 并发布新版本' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '复制 v1 为新草稿' }),
    ).not.toBeInTheDocument();
    expectNoReviewActions();
  });

  it('loads the previous-to-current diff and renders field, before and after', async () => {
    const user = userEvent.setup();
    const asset = modelAsset(
      [modelVersion(1, 'published'), modelVersion(2, 'draft')],
      1,
    );
    getAssetMock.mockResolvedValue(asset);
    renderDetail();

    await user.click(await screen.findByRole('button', { name: '查看 v2 差异' }));
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('max_context_tokens')).toBeInTheDocument();
    expect(within(dialog).getByText('4096')).toBeInTheDocument();
    expect(within(dialog).getByText('8192')).toBeInTheDocument();
    expect(within(dialog).getByText('v1')).toBeInTheDocument();
    expect(within(dialog).getByText('v2')).toBeInTheDocument();
    expect(diffAssetMock).toHaveBeenCalledWith(
      'model',
      asset.id,
      1,
      2,
      expect.anything(),
    );
  });

  it('uses an undefined from version for the first version', async () => {
    const user = userEvent.setup();
    const asset = modelAsset([modelVersion(1, 'draft')]);
    getAssetMock.mockResolvedValue(asset);
    renderDetail();

    await user.click(await screen.findByRole('button', { name: '查看 v1 差异' }));
    expect(
      (await screen.findAllByText('初始（无前一版本）')).length,
    ).toBeGreaterThan(0);
    expect(diffAssetMock).toHaveBeenCalledWith(
      'model',
      asset.id,
      undefined,
      1,
      expect.anything(),
    );
  });

  it('renders only the provider field whitelist and hides every write action for viewers', async () => {
    const provider = {
      ...modelAsset([modelVersion(1, 'published')], 1, '2026-12-12T04:00:00Z'),
      id: 'provider-1',
      kind: 'provider' as const,
      name: 'provider-a',
      versions: [
        {
          ...modelVersion(1, 'published'),
          definition: {
            protocol: 'openai_compatible' as const,
            base_url: 'https://provider.example.com',
            credential_ref: 'secret-reference',
            display_name: 'Provider A',
            models: [
              {
                provider_model_id: 'provider-model-1',
                upstream_model: 'upstream-chat',
                display_name: 'Upstream Chat',
                max_context_tokens: 32_000,
                max_output_tokens: 8_000,
                input_modalities: ['text' as const],
                reasoning: {
                  levels: [{ level: 'low' as const, api_value: 'low' }],
                },
                position: 0,
              },
            ],
            credential: 'must-not-be-rendered',
          },
        },
      ],
    };
    getAssetMock.mockResolvedValue(provider as Asset);
    renderDetail('provider', provider.id, 'viewer');

    expect(await screen.findByText('https://provider.example.com')).toBeInTheDocument();
    expect(screen.getByText('openai_compatible')).toBeInTheDocument();
    expect(screen.getByText('secret-reference')).toBeInTheDocument();
    expect(screen.queryByText('must-not-be-rendered')).not.toBeInTheDocument();
    expect(screen.getByText('当前为只读模式')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /编辑/ })).not.toBeInTheDocument();
    expectNoReviewActions();
    expect(screen.queryByRole('button', { name: /发布/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /禁用资产/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /复制/ })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '查看 v1 差异' })).toBeInTheDocument();
  });

  it('does not claim a new version or release for an idempotent publish response', async () => {
    const user = userEvent.setup();
    const draftAsset = modelAsset([modelVersion(1, 'draft')]);
    const publishedAsset = modelAsset([modelVersion(1, 'published')], 1);
    getAssetMock
      .mockResolvedValueOnce(draftAsset)
      .mockResolvedValue(publishedAsset);
    mutateAssetVersionMock.mockResolvedValue({
      asset: publishedAsset,
      changed: false,
      release_version: null,
    });
    renderDetail();

    await user.click(await screen.findByRole('button', { name: '发布 v1' }));
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('max_context_tokens')).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: '确认发布' }));

    expect(await screen.findByText(/本次未创建新的资产版本或 release/)).toBeInTheDocument();
    expect(screen.queryByText(/后端返回 release_version/)).not.toBeInTheDocument();
    expect(mutateAssetVersionMock).toHaveBeenCalledWith(
      'model',
      draftAsset.id,
      'publish',
      1,
    );
  });

  it('renders NotFound for an invalid asset kind without querying the API', async () => {
    renderDetail('unknown', 'asset-1');

    expect(await screen.findByText('页面不存在')).toBeInTheDocument();
    expect(getAssetMock).not.toHaveBeenCalled();
  });
});
