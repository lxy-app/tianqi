import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../../test/render';
import { AssetFormModal } from './AssetFormModal';
import type { AssetFormModalProps } from './AssetFormModal';
import {
  createAsset,
  discoverProviderModels,
  getAsset,
  listAssets,
  updateAsset,
} from './api';
import type {
  Asset,
  AssetDefinition,
  AssetKind,
  AssetListResponse,
  AssetMutationResponse,
  AssetSummary,
  ModelDiscoveryResponse,
} from './types';

vi.mock('./api', () => ({
  createAsset: vi.fn(),
  updateAsset: vi.fn(),
  discoverProviderModels: vi.fn(),
  listAssets: vi.fn(),
  getAsset: vi.fn(),
  getAssetSnapshot: vi.fn(),
}));

vi.setConfig({ testTimeout: 15_000 });

const createAssetMock = vi.mocked(createAsset);
const updateAssetMock = vi.mocked(updateAsset);
const discoverProviderModelsMock = vi.mocked(discoverProviderModels);
const listAssetsMock = vi.mocked(listAssets);
const getAssetMock = vi.mocked(getAsset);

function asset(kind: AssetKind, definition: AssetDefinition): Asset {
  return {
    id: `${kind}-1`,
    kind,
    name: `Existing ${kind}`,
    tenant: 'default',
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T01:00:00Z',
    disabled_at: null,
    definition,
  };
}

const modelMutation: AssetMutationResponse = {
  asset: asset('model', {
    capabilities: ['text_chat'],
    max_context_tokens: 8192,
    max_request_bytes: 1024,
  }),
  changed: true,
};

function summary(
  kind: AssetKind,
  id: string,
  name: string,
  overrides: Partial<AssetSummary> = {},
): AssetSummary {
  return {
    id,
    kind,
    name,
    status: 'enabled',
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T01:00:00Z',
    disabled_at: null,
    ...overrides,
  };
}

function listResponse(items: AssetSummary[]): AssetListResponse {
  return { items, page: 1, page_size: 100, total: items.length };
}

function providerAsset(id: string, name: string): Asset {
  return {
    ...asset('provider', {
      protocol: 'anthropic_messages',
      base_url: 'https://provider.example.com',
      display_name: name,
      models: [
        {
          provider_model_id: `${id}-model`,
          upstream_model: `${id}-upstream`,
          display_name: `${name} Upstream`,
          max_context_tokens: 32_000,
          max_output_tokens: 8_000,
          input_modalities: ['text'],
          reasoning: null,
          position: 0,
        },
      ],
    }),
    id,
    name,
    credential: {
      configured: true,
      origin: 'https://provider.example.com',
      updated_at: '2026-12-12T01:00:00Z',
    },
  };
}

function renderModal(overrides: Partial<AssetFormModalProps> = {}) {
  const onClose = vi.fn();
  const onSuccess = vi.fn();
  const result = renderWithProviders(
    <AssetFormModal
      kind="model"
      open
      mode="create"
      onClose={onClose}
      onSuccess={onSuccess}
      {...overrides}
    />,
  );
  return { ...result, onClose, onSuccess };
}

function renderExistingProvider(provider: Asset) {
  return renderModal({
    kind: 'provider',
    mode: 'edit',
    asset: provider,
  });
}

async function findDiscoveryDialog() {
  const title = await screen.findByText('选择可用模型');
  const dialog = title.closest('[role="dialog"]');
  if (!(dialog instanceof HTMLElement)) {
    throw new Error('Expected the model discovery dialog to be open.');
  }
  return dialog;
}

async function selectOption(
  user: ReturnType<typeof userEvent.setup>,
  label: string,
  option: string,
) {
  await user.click(screen.getByLabelText(label));
  const matches = await screen.findAllByText(option);
  await user.click(matches[matches.length - 1]);
}

async function selectProviderModel(
  user: ReturnType<typeof userEvent.setup>,
  index: number,
  providerName: string,
) {
  const label = `候选上游模型 ${index}`;
  await vi.waitFor(() =>
    expect(screen.getByLabelText(label)).not.toBeDisabled(),
  );
  await selectOption(
    user,
    label,
    `${providerName} Upstream（${providerName.toLowerCase().replace(' ', '-')}-upstream）`,
  );
}

