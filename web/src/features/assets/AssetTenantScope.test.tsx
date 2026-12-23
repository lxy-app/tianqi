import { fireEvent, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../../test/render';
import { SessionContext } from '../auth/session-context';
import type { Session } from '../auth/types';
import { listGroups } from '../governance/api';
import { AssetFormModal } from './AssetFormModal';
import type { AssetFormModalProps } from './AssetFormModal';
import { createAsset, listAssets, updateAsset } from './api';
import {
  allModelsQueryKey,
  assetListQueryKey,
  enabledAssetsQueryKey,
  enabledChannelOptionsQueryKey,
} from './queries';
import type { Asset, AssetMutationResponse } from './types';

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

const createAssetMock = vi.mocked(createAsset);
const updateAssetMock = vi.mocked(updateAsset);
const listAssetsMock = vi.mocked(listAssets);
const listGroupsMock = vi.mocked(listGroups);

const TENANT_B_ID = 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb';

function session(): Session {
  return {
    user: {
      id: 'admin-1',
      subject: 'admin-sub',
      email: 'admin@example.com',
      display_name: 'Admin',
      status: 'active',
      roles: ['platform_admin'],
      last_login_at: null,
    },
    expires_at: '2026-12-24T00:00:00Z',
  };
}

const defaultPricing = {
  currency: 'CNY' as const,
  input_micros_per_million_tokens: 2_000_000,
  output_micros_per_million_tokens: 8_000_000,
  cache_creation_input_micros_per_million_tokens: 0,
  cache_read_input_micros_per_million_tokens: 0,
};

function modelAsset(): Asset {
  return {
    id: 'model-1',
    kind: 'model',
    name: 'existing-model',
    tenant: 'tenant-b',
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T01:00:00Z',
    disabled_at: null,
    definition: {
      display_name: 'Existing',
      max_context_tokens: 8192,
      max_request_bytes: 1024 * 1024,
      pricing: defaultPricing,
    },
  };
}

function mutationResponse(asset: Asset): AssetMutationResponse {
  return { asset, changed: true };
}

function renderModal(overrides: Partial<AssetFormModalProps> = {}) {
  const onClose = vi.fn();
  const onSuccess = vi.fn();
  const result = renderWithProviders(
    <SessionContext.Provider value={session()}>
      <AssetFormModal
        kind="model"
        open
        mode="create"
        onClose={onClose}
        onSuccess={onSuccess}
        {...overrides}
      />
    </SessionContext.Provider>,
  );
  return { ...result, onClose, onSuccess };
}

describe('AssetFormModal tenant scope', () => {
  beforeEach(() => {
    createAssetMock.mockReset();
    updateAssetMock.mockReset();
    listAssetsMock.mockReset();
    listGroupsMock.mockReset();
    listAssetsMock.mockResolvedValue({
      items: [],
      page: 1,
      page_size: 100,
      total: 0,
    });
    listGroupsMock.mockResolvedValue({ items: [] });
    createAssetMock.mockResolvedValue(mutationResponse(modelAsset()));
    updateAssetMock.mockResolvedValue(mutationResponse(modelAsset()));
  });

  it('writes tenant_id into create body for the selected scope and omits it by default', async () => {
    const { onSuccess } = renderModal({ tenantId: TENANT_B_ID });

    fireEvent.change(screen.getByLabelText('模型 ID'), {
      target: { value: 'tenant-b-model' },
    });
    fireEvent.change(screen.getByLabelText('最大上下文 Token 数'), {
      target: { value: '8192' },
    });
    fireEvent.change(screen.getByLabelText('输入单价（每百万 Token）'), {
      target: { value: '2' },
    });
    fireEvent.change(screen.getByLabelText('输出单价（每百万 Token）'), {
      target: { value: '8' },
    });
    fireEvent.click(screen.getByRole('button', { name: '保存并生效' }));

    await waitFor(() => expect(onSuccess).toHaveBeenCalled());
    expect(createAssetMock).toHaveBeenCalledTimes(1);
    expect(createAssetMock.mock.calls[0]?.[0]).toBe('model');
    expect(createAssetMock.mock.calls[0]?.[1]).toMatchObject({
      name: 'tenant-b-model',
      tenant_id: TENANT_B_ID,
    });
  });

  it('omits tenant_id in default create body and never sends tenant_id on edit', async () => {
    const first = renderModal({ tenantId: undefined });
    fireEvent.change(screen.getByLabelText('模型 ID'), {
      target: { value: 'default-model' },
    });
    fireEvent.change(screen.getByLabelText('最大上下文 Token 数'), {
      target: { value: '8192' },
    });
    fireEvent.change(screen.getByLabelText('输入单价（每百万 Token）'), {
      target: { value: '2' },
    });
    fireEvent.change(screen.getByLabelText('输出单价（每百万 Token）'), {
      target: { value: '8' },
    });
    fireEvent.click(screen.getByRole('button', { name: '保存并生效' }));
    await waitFor(() => expect(first.onSuccess).toHaveBeenCalled());
    expect(createAssetMock.mock.calls[0]?.[1]).not.toHaveProperty('tenant_id');

    first.unmount();
    createAssetMock.mockClear();
    updateAssetMock.mockClear();

    const edit = renderModal({
      mode: 'edit',
      asset: modelAsset(),
      tenantId: TENANT_B_ID,
    });
    fireEvent.click(screen.getByRole('button', { name: '保存并生效' }));
    await waitFor(() => expect(edit.onSuccess).toHaveBeenCalled());
    expect(updateAssetMock).toHaveBeenCalledTimes(1);
    expect(updateAssetMock.mock.calls[0]?.[0]).toBe('model');
    expect(updateAssetMock.mock.calls[0]?.[2]).not.toHaveProperty('tenant_id');
    expect(createAssetMock).not.toHaveBeenCalled();
  });
});

describe('asset query keys include tenant_id', () => {
  it('separates list and option caches by tenant_id', () => {
    const defaultList = assetListQueryKey('model', { page: 1, page_size: 20 });
    const scopedList = assetListQueryKey('model', {
      page: 1,
      page_size: 20,
      tenant_id: TENANT_B_ID,
    });
    expect(defaultList).not.toEqual(scopedList);
    expect(JSON.stringify(defaultList)).toContain('tenant_id');
    expect(JSON.stringify(scopedList)).toContain(TENANT_B_ID);

    expect(enabledAssetsQueryKey('model', TENANT_B_ID)).not.toEqual(
      enabledAssetsQueryKey('model', 'another-tenant'),
    );
    expect(enabledAssetsQueryKey('model', TENANT_B_ID)).not.toEqual(
      enabledAssetsQueryKey('model'),
    );
    expect(allModelsQueryKey(TENANT_B_ID)).not.toEqual(allModelsQueryKey());
    expect(enabledChannelOptionsQueryKey(TENANT_B_ID)).not.toEqual(
      enabledChannelOptionsQueryKey('another-tenant'),
    );
  });
});