async function fillValidModel(
  user: ReturnType<typeof userEvent.setup>,
  name = 'deep-model',
) {
  await user.type(screen.getByLabelText('名称'), name);
  await user.type(screen.getByLabelText('最大上下文 Token 数'), '8192');
  await user.type(screen.getByLabelText('最大请求字节数'), '1024');
}

describe('AssetFormModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    discoverProviderModelsMock.mockReset();
    createAssetMock.mockResolvedValue(modelMutation);
    updateAssetMock.mockResolvedValue(modelMutation);
    listAssetsMock.mockImplementation(async () => listResponse([]));
    getAssetMock.mockReset();
    getAssetMock.mockImplementation(async (_kind, id) => {
      const name = id === 'provider-b' ? 'Provider B' : 'Provider A';
      return providerAsset(id, name);
    });
  });

  it('validates positive integers and the 4 MiB request limit before creating a model', async () => {
    const user = userEvent.setup();
    renderModal();
    await user.type(screen.getByLabelText('名称'), 'invalid-model');
    await user.type(screen.getByLabelText('最大上下文 Token 数'), '0');
    await user.type(screen.getByLabelText('最大请求字节数'), '4194305');

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(
      await screen.findByText('最大上下文 Token 数必须为正整数。'),
    ).toBeInTheDocument();
    expect(
      screen.getByText('最大请求字节数不能超过 4194304。'),
    ).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();

    await user.clear(screen.getByLabelText('最大上下文 Token 数'));
    await user.type(screen.getByLabelText('最大上下文 Token 数'), '1.5');
    await user.clear(screen.getByLabelText('最大请求字节数'));
    await user.type(screen.getByLabelText('最大请求字节数'), '1024');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(
      await screen.findByText('最大上下文 Token 数必须为正整数。'),
    ).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();
  });

  it('creates a model with the fixed capability and exact numeric request body', async () => {
    const user = userEvent.setup();
    const { onClose, onSuccess } = renderModal();
    await fillValidModel(user, '  deep-model  ');

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledWith(modelMutation));
    expect(createAssetMock).toHaveBeenCalledWith('model', {
      name: 'deep-model',
      capabilities: ['text_chat'],
      max_context_tokens: 8192,
      max_request_bytes: 1024,
    });
    expect(updateAssetMock).not.toHaveBeenCalled();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('edits an existing model with its current definition and no version fields', async () => {
    const user = userEvent.setup();
    const existing = asset('model', {
      capabilities: ['text_chat'],
      max_context_tokens: 32_768,
      max_request_bytes: 65_536,
    });
    const { onSuccess } = renderModal({
      mode: 'edit',
      asset: existing,
    });

    expect(screen.getByLabelText('名称')).toHaveDisplayValue('Existing model');
    expect(screen.getByLabelText('最大上下文 Token 数')).toHaveDisplayValue(
      '32768',
    );
    expect(screen.getByLabelText('最大请求字节数')).toHaveDisplayValue('65536');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(updateAssetMock).toHaveBeenCalledWith('model', 'model-1', {
      capabilities: ['text_chat'],
      max_context_tokens: 32_768,
      max_request_bytes: 65_536,
    });
    const body = updateAssetMock.mock.calls[0][2];
    expect(body).not.toHaveProperty('name');
    expect(body).not.toHaveProperty('version');
    expect(body).not.toHaveProperty('source_state');
  });

  it('edits a provider with a write-only API Key field that is never prefilled', async () => {
    const user = userEvent.setup();
    const storageSpy = vi.spyOn(Storage.prototype, 'setItem');
    const provider = {
      ...asset('provider', {
        protocol: 'anthropic_messages',
        base_url: 'https://provider.example.com',
        display_name: 'Provider Display',
        models: [],
      }),
      credential: {
        configured: true,
        origin: 'https://provider.example.com',
        updated_at: '2026-12-12T01:00:00Z',
      },
    };
    const { onSuccess } = renderModal({
      kind: 'provider',
      mode: 'edit',
      asset: provider,
    });

    expect(screen.getByLabelText('固定 Base URL')).toHaveDisplayValue(
      'https://provider.example.com',
    );
    const apiKeyInput = screen.getByLabelText('API Key');
    expect(apiKeyInput).toHaveValue('');
    expect(apiKeyInput).toHaveAttribute('type', 'password');
    expect(
      screen.getByText(/API Key 已配置/),
    ).toBeInTheDocument();

    await user.clear(screen.getByLabelText('固定 Base URL'));
    await user.type(
      screen.getByLabelText('固定 Base URL'),
      'https://new-provider.example.com',
    );
    await user.type(apiKeyInput, 'sk-rotated-key');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(updateAssetMock).toHaveBeenCalledWith('provider', 'provider-1', {
      protocol: 'anthropic_messages',
      base_url: 'https://new-provider.example.com',
      api_key: 'sk-rotated-key',
      display_name: 'Provider Display',
      models: [],
    });
    expect(storageSpy).not.toHaveBeenCalled();
    storageSpy.mockRestore();
  });

  it('disables discovery for a new Provider and explains that the connection must be saved first', async () => {
    const user = userEvent.setup();
    renderModal({ kind: 'provider' });

    const discoverButton = screen.getByRole('button', { name: '获取可用模型' });
    expect(discoverButton).toBeDisabled();
    await user.hover(discoverButton);
    expect(
      await screen.findByText(
        '请先保存并生效 Provider 连接，再从编辑表单发现模型。',
      ),
    ).toBeInTheDocument();

    await user.click(discoverButton);
    expect(discoverProviderModelsMock).not.toHaveBeenCalled();
  });

  it('discovers a model from the unchanged saved connection and saves its prefilled fields', async () => {
    const user = userEvent.setup();
    const provider = providerAsset('provider-discovery', 'Provider Discovery');
    discoverProviderModelsMock.mockResolvedValue({
      provider_id: provider.id,
      protocol: 'anthropic_messages',
      items: [
        {
          upstream_model: 'discovered-chat',
          display_name: 'Discovered Chat',
          max_context_tokens: 128_000,
          max_output_tokens: 16_000,
          input_modalities: ['text', 'image'],
          reasoning_levels: [
            { level: 'low', api_value: 'low' },
            { level: 'high', api_value: 'high' },
          ],
        },
      ],
      truncated: false,
      fetched_at: '2026-12-13T03:00:00Z',
    } satisfies ModelDiscoveryResponse);
    const { onSuccess } = renderExistingProvider(provider);

    const discoverButton = screen.getByRole('button', { name: '获取可用模型' });
    expect(discoverButton).toBeEnabled();
    await user.click(discoverButton);
    expect(discoverProviderModelsMock).toHaveBeenCalledWith(provider.id);

    const discoveryDialog = await findDiscoveryDialog();
    const discoveredChoice = await within(discoveryDialog).findByRole(
      'checkbox',
      { name: 'discovered-chat' },
    );
    expect(discoveredChoice).not.toBeChecked();
    expect(
      within(discoveryDialog).getByText('Discovered Chat'),
    ).toBeInTheDocument();
    expect(
      within(discoveryDialog).getByText(/上下文 128,000 · 最大输出 16,000/),
    ).toBeInTheDocument();
    expect(
      within(discoveryDialog).getByText(/文本 \+ 图片 · 推理 low \/ high/),
    ).toBeInTheDocument();

    await user.click(discoveredChoice);
    await user.click(
      within(discoveryDialog).getByRole('button', { name: '更新目录' }),
    );

    expect(updateAssetMock).not.toHaveBeenCalled();
    expect(
      await screen.findByText(
        '目录已更新：新增 1 个、保留 1 个、移除 0 个。请点击“保存并生效”保存到 Provider。',
      ),
    ).toBeInTheDocument();
    expect(screen.getByText('已选 2 个')).toBeInTheDocument();
    const discoveredRow = screen.getByRole('group', { name: '上游模型第 2 行' });
    expect(within(discoveredRow).getByText('discovered-chat')).toBeInTheDocument();
    expect(within(discoveredRow).getByText('Discovered Chat')).toBeInTheDocument();
    expect(within(discoveredRow).getByText('推理已配置')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(discoverProviderModelsMock).toHaveBeenCalledTimes(1);
    expect(createAssetMock).not.toHaveBeenCalled();
    expect(updateAssetMock).toHaveBeenCalledWith('provider', provider.id, {
      display_name: 'Provider Discovery',
      protocol: 'anthropic_messages',
      base_url: 'https://provider.example.com',
      models: [
        {
          provider_model_id: 'provider-discovery-model',
          upstream_model: 'provider-discovery-upstream',
          display_name: 'Provider Discovery Upstream',
          max_context_tokens: 32_000,
          max_output_tokens: 8_000,
          input_modalities: ['text'],
          reasoning: null,
        },
        {
          upstream_model: 'discovered-chat',
          display_name: 'Discovered Chat',
          max_context_tokens: 128_000,
          max_output_tokens: 16_000,
          input_modalities: ['text', 'image'],
          reasoning: {
            levels: [
              { level: 'low', api_value: 'low' },
              { level: 'high', api_value: 'high' },
            ],
          },
        },
      ],
    });
  }, 30_000);

  it('disables discovery after the form connection changes without calling the API', async () => {
    const user = userEvent.setup();
    const provider = providerAsset('provider-changed', 'Provider Changed');
    renderExistingProvider(provider);

    const discoverButton = screen.getByRole('button', { name: '获取可用模型' });
    expect(discoverButton).toBeEnabled();
    await user.type(screen.getByLabelText('固定 Base URL'), '/v2');
    expect(screen.getByLabelText('固定 Base URL')).toHaveValue(
      'https://provider.example.com/v2',
    );
    expect(discoverButton).toBeDisabled();

    await user.hover(discoverButton);
    expect(
      await screen.findByText(
        '连接信息已修改，请先保存并生效，再按新连接发现模型。',
      ),
    ).toBeInTheDocument();
    await user.click(discoverButton);
    expect(discoverProviderModelsMock).not.toHaveBeenCalled();
  });

  it('keeps the existing catalog unchanged when model discovery fails', async () => {
    const user = userEvent.setup();
    const provider = providerAsset('provider-failure', 'Provider Failure');
    discoverProviderModelsMock.mockRejectedValue(
      new Error('Discovery upstream unavailable.'),
    );
    renderExistingProvider(provider);

    expect(screen.getByText('已选 1 个')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '获取可用模型' }));
    expect(discoverProviderModelsMock).toHaveBeenCalledWith(provider.id);

    const discoveryDialog = await findDiscoveryDialog();
    expect(
      await within(discoveryDialog).findByText('模型发现失败'),
    ).toBeInTheDocument();
    expect(
      within(discoveryDialog).getByText('Discovery upstream unavailable.'),
    ).toBeInTheDocument();
    expect(
      within(discoveryDialog).getByRole('button', { name: '更新目录' }),
    ).toBeDisabled();

    await user.click(
      within(discoveryDialog).getByRole('button', { name: '取消' }),
    );

    expect(screen.getByText('已选 1 个')).toBeInTheDocument();
    expect(screen.getByLabelText('上游模型 ID 1')).toHaveValue(
      'provider-failure-upstream',
    );
    expect(screen.getByLabelText('目录显示名 1')).toHaveValue(
      'Provider Failure Upstream',
    );
    expect(screen.getByLabelText('上下文窗口 1')).toHaveDisplayValue('32000');
    expect(screen.getByLabelText('最大输出 token 1')).toHaveDisplayValue('8000');
    expect(screen.queryByText(/目录已更新：/)).not.toBeInTheDocument();
    expect(updateAssetMock).not.toHaveBeenCalled();
  });

  it('validates and submits a manually configured provider model catalog', async () => {
    const user = userEvent.setup();
    const { onSuccess } = renderModal({ kind: 'provider' });
    await user.type(screen.getByLabelText('Provider ID'), 'acme-gateway');
    await user.type(screen.getByLabelText('显示名称'), 'ACME 网关');
    await user.type(
      screen.getByLabelText('固定 Base URL'),
      'https://gateway.example.com/v1',
    );
    await user.type(screen.getByLabelText('API Key'), 'sk-acme');
    await user.click(screen.getByRole('button', { name: '添加模型' }));

    expect(
      screen.queryByText('尚未选择上游模型'),
    ).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '获取可用模型' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      (await screen.findAllByText('请输入上游模型 ID。')).length,
    ).toBeGreaterThan(0);
    expect(screen.getByText('请输入上下文窗口。')).toBeInTheDocument();
    expect(screen.getByText('请输入最大输出 token 数。')).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();

    await user.type(screen.getByLabelText('上游模型 ID 1'), 'k3.1-pro');
    await user.type(screen.getByLabelText('上下文窗口 1'), '32000');
    await user.type(screen.getByLabelText('最大输出 token 1'), '40000');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      (await screen.findAllByText('最大输出不能超过上下文窗口。')).length,
    ).toBeGreaterThan(0);
    expect(createAssetMock).not.toHaveBeenCalled();

    await user.clear(screen.getByLabelText('最大输出 token 1'));
    await user.type(screen.getByLabelText('最大输出 token 1'), '8000');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(createAssetMock).toHaveBeenCalledWith('provider', {
      name: 'acme-gateway',
      display_name: 'ACME 网关',
      protocol: 'openai_compatible',
      base_url: 'https://gateway.example.com/v1',
      api_key: 'sk-acme',
      models: [
        {
          upstream_model: 'k3.1-pro',
          display_name: null,
          max_context_tokens: 32000,
          max_output_tokens: 8000,
          input_modalities: ['text'],
          reasoning: null,
        },
      ],
    });
  }, 30_000);

  it('offers only enabled assets in route selects', async () => {
    const user = userEvent.setup();
    listAssetsMock.mockImplementation(async (kind) => {
      if (kind === 'model') {
        return listResponse([
          summary('model', 'model-available', 'Available Model'),
          summary('model', 'model-disabled', 'Disabled Model', {
            disabled_at: '2026-12-12T02:00:00Z',
            status: 'disabled',
          }),
        ]);
      }
      return listResponse([
        summary('provider', 'provider-a', 'Provider A'),
        summary('provider', 'provider-disabled', 'Disabled Provider', {
          disabled_at: '2026-12-12T02:00:00Z',
          status: 'disabled',
        }),
      ]);
    });
    renderModal({ kind: 'route' });

    await user.click(screen.getByLabelText('已启用的 Model'));
    expect(
      await screen.findByRole('option', { name: 'Available Model' }),
    ).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: 'Disabled Model' })).toBeNull();
    await user.keyboard('{Escape}');

    await user.click(screen.getByLabelText('候选 Provider 1'));
    expect(
      await screen.findByRole('option', { name: 'Provider A' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('option', { name: 'Disabled Provider' }),
    ).toBeNull();
  });

  it('loads later asset pages before presenting route provider options', async () => {
    const user = userEvent.setup();
    listAssetsMock.mockImplementation(async (kind, query) => {
      if (kind === 'model') return listResponse([]);
      if (query.page === 1) {
        return {
          items: [summary('provider', 'provider-first', 'First Provider')],
          page: 1,
          page_size: 100,
          total: 101,
        };
      }
      return {
        items: [summary('provider', 'provider-last', 'Last Provider')],
        page: 2,
        page_size: 100,
        total: 101,
      };
    });
    renderModal({ kind: 'route' });

    await user.click(screen.getByLabelText('候选 Provider 1'));
    expect(
      await screen.findByRole('option', { name: 'Last Provider' }),
    ).toBeInTheDocument();
    expect(
      listAssetsMock.mock.calls.some(([, query]) => query.page === 2),
    ).toBe(true);
  }, 15000);

  it('shows row errors for duplicate providers and invalid route weights', async () => {
    const user = userEvent.setup();
    listAssetsMock.mockImplementation(async (kind) =>
      kind === 'model'
        ? listResponse([summary('model', 'model-a', 'Model A')])
        : listResponse([
            summary('provider', 'provider-a', 'Provider A'),
            summary('provider', 'provider-b', 'Provider B'),
          ]),
    );
    renderModal({ kind: 'route' });
    await user.type(screen.getByLabelText('名称'), 'route-a');
    await selectOption(user, '已启用的 Model', 'Model A');
    expect(
      screen.getByLabelText('已启用的 Model').closest('.ant-select'),
    ).toHaveTextContent('Model A');
    await selectOption(user, '候选 Provider 1', 'Provider A');
    expect(
      screen.getByLabelText('候选 Provider 1').closest('.ant-select'),
    ).toHaveTextContent('Provider A');
    await selectProviderModel(user, 1, 'Provider A');
    await user.type(screen.getByLabelText('候选权重 1'), '10');
    await user.click(screen.getByRole('button', { name: '添加候选 Provider' }));
    await selectOption(user, '候选 Provider 2', 'Provider A');
    await selectProviderModel(user, 2, 'Provider A');
    await user.type(screen.getByLabelText('候选权重 2'), '0');

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(
      await screen.findAllByText('候选 Provider 不能重复。'),
    ).toHaveLength(2);
    expect(screen.getByText('权重必须为正整数。')).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();

    await user.clear(screen.getByLabelText('候选权重 2'));
    await user.type(screen.getByLabelText('候选权重 2'), '1.5');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      await screen.findByText('权重必须为正整数。'),
    ).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();
  }, 30_000);

  it('supports reordering candidates and submits their exact route request order', async () => {
    const user = userEvent.setup();
    listAssetsMock.mockImplementation(async (kind) =>
      kind === 'model'
        ? listResponse([summary('model', 'model-a', 'Model A')])
        : listResponse([
            summary('provider', 'provider-a', 'Provider A'),
            summary('provider', 'provider-b', 'Provider B'),
          ]),
    );
    const { onSuccess } = renderModal({ kind: 'route' });
    await user.type(screen.getByLabelText('名称'), 'route-a');
    await selectOption(user, '已启用的 Model', 'Model A');
    expect(
      screen.getByLabelText('已启用的 Model').closest('.ant-select'),
    ).toHaveTextContent('Model A');
    await selectOption(user, '候选 Provider 1', 'Provider A');
    expect(
      screen.getByLabelText('候选 Provider 1').closest('.ant-select'),
    ).toHaveTextContent('Provider A');
    await selectProviderModel(user, 1, 'Provider A');
    expect(
      screen.getByLabelText('候选上游模型 1').closest('.ant-select'),
    ).toHaveTextContent('Provider A Upstream');
    await user.type(screen.getByLabelText('候选权重 1'), '10');
    await user.click(screen.getByRole('button', { name: '添加候选 Provider' }));
    await selectOption(user, '候选 Provider 2', 'Provider B');
    await selectProviderModel(user, 2, 'Provider B');
    expect(
      screen.getByLabelText('候选上游模型 2').closest('.ant-select'),
    ).toHaveTextContent('Provider B Upstream');
    await user.type(screen.getByLabelText('候选权重 2'), '20');
    await user.click(
      screen.getByRole('button', { name: '下移候选 Provider 1' }),
    );

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(createAssetMock).toHaveBeenCalledWith('route', {
      name: 'route-a',
      model_id: 'model-a',
      candidates: [
        {
          provider_id: 'provider-b',
          provider_model_id: 'provider-b-model',
          weight: 20,
        },
        {
          provider_id: 'provider-a',
          provider_model_id: 'provider-a-model',
          weight: 10,
        },
      ],
    });
  }, 30_000);

  it('keeps the modal and every model input after a mutation failure', async () => {
    const user = userEvent.setup();
    createAssetMock.mockRejectedValue(new Error('Asset store unavailable.'));
    const { onClose, onSuccess } = renderModal();
    await fillValidModel(user);

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(await screen.findByText('Asset store unavailable.')).toBeInTheDocument();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByLabelText('名称')).toHaveDisplayValue('deep-model');
    expect(screen.getByLabelText('最大上下文 Token 数')).toHaveDisplayValue(
      '8192',
    );
    expect(screen.getByLabelText('最大请求字节数')).toHaveDisplayValue('1024');
    expect(onSuccess).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  });

  it('prevents duplicate submissions while the request is pending', async () => {
    const user = userEvent.setup();
    let resolveMutation: ((mutation: AssetMutationResponse) => void) | undefined;
    createAssetMock.mockReturnValue(
      new Promise((resolve) => {
        resolveMutation = resolve;
      }),
    );
    const { onClose, onSuccess } = renderModal();
    await fillValidModel(user);
    const submit = screen.getByRole('button', { name: '保存并生效' });

    await user.click(submit);
    await user.click(submit);
    expect(createAssetMock).toHaveBeenCalledTimes(1);
    expect(onSuccess).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();

    resolveMutation?.(modelMutation);
    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(createAssetMock).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
