import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../shared/api/errors';
import { renderWithProviders } from '../../test/render';
import { SessionContext } from '../auth/session-context';
import type { Role, Session } from '../auth/types';
import { listGroups } from '../governance/api';
import { AssetFormModal } from './AssetFormModal';
import type { AssetFormModalProps } from './AssetFormModal';
import {
  createAsset,
  discoverChannelModels,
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
  ChannelDefinition,
  ChannelModel,
  ModelDiscoveryItem,
  ModelDiscoveryResponse,
  ProviderModel,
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

vi.setConfig({ testTimeout: 30_000 });

const createAssetMock = vi.mocked(createAsset);
const updateAssetMock = vi.mocked(updateAsset);
const discoverChannelModelsMock = vi.mocked(discoverChannelModels);
const listAssetsMock = vi.mocked(listAssets);
const getAssetMock = vi.mocked(getAsset);
const listGroupsMock = vi.mocked(listGroups);

function sessionWithRoles(roles: Role[]): Session {
  return {
    expires_at: '2026-12-13T00:00:00Z',
    user: {
      id: 'user-1',
      subject: 'subject-1',
      email: 'admin@example.com',
      display_name: 'Admin',
      status: 'active',
      roles,
      last_login_at: null,
    },
  };
}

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

const defaultPricing = {
  currency: 'CNY' as const,
  input_micros_per_million_tokens: 2_000_000,
  output_micros_per_million_tokens: 8_000_000,
  cache_creation_input_micros_per_million_tokens: 0,
  cache_read_input_micros_per_million_tokens: 0,
};

const modelMutation: AssetMutationResponse = {
  asset: asset('model', {
    display_name: null,
    max_context_tokens: 8192,
    max_request_bytes: 1024,
    pricing: defaultPricing,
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
    tenant: 'default',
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

function providerModel(
  overrides: Partial<ProviderModel> & { provider_model_id: string },
): ProviderModel {
  return {
    upstream_model: `${overrides.provider_model_id}-upstream`,
    display_name: `${overrides.provider_model_id} display`,
    max_context_tokens: 32_000,
    max_output_tokens: 8_000,
    input_modalities: ['text'],
    reasoning: null,
    position: 0,
    ...overrides,
  };
}

function providerAsset(id: string, name: string, models?: ProviderModel[]): Asset {
  return {
    ...asset('provider', {
      display_name: name,
      protocol: 'anthropic_messages',
      base_url: 'https://provider.example.com',
      models:
        models ??
        [
          providerModel({
            provider_model_id: `${id}-model`,
            upstream_model: `${id}-upstream`,
            display_name: `${name} Model`,
          }),
        ],
    }),
    id,
    name,
  };
}

function channelModel(
  overrides: Partial<ChannelModel> & { channel_model_id: string },
): ChannelModel {
  return {
    provider_model_id: `${overrides.channel_model_id}-provider-model`,
    upstream_model: `${overrides.channel_model_id}-upstream`,
    disabled: false,
    position: 0,
    ...overrides,
  };
}

function channelAsset(
  id: string,
  name: string,
  providerId: string,
  models: ChannelModel[],
  definitionOverrides: Partial<ChannelDefinition> = {},
): Asset {
  return {
    ...asset('channel', {
      provider_id: providerId,
      account_label: 'team-a',
      plan_label: 'coding-plan',
      models,
      ...definitionOverrides,
    }),
    id,
    name,
  };
}

function discovered(
  upstreamModel: string,
  overrides: Partial<ModelDiscoveryItem> = {},
): ModelDiscoveryItem {
  return {
    upstream_model: upstreamModel,
    display_name: null,
    max_context_tokens: 32_000,
    max_output_tokens: 4096,
    input_modalities: ['text'],
    reasoning_levels: [],
    ...overrides,
  };
}

function discoveryResult(
  channelId: string,
  items: ModelDiscoveryItem[],
): ModelDiscoveryResponse {
  return {
    channel_id: channelId,
    protocol: 'anthropic_messages',
    items,
    truncated: false,
    fetched_at: '2026-12-13T03:00:00Z',
  };
}

function renderModal(
  overrides: Partial<AssetFormModalProps> = {},
  roles: Role[] = ['platform_admin'],
) {
  const onClose = vi.fn();
  const onSuccess = vi.fn();
  const result = renderWithProviders(
    <SessionContext.Provider value={sessionWithRoles(roles)}>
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

function renderExistingProvider(provider: Asset) {
  return renderModal({
    kind: 'provider',
    mode: 'edit',
    asset: provider,
  });
}

function renderExistingChannel(channel: Asset) {
  return renderModal({
    kind: 'channel',
    mode: 'edit',
    asset: channel,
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

async function chooseOption(
  user: ReturnType<typeof userEvent.setup>,
  option: string,
) {
  const matches = await screen.findAllByText(option);
  await user.click(matches[matches.length - 1]);
}

async function selectOption(
  user: ReturnType<typeof userEvent.setup>,
  label: string,
  option: string,
) {
  await user.click(screen.getByLabelText(label));
  await chooseOption(user, option);
}

async function fillValidModel(
  user: ReturnType<typeof userEvent.setup>,
  name = 'deep-model',
) {
  await user.type(screen.getByLabelText('模型 ID'), name);
  await user.type(screen.getByLabelText('最大上下文 Token 数'), '8192');
  await user.type(screen.getByLabelText('输入单价（每百万 Token）'), '2');
  await user.type(screen.getByLabelText('输出单价（每百万 Token）'), '8');
}

async function waitForEnabled(label: string) {
  await vi.waitFor(
    () => expect(screen.getByLabelText(label)).not.toBeDisabled(),
    { timeout: 10_000 },
  );
}

function setupRouteAssetMocks() {
  const providerSummaries = [
    summary('provider', 'provider-a', 'Provider A'),
    summary('provider', 'provider-b', 'Provider B'),
    summary('provider', 'provider-disabled', 'Disabled Provider', {
      disabled_at: '2026-12-12T02:00:00Z',
      status: 'disabled',
    }),
  ];
  const channelDetails = new Map<string, Asset>([
    [
      'channel-a',
      channelAsset('channel-a', 'Channel A', 'provider-a', [
        channelModel({
          channel_model_id: 'channel-model-a',
          provider_model_id: 'provider-a-model',
          upstream_model: 'upstream-a',
          position: 0,
        }),
        channelModel({
          channel_model_id: 'channel-model-a-disabled',
          provider_model_id: 'provider-a-model-2',
          upstream_model: 'upstream-disabled',
          disabled: true,
          position: 1,
        }),
      ]),
    ],
    [
      'channel-b',
      channelAsset('channel-b', 'Channel B', 'provider-b', [
        channelModel({
          channel_model_id: 'channel-model-b',
          provider_model_id: 'provider-b-model',
          upstream_model: 'upstream-b',
          position: 0,
        }),
      ]),
    ],
    [
      'channel-disabled',
      {
        ...channelAsset('channel-disabled', 'Disabled Channel', 'provider-a', [
          channelModel({
            channel_model_id: 'channel-model-disabled',
            provider_model_id: 'provider-a-model',
            upstream_model: 'upstream-disabled-channel',
            position: 0,
          }),
        ]),
        disabled_at: '2026-12-12T02:00:00Z',
      },
    ],
  ]);
  const channelSummaries = [
    summary('channel', 'channel-a', 'Channel A'),
    summary('channel', 'channel-b', 'Channel B'),
    summary('channel', 'channel-disabled', 'Disabled Channel', {
      disabled_at: '2026-12-12T02:00:00Z',
      status: 'disabled',
    }),
  ];

  listAssetsMock.mockImplementation(async (kind) => {
    if (kind === 'model') {
      return listResponse([summary('model', 'model-a', 'Model A')]);
    }
    if (kind === 'provider') return listResponse(providerSummaries);
    if (kind === 'channel') return listResponse(channelSummaries);
    return listResponse([]);
  });
  getAssetMock.mockImplementation(async (kind, id) => {
    if (kind === 'channel') {
      const channel = channelDetails.get(id);
      if (channel) return channel;
    }
    throw new Error(`Unexpected getAsset ${kind}/${id}`);
  });
}

describe('AssetFormModal', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    createAssetMock.mockReset();
    updateAssetMock.mockReset();
    discoverChannelModelsMock.mockReset();
    listAssetsMock.mockReset();
    getAssetMock.mockReset();
    createAssetMock.mockResolvedValue(modelMutation);
    updateAssetMock.mockResolvedValue(modelMutation);
    listAssetsMock.mockImplementation(async () => listResponse([]));
    getAssetMock.mockImplementation(async (kind, id) => {
      if (kind === 'provider') {
        return providerAsset(id, id === 'provider-b' ? 'Provider B' : 'Provider A');
      }
      if (kind === 'channel') {
        return channelAsset(id, id, 'provider-a', []);
      }
      throw new Error(`Unexpected getAsset ${kind}/${id}`);
    });
    listGroupsMock.mockReset();
    listGroupsMock.mockResolvedValue({ items: [] });
  });

  it('validates positive integer context tokens before creating a model', async () => {
    const user = userEvent.setup();
    renderModal();
    await user.type(screen.getByLabelText('模型 ID'), 'invalid-model');
    await user.type(screen.getByLabelText('最大上下文 Token 数'), '0');

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(
      await screen.findByText('最大上下文 Token 数必须为正整数。'),
    ).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();

    await user.clear(screen.getByLabelText('最大上下文 Token 数'));
    await user.type(screen.getByLabelText('最大上下文 Token 数'), '1.5');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(
      await screen.findByText('最大上下文 Token 数必须为正整数。'),
    ).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();
  });

  it('validates required, format, and u32 bounds for friendly model context input', async () => {
    const user = userEvent.setup();
    const { onSuccess } = renderModal();
    const input = screen.getByLabelText('最大上下文 Token 数');
    expect(input).toHaveAttribute('placeholder', '例如 1M');
    expect(
      screen.getByText(
        '支持十进制整数或 K/M 后缀（1K=1024，1M=1048576），例如 1M / 128K。',
      ),
    ).toBeInTheDocument();

    await user.type(screen.getByLabelText('模型 ID'), 'friendly-context');
    await user.type(screen.getByLabelText('输入单价（每百万 Token）'), '2');
    await user.type(screen.getByLabelText('输出单价（每百万 Token）'), '8');

    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      await screen.findByText('请输入最大上下文 Token 数。'),
    ).toBeInTheDocument();

    await user.type(input, '1G');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      await screen.findByText('最大上下文 Token 数必须为正整数。'),
    ).toBeInTheDocument();

    await user.clear(input);
    await user.type(input, '4096M');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      await screen.findByText('最大上下文 Token 数不能超过 4294967295。'),
    ).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();

    await user.clear(input);
    await user.type(input, ' 1M ');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(createAssetMock).toHaveBeenCalledWith(
      'model',
      expect.objectContaining({ max_context_tokens: 1_048_576 }),
    );
  });

  it('creates a model with its ID, display name, and exact numeric request body', async () => {
    const user = userEvent.setup();
    const { onClose, onSuccess } = renderModal();
    expect(screen.queryByLabelText('最大请求字节数')).not.toBeInTheDocument();
    await fillValidModel(user, '  deep-model  ');
    await user.type(screen.getByLabelText('模型名称'), '  Deep Model  ');

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledWith(modelMutation));
    expect(createAssetMock).toHaveBeenCalledWith('model', {
      name: 'deep-model',
      display_name: 'Deep Model',
      max_context_tokens: 8192,
      max_request_bytes: 4_194_304,
      pricing: defaultPricing,
    });
    expect(updateAssetMock).not.toHaveBeenCalled();
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('requires a positive output price before creating a model', async () => {
    const user = userEvent.setup();
    renderModal();
    await fillValidModel(user);
    const output = screen.getByLabelText('输出单价（每百万 Token）');
    await user.clear(output);
    await user.type(output, '0');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(
      await screen.findByText('输出单价必须大于 0。'),
    ).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();
  });

  it('edits an existing model with its current ID, display name, and no version fields', async () => {
    const user = userEvent.setup();
    const existing = {
      ...asset('model', {
        display_name: 'Existing Model',
        max_context_tokens: 32_768,
        max_request_bytes: 65_536,
        pricing: defaultPricing,
      }),
      name: 'existing-model',
    };
    const { onSuccess } = renderModal({
      mode: 'edit',
      asset: existing,
    });

    expect(screen.getByLabelText('模型 ID')).toHaveDisplayValue('existing-model');
    expect(screen.getByLabelText('模型名称')).toHaveDisplayValue('Existing Model');
    expect(screen.getByLabelText('最大上下文 Token 数')).toHaveDisplayValue(
      '32768',
    );
    expect(screen.queryByLabelText('最大请求字节数')).not.toBeInTheDocument();
    expect(screen.getByLabelText('输入单价（每百万 Token）')).toHaveDisplayValue(
      '2',
    );
    expect(screen.getByLabelText('输出单价（每百万 Token）')).toHaveDisplayValue(
      '8',
    );
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(updateAssetMock).toHaveBeenCalledWith('model', 'model-1', {
      name: 'existing-model',
      display_name: 'Existing Model',
      max_context_tokens: 32_768,
      max_request_bytes: 4_194_304,
      pricing: defaultPricing,
    });
    const body = updateAssetMock.mock.calls[0][2];
    expect(body).not.toHaveProperty('version');
    expect(body).not.toHaveProperty('source_state');
    expect(body).not.toHaveProperty('capabilities');
  });

  it('renames a model in edit mode and rejects IDs outside the logical model pattern', async () => {
    const user = userEvent.setup();
    const existing = {
      ...asset('model', {
        display_name: null,
        max_context_tokens: 32_768,
        max_request_bytes: 65_536,
        pricing: defaultPricing,
      }),
      name: 'existing-model',
    };
    renderModal({ mode: 'edit', asset: existing });

    const idInput = screen.getByLabelText('模型 ID');
    expect(idInput).toBeEnabled();
    await user.clear(idInput);
    await user.type(idInput, 'Renamed Model');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(
      await screen.findByText(
        '模型 ID 必须以小写字母开头，只能包含小写字母、数字、点、下划线和连字符，最长 64 个字符。',
      ),
    ).toBeInTheDocument();
    expect(updateAssetMock).not.toHaveBeenCalled();

    await user.clear(idInput);
    await user.type(idInput, 'renamed-model');
    await user.type(screen.getByLabelText('模型名称'), 'Renamed Model');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(updateAssetMock).toHaveBeenCalledTimes(1));
    expect(updateAssetMock).toHaveBeenCalledWith('model', 'model-1', {
      name: 'renamed-model',
      display_name: 'Renamed Model',
      max_context_tokens: 32_768,
      max_request_bytes: 4_194_304,
      pricing: defaultPricing,
    });
  });

  it('requires a fixed Base URL before creating a provider', async () => {
    const user = userEvent.setup();
    renderModal({ kind: 'provider' });

    await user.type(screen.getByLabelText('Provider ID'), 'acme-gateway');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(
      await screen.findByText('请输入固定 Base URL。'),
    ).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();
  });

  it('creates a provider with connection and model catalog fields', async () => {
    const user = userEvent.setup();
    const { onSuccess } = renderModal({ kind: 'provider' });

    expect(screen.queryByLabelText('API Key')).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '获取可用模型' }),
    ).not.toBeInTheDocument();

    await user.type(screen.getByLabelText('Provider ID'), 'acme-gateway');
    await user.type(screen.getByLabelText('显示名称'), 'ACME 网关');
    await selectOption(
      user,
      '协议',
      'Anthropic Messages（原生协议调用）',
    );
    await user.type(
      screen.getByLabelText('固定 Base URL'),
      'https://provider.example.com',
    );
    await user.click(screen.getByRole('button', { name: '添加模型' }));
    await user.type(screen.getByLabelText('上游模型 ID 1'), 'k3.1-pro');
    const contextInput = screen.getByLabelText('上下文窗口 1');
    const outputInput = screen.getByLabelText('最大输出 token 1');
    expect(contextInput).toHaveAttribute('placeholder', '例如 1M');
    expect(outputInput).toHaveAttribute('placeholder', '例如 128K');
    expect(
      screen.getAllByText(
        '支持十进制整数或 K/M 后缀（1K=1024，1M=1048576），例如 1M / 128K。',
      ),
    ).toHaveLength(2);
    await user.type(contextInput, '1M');
    await user.type(outputInput, '128K');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(createAssetMock).toHaveBeenCalledWith('provider', {
      name: 'acme-gateway',
      display_name: 'ACME 网关',
      protocol: 'anthropic_messages',
      base_url: 'https://provider.example.com',
      models: [
        {
          upstream_model: 'k3.1-pro',
          display_name: null,
          max_context_tokens: 1_048_576,
          max_output_tokens: 131_072,
          input_modalities: ['text'],
          reasoning: null,
        },
      ],
    });
    const body = createAssetMock.mock.calls[0][1];
    expect(body).not.toHaveProperty('api_key');
  }, 30_000);

  it('validates provider catalog token formats, u32 limits, and output bounds', async () => {
    const user = userEvent.setup();
    renderModal({ kind: 'provider' });

    await user.type(screen.getByLabelText('Provider ID'), 'token-bounds');
    await user.type(
      screen.getByLabelText('固定 Base URL'),
      'https://provider.example.com',
    );
    await user.click(screen.getByRole('button', { name: '添加模型' }));
    await user.type(screen.getByLabelText('上游模型 ID 1'), 'bounded-model');

    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      (await screen.findAllByText('请输入上下文窗口。')).length,
    ).toBeGreaterThan(0);
    expect(
      (await screen.findAllByText('请输入最大输出 token 数。')).length,
    ).toBeGreaterThan(0);

    const contextInput = screen.getByLabelText('上下文窗口 1');
    const outputInput = screen.getByLabelText('最大输出 token 1');
    await user.type(contextInput, '128K');
    await user.type(outputInput, '1M');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      (await screen.findAllByText('最大输出不能超过上下文窗口。')).length,
    ).toBeGreaterThan(0);

    await user.clear(outputInput);
    await user.type(outputInput, '4096M');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      (await screen.findAllByText('最大输出不能超过 4294967295。')).length,
    ).toBeGreaterThan(0);

    await user.clear(contextInput);
    await user.type(contextInput, '1.5M');
    await user.clear(outputInput);
    await user.type(outputInput, '1K');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      (await screen.findAllByText('上下文窗口必须为正整数。')).length,
    ).toBeGreaterThan(0);
    expect(createAssetMock).not.toHaveBeenCalled();
  }, 30_000);

  it('edits provider connection without requesting or displaying credentials', async () => {
    const user = userEvent.setup();
    const existing = providerAsset('provider-1', 'Existing Provider', [
      providerModel({
        provider_model_id: 'provider-model-1',
        upstream_model: 'upstream-chat',
        display_name: 'Upstream Chat',
      }),
    ]);
    const { onSuccess } = renderExistingProvider(existing);

    expect(screen.getByLabelText('显示名称')).toHaveDisplayValue(
      'Existing Provider',
    );
    expect(screen.queryByLabelText('API Key')).not.toBeInTheDocument();
    expect(screen.getByLabelText('固定 Base URL')).toHaveDisplayValue(
      'https://provider.example.com',
    );
    expect(screen.queryByText(/API Key 已配置/)).not.toBeInTheDocument();

    await user.clear(screen.getByLabelText('显示名称'));
    await user.type(screen.getByLabelText('显示名称'), 'Updated Provider');
    await selectOption(
      user,
      '协议',
      'OpenAI Compatible（支持 Messages 转换）',
    );
    await user.clear(screen.getByLabelText('固定 Base URL'));
    await user.type(
      screen.getByLabelText('固定 Base URL'),
      'https://updated.example.com/v1',
    );
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(updateAssetMock).toHaveBeenCalledWith('provider', 'provider-1', {
      display_name: 'Updated Provider',
      protocol: 'openai_compatible',
      base_url: 'https://updated.example.com/v1',
      models: [
        {
          provider_model_id: 'provider-model-1',
          upstream_model: 'upstream-chat',
          display_name: 'Upstream Chat',
          max_context_tokens: 32_000,
          max_output_tokens: 8_000,
          input_modalities: ['text'],
          reasoning: null,
        },
      ],
    });
  });

  it('creates a channel with channel models that omit new channel_model_id values', async () => {
    const user = userEvent.setup();
    listAssetsMock.mockImplementation(async (kind) =>
      kind === 'provider'
        ? listResponse([
            summary('provider', 'provider-a', 'Provider A'),
            summary('provider', 'provider-disabled', 'Disabled Provider', {
              disabled_at: '2026-12-12T02:00:00Z',
              status: 'disabled',
            }),
          ])
        : listResponse([]),
    );
    const { onSuccess } = renderModal({ kind: 'channel' });

    expect(screen.queryByLabelText('API Key')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('协议')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('固定 Base URL')).not.toBeInTheDocument();
    await user.type(screen.getByLabelText('名称'), 'channel-a');
    await user.click(screen.getByLabelText('Provider'));
    expect(
      await screen.findByRole('option', { name: 'Provider A' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('option', { name: 'Disabled Provider' }),
    ).toBeNull();
    await chooseOption(user, 'Provider A');
    await user.type(screen.getByLabelText('账号标签'), 'team-a');
    await user.type(screen.getByLabelText('套餐标签'), 'coding-plan');
    await user.click(screen.getByRole('button', { name: '添加渠道模型' }));
    await waitForEnabled('渠道模型 Provider 模型 1');
    await selectOption(
      user,
      '渠道模型 Provider 模型 1',
      'Provider A Model（provider-a-upstream）',
    );
    expect(screen.getByLabelText('实际上游模型 1')).toHaveValue(
      'provider-a-upstream',
    );
    await user.clear(screen.getByLabelText('实际上游模型 1'));
    await user.type(
      screen.getByLabelText('实际上游模型 1'),
      'provider-a-actual',
    );
    await user.click(
      screen.getByRole('checkbox', { name: '禁用渠道模型 1' }),
    );
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(createAssetMock).toHaveBeenCalledWith('channel', {
      name: 'channel-a',
      provider_id: 'provider-a',
      account_label: 'team-a',
      plan_label: 'coding-plan',
      models: [
        {
          provider_model_id: 'provider-a-model',
          upstream_model: 'provider-a-actual',
          disabled: true,
        },
      ],
    });
    const body = createAssetMock.mock.calls[0][1];
    expect(body).not.toHaveProperty('api_key');
    expect(body).not.toHaveProperty('protocol');
    expect(body).not.toHaveProperty('base_url');
    if ('models' in body) {
      expect(body.models?.[0]).not.toHaveProperty('channel_model_id');
    }
  }, 30_000);

  it('edits a channel while preserving same-Provider model bindings and IDs', async () => {
    const user = userEvent.setup();
    const providerModels = [
      providerModel({
        provider_model_id: 'provider-a-model',
        upstream_model: 'provider-a-upstream',
        display_name: 'Provider A Model 1',
      }),
      providerModel({
        provider_model_id: 'provider-a-model-2',
        upstream_model: 'provider-a-upstream-2',
        display_name: 'Provider A Model 2',
      }),
      providerModel({
        provider_model_id: 'provider-a-model-3',
        upstream_model: 'provider-a-upstream-3',
        display_name: 'Provider A Model 3',
      }),
    ];
    getAssetMock.mockImplementation(async (kind, id) => {
      if (kind === 'provider' && id === 'provider-a') {
        return providerAsset('provider-a', 'Provider A', providerModels);
      }
      throw new Error(`Unexpected getAsset ${kind}/${id}`);
    });
    const existing = channelAsset('channel-1', 'Existing channel', 'provider-a', [
      channelModel({
        channel_model_id: 'channel-model-1',
        provider_model_id: 'provider-a-model',
        upstream_model: 'provider-a-upstream',
        position: 0,
      }),
      channelModel({
        channel_model_id: 'channel-model-2',
        provider_model_id: 'provider-a-model-2',
        upstream_model: 'provider-a-upstream-2',
        position: 1,
      }),
    ]);
    const { onSuccess } = renderExistingChannel(existing);

    expect(screen.getByLabelText('Provider')).not.toBeDisabled();
    await vi.waitFor(() =>
      expect(
        screen.getByLabelText('Provider').closest('.ant-select'),
      ).toHaveTextContent('Provider A'),
    );
    expect(
      screen.getByText(
        '可切换上游服务；所有渠道模型需重选新 Provider 的模型，channel_model_id 保持不变。',
      ),
    ).toBeInTheDocument();
    expect(screen.getByLabelText('渠道模型 Provider 模型 1')).toBeDisabled();
    expect(screen.getByLabelText('渠道模型 Provider 模型 2')).toBeDisabled();
    expect(screen.getAllByText('已保存').length).toBeGreaterThanOrEqual(2);

    await user.clear(screen.getByLabelText('实际上游模型 1'));
    await user.type(
      screen.getByLabelText('实际上游模型 1'),
      'provider-a-upstream-renamed',
    );
    await user.click(
      screen.getByRole('checkbox', { name: '禁用渠道模型 1' }),
    );
    await user.click(screen.getByRole('button', { name: '添加渠道模型' }));
    await waitForEnabled('渠道模型 Provider 模型 3');
    await selectOption(
      user,
      '渠道模型 Provider 模型 3',
      'Provider A Model 3（provider-a-upstream-3）',
    );
    expect(screen.getByLabelText('实际上游模型 3')).toHaveValue(
      'provider-a-upstream-3',
    );
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(updateAssetMock).toHaveBeenCalledWith('channel', 'channel-1', {
      provider_id: 'provider-a',
      account_label: 'team-a',
      plan_label: 'coding-plan',
      models: [
        {
          channel_model_id: 'channel-model-1',
          provider_model_id: 'provider-a-model',
          upstream_model: 'provider-a-upstream-renamed',
          disabled: true,
        },
        {
          channel_model_id: 'channel-model-2',
          provider_model_id: 'provider-a-model-2',
          upstream_model: 'provider-a-upstream-2',
          disabled: false,
        },
        {
          provider_model_id: 'provider-a-model-3',
          upstream_model: 'provider-a-upstream-3',
          disabled: false,
        },
      ],
    });
    const body = updateAssetMock.mock.calls[0][2];
    expect(body).not.toHaveProperty('name');
    expect(body).not.toHaveProperty('protocol');
    expect(body).not.toHaveProperty('base_url');
  }, 30_000);

  it('rebinds saved models to a new Provider without changing channel_model_id values', async () => {
    const user = userEvent.setup();
    const providerAModels = [
      providerModel({
        provider_model_id: 'provider-a-model-1',
        upstream_model: 'provider-a-upstream-1',
        display_name: 'Provider A Model 1',
      }),
      providerModel({
        provider_model_id: 'provider-a-model-2',
        upstream_model: 'provider-a-upstream-2',
        display_name: 'Provider A Model 2',
      }),
    ];
    const providerBModels = [
      providerModel({
        provider_model_id: 'provider-b-model-1',
        upstream_model: 'provider-b-upstream-1',
        display_name: 'Provider B Model 1',
      }),
      providerModel({
        provider_model_id: 'provider-b-model-2',
        upstream_model: 'provider-b-upstream-2',
        display_name: 'Provider B Model 2',
      }),
    ];
    listAssetsMock.mockImplementation(async (kind) =>
      kind === 'provider'
        ? listResponse([
            summary('provider', 'provider-a', 'Provider A'),
            summary('provider', 'provider-b', 'Provider B'),
          ])
        : listResponse([]),
    );
    getAssetMock.mockImplementation(async (kind, id) => {
      if (kind === 'provider' && id === 'provider-a') {
        return providerAsset('provider-a', 'Provider A', providerAModels);
      }
      if (kind === 'provider' && id === 'provider-b') {
        return providerAsset('provider-b', 'Provider B', providerBModels);
      }
      throw new Error(`Unexpected getAsset ${kind}/${id}`);
    });
    const existing = channelAsset('channel-1', 'Existing channel', 'provider-a', [
      channelModel({
        channel_model_id: 'channel-model-1',
        provider_model_id: 'provider-a-model-1',
        upstream_model: 'provider-a-upstream-1',
        disabled: false,
        position: 0,
      }),
      channelModel({
        channel_model_id: 'channel-model-2',
        provider_model_id: 'provider-a-model-2',
        upstream_model: 'provider-a-upstream-2',
        disabled: true,
        position: 1,
      }),
    ]);
    const { onSuccess } = renderExistingChannel(existing);

    await vi.waitFor(() =>
      expect(
        screen.getByLabelText('Provider').closest('.ant-select'),
      ).toHaveTextContent('Provider A'),
    );
    await selectOption(user, 'Provider', 'Provider B');

    expect(
      screen.getByText('切换 Provider 会改变现有路由的实际上游'),
    ).toBeInTheDocument();
    expect(screen.getByLabelText('实际上游模型 1')).toHaveValue('');
    expect(screen.getByLabelText('实际上游模型 2')).toHaveValue('');
    expect(
      screen.getByRole('checkbox', { name: '禁用渠道模型 2' }),
    ).toBeChecked();
    await waitForEnabled('渠道模型 Provider 模型 1');
    expect(screen.getByLabelText('渠道模型 Provider 模型 2')).not.toBeDisabled();

    await selectOption(user, 'Provider', 'Provider A');
    await waitForEnabled('渠道模型 Provider 模型 1');
    expect(screen.getByLabelText('渠道模型 Provider 模型 2')).not.toBeDisabled();
    await selectOption(
      user,
      '渠道模型 Provider 模型 1',
      'Provider A Model 2（provider-a-upstream-2）',
    );
    await selectOption(
      user,
      '渠道模型 Provider 模型 2',
      'Provider A Model 1（provider-a-upstream-1）',
    );
    expect(screen.getByLabelText('渠道模型 Provider 模型 1')).not.toBeDisabled();
    expect(screen.getByLabelText('渠道模型 Provider 模型 2')).not.toBeDisabled();
    await selectOption(user, 'Provider', 'Provider B');
    await waitForEnabled('渠道模型 Provider 模型 1');

    await selectOption(
      user,
      '渠道模型 Provider 模型 1',
      'Provider B Model 1（provider-b-upstream-1）',
    );
    await selectOption(
      user,
      '渠道模型 Provider 模型 2',
      'Provider B Model 2（provider-b-upstream-2）',
    );
    expect(screen.getByLabelText('实际上游模型 1')).toHaveValue(
      'provider-b-upstream-1',
    );
    expect(screen.getByLabelText('实际上游模型 2')).toHaveValue(
      'provider-b-upstream-2',
    );
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(updateAssetMock).toHaveBeenCalledWith('channel', 'channel-1', {
      provider_id: 'provider-b',
      account_label: 'team-a',
      plan_label: 'coding-plan',
      models: [
        {
          channel_model_id: 'channel-model-1',
          provider_model_id: 'provider-b-model-1',
          upstream_model: 'provider-b-upstream-1',
          disabled: false,
        },
        {
          channel_model_id: 'channel-model-2',
          provider_model_id: 'provider-b-model-2',
          upstream_model: 'provider-b-upstream-2',
          disabled: true,
        },
      ],
    });
    const body = updateAssetMock.mock.calls[0][2];
    expect(body).not.toHaveProperty('protocol');
    expect(body).not.toHaveProperty('base_url');
  }, 60_000);
  it('keeps the channel form open and shows backend rejection of a channel model removal', async () => {
    const user = userEvent.setup();
    updateAssetMock.mockRejectedValue(
      new ApiError(
        'channel model is still referenced by an enabled route',
        409,
        'channel_model_in_use',
      ),
    );
    const existing = channelAsset('channel-1', 'Existing channel', 'provider-a', [
      channelModel({
        channel_model_id: 'channel-model-1',
        provider_model_id: 'provider-a-model',
        upstream_model: 'provider-a-upstream',
        position: 0,
      }),
    ]);
    const { onClose, onSuccess } = renderExistingChannel(existing);

    await user.click(
      screen.getByRole('button', { name: '删除渠道模型 1' }),
    );
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(
      await screen.findByText('channel model is still referenced by an enabled route'),
    ).toBeInTheDocument();
    expect(
      screen.getByText('保存失败，输入内容已保留'),
    ).toBeInTheDocument();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(updateAssetMock).toHaveBeenCalledWith('channel', 'channel-1', {
      provider_id: 'provider-a',
      account_label: 'team-a',
      plan_label: 'coding-plan',
      models: [],
    });
    expect(onSuccess).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  }, 30_000);

  it('disables discovery for a new channel and explains that the channel must be saved first', async () => {
    const user = userEvent.setup();
    renderModal({ kind: 'channel' });

    const discoverButton = screen.getByRole('button', { name: '获取可用模型' });
    expect(discoverButton).toBeDisabled();
    await user.hover(discoverButton);
    expect(
      await screen.findByText(
        '请先保存并生效渠道，再从编辑表单发现模型。',
      ),
    ).toBeInTheDocument();

    await user.click(discoverButton);
    expect(discoverChannelModelsMock).not.toHaveBeenCalled();
  });

  it('discovers models through the saved channel and completes missing Provider metadata', async () => {
    const user = userEvent.setup();
    const providerModels = [
      providerModel({
        provider_model_id: 'provider-a-model',
        upstream_model: 'provider-a-upstream',
        display_name: 'Provider A Model',
      }),
      providerModel({
        provider_model_id: 'provider-a-discovered',
        upstream_model: 'discovered-chat',
        display_name: 'Discovered Chat',
      }),
    ];
    getAssetMock.mockImplementation(async (kind, id) => {
      if (kind === 'provider' && id === 'provider-a') {
        return providerAsset('provider-a', 'Provider A', providerModels);
      }
      throw new Error(`Unexpected getAsset ${kind}/${id}`);
    });
    const channel = channelAsset('channel-1', 'Existing channel', 'provider-a', []);
    discoverChannelModelsMock.mockResolvedValue(
      discoveryResult(channel.id, [
        discovered('discovered-chat', { display_name: 'Discovered Chat' }),
        discovered('uncataloged-model', {
          display_name: 'Uncataloged',
          max_context_tokens: null,
        }),
      ]),
    );
    const { onSuccess } = renderExistingChannel(channel);

    const discoverButton = screen.getByRole('button', { name: '获取可用模型' });
    await vi.waitFor(() => expect(discoverButton).toBeEnabled());
    await user.click(discoverButton);
    expect(discoverChannelModelsMock).toHaveBeenCalledWith(channel.id);

    const discoveryDialog = await findDiscoveryDialog();
    const discoveredChoice = await within(discoveryDialog).findByRole(
      'checkbox',
      { name: 'discovered-chat' },
    );
    const uncatalogedChoice = within(discoveryDialog).getByRole('checkbox', {
      name: 'uncataloged-model',
    });
    expect(discoveredChoice).not.toBeChecked();
    await user.click(discoveredChoice);
    await user.click(uncatalogedChoice);
    await user.click(
      within(discoveryDialog).getByRole('button', { name: '更新目录' }),
    );

    expect(updateAssetMock).not.toHaveBeenCalled();
    expect(
      await within(discoveryDialog).findByText(
        '请填写正整数上下文窗口。',
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/目录已更新：/)).not.toBeInTheDocument();

    await user.type(
      within(discoveryDialog).getByLabelText(
        'uncataloged-model 上下文窗口',
      ),
      '32768',
    );
    await user.click(
      within(discoveryDialog).getByRole('button', { name: '更新目录' }),
    );

    expect(
      await screen.findByText(/目录已更新：新增 2 个、保留 0 个、移除 0 个/),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/1 个新模型将在保存时登记到 Provider 目录/),
    ).toBeInTheDocument();
    expect(screen.queryByText(/发现项未加入/)).not.toBeInTheDocument();
    expect(
      screen.getByRole('group', { name: '渠道模型第 1 行' }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('group', { name: '渠道模型第 2 行' }),
    ).toBeInTheDocument();
    expect(screen.getByLabelText('实际上游模型 1')).toHaveValue(
      'discovered-chat',
    );
    expect(screen.getByLabelText('实际上游模型 2')).toHaveValue(
      'uncataloged-model',
    );
    expect(
      screen.getByLabelText('渠道模型 Provider 模型 1').closest('.ant-select'),
    ).toHaveTextContent('Discovered Chat（discovered-chat）');

    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    const body = updateAssetMock.mock.calls[0][2];
    expect(body).toMatchObject({
      provider_id: 'provider-a',
      account_label: 'team-a',
      plan_label: 'coding-plan',
      models: [
        {
          provider_model_id: 'provider-a-discovered',
          upstream_model: 'discovered-chat',
          disabled: false,
        },
        {
          upstream_model: 'uncataloged-model',
          disabled: false,
        },
      ],
      provider_model_additions: [
        {
          upstream_model: 'uncataloged-model',
          max_context_tokens: 32_768,
          max_output_tokens: 4096,
          input_modalities: ['text'],
        },
      ],
    });
    if (!('models' in body) || !('provider_model_additions' in body)) {
      throw new Error('Expected a channel update with Provider additions');
    }
    expect(body.models[1].provider_model_id).toBe(
      body.provider_model_additions?.[0].provider_model_id,
    );
  }, 30_000);

  it('adds a newly discovered Provider model together with the retained channel model', async () => {
    const user = userEvent.setup();
    const flash = providerModel({
      provider_model_id: 'provider-flash',
      upstream_model: 'deepseek-flash',
      display_name: 'DeepSeek Flash',
      max_context_tokens: 1_048_576,
      max_output_tokens: 393_216,
      input_modalities: ['text', 'image'],
    });
    getAssetMock.mockImplementation(async (kind, id) => {
      if (kind === 'provider' && id === 'provider-a') {
        return providerAsset('provider-a', 'DeepSeek', [flash]);
      }
      throw new Error(`Unexpected getAsset ${kind}/${id}`);
    });
    const channel = channelAsset('channel-1', 'my', 'provider-a', [
      channelModel({
        channel_model_id: 'channel-flash',
        provider_model_id: flash.provider_model_id,
        upstream_model: flash.upstream_model,
        position: 0,
      }),
    ]);
    discoverChannelModelsMock.mockResolvedValue(
      discoveryResult(channel.id, [
        discovered('deepseek-flash', {
          display_name: 'DeepSeek-V4.1-Flash',
          max_context_tokens: 1_048_576,
          max_output_tokens: 393_216,
          input_modalities: ['text', 'image'],
        }),
        discovered('deepseek-v4-pro', {
          display_name: 'DeepSeek-V4-Pro',
          max_context_tokens: 1_048_576,
          max_output_tokens: 393_216,
          reasoning_levels: [
            { level: 'low', api_value: 'low' },
            { level: 'high', api_value: 'high' },
            { level: 'max', api_value: 'max' },
          ],
        }),
      ]),
    );
    const { onSuccess } = renderExistingChannel(channel);

    const discoverButton = screen.getByRole('button', { name: '获取可用模型' });
    await vi.waitFor(() => expect(discoverButton).toBeEnabled());
    await user.click(discoverButton);
    const discoveryDialog = await findDiscoveryDialog();
    await user.click(
      within(discoveryDialog).getByRole('checkbox', {
        name: 'deepseek-v4-pro',
      }),
    );
    expect(
      within(discoveryDialog).getByText('已选 2 / 当前结果 2'),
    ).toBeInTheDocument();
    await user.click(
      within(discoveryDialog).getByRole('button', { name: '更新目录' }),
    );

    expect(
      await screen.findByText(/目录已更新：新增 1 个、保留 1 个、移除 0 个/),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/1 个新模型将在保存时登记到 Provider 目录/),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('group', { name: '渠道模型第 2 行' }),
    ).toBeInTheDocument();
    expect(screen.getByLabelText('实际上游模型 2')).toHaveValue(
      'deepseek-v4-pro',
    );

    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    const body = updateAssetMock.mock.calls[0][2];
    expect(body).toMatchObject({
      provider_id: 'provider-a',
      models: [
        {
          channel_model_id: 'channel-flash',
          provider_model_id: 'provider-flash',
          upstream_model: 'deepseek-flash',
          disabled: false,
        },
        {
          upstream_model: 'deepseek-v4-pro',
          disabled: false,
        },
      ],
      provider_model_additions: [
        {
          upstream_model: 'deepseek-v4-pro',
          display_name: 'DeepSeek-V4-Pro',
          max_context_tokens: 1_048_576,
          max_output_tokens: 393_216,
          input_modalities: ['text'],
          reasoning: {
            levels: [
              { level: 'low', api_value: 'low' },
              { level: 'high', api_value: 'high' },
              { level: 'max', api_value: 'max' },
            ],
          },
        },
      ],
    });
    if (!('models' in body) || !('provider_model_additions' in body)) {
      throw new Error('Expected a channel update with Provider additions');
    }
    expect(body.models[1].provider_model_id).toBe(
      body.provider_model_additions?.[0].provider_model_id,
    );
  }, 30_000);

  it('disables discovery after the Provider changes until the channel is saved', async () => {
    const user = userEvent.setup();
    listAssetsMock.mockImplementation(async (kind) =>
      kind === 'provider'
        ? listResponse([
            summary('provider', 'provider-a', 'Provider A'),
            summary('provider', 'provider-b', 'Provider B'),
          ])
        : listResponse([]),
    );
    const channel = channelAsset('channel-1', 'Existing channel', 'provider-a', []);
    renderExistingChannel(channel);

    const discoverButton = screen.getByRole('button', { name: '获取可用模型' });
    await vi.waitFor(() => expect(discoverButton).toBeEnabled());
    await selectOption(user, 'Provider', 'Provider B');
    expect(discoverButton).toBeDisabled();

    await user.hover(discoverButton);
    expect(
      await screen.findByText(
        'Provider 已修改，请先保存并生效，再发现模型。',
      ),
    ).toBeInTheDocument();
    await user.click(discoverButton);
    expect(discoverChannelModelsMock).not.toHaveBeenCalled();
  });

  it('keeps the channel form unchanged when model discovery fails', async () => {
    const user = userEvent.setup();
    const channel = channelAsset('channel-1', 'Existing channel', 'provider-a', []);
    discoverChannelModelsMock.mockRejectedValue(
      new ApiError(
        '需要为渠道配置启用的凭证。',
        400,
        'channel_credential_required',
      ),
    );
    renderExistingChannel(channel);

    const discoverButton = screen.getByRole('button', { name: '获取可用模型' });
    await vi.waitFor(() => expect(discoverButton).toBeEnabled());
    await user.click(discoverButton);
    expect(discoverChannelModelsMock).toHaveBeenCalledWith(channel.id);

    const discoveryDialog = await findDiscoveryDialog();
    expect(
      await within(discoveryDialog).findByText('模型发现失败'),
    ).toBeInTheDocument();
    expect(
      within(discoveryDialog).getByText('需要为渠道配置启用的凭证。'),
    ).toBeInTheDocument();
    expect(
      within(discoveryDialog).getByRole('button', { name: '更新目录' }),
    ).toBeDisabled();
    await user.click(
      within(discoveryDialog).getByRole('button', { name: '取消' }),
    );

    expect(
      screen.queryByText(/目录已更新：/),
    ).not.toBeInTheDocument();
    expect(updateAssetMock).not.toHaveBeenCalled();
  }, 30_000);

  it('cascades Provider to Channel to ChannelModel and submits channel_id and channel_model_id', async () => {
    const user = userEvent.setup();
    setupRouteAssetMocks();
    renderModal({ kind: 'route' });
    await user.type(screen.getByLabelText('名称'), 'route-a');
    await selectOption(user, '已启用的 Model', 'Model A');

    await user.click(screen.getByLabelText('候选 Provider 1'));
    expect(
      await screen.findByRole('option', { name: 'Provider A' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('option', { name: 'Disabled Provider' }),
    ).toBeNull();
    await chooseOption(user, 'Provider A');

    await waitForEnabled('候选渠道 1');
    await user.click(screen.getByLabelText('候选渠道 1'));
    expect(
      await screen.findByRole('option', { name: 'Channel A' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('option', { name: 'Channel B' }),
    ).toBeNull();
    expect(
      screen.queryByRole('option', { name: 'Disabled Channel' }),
    ).toBeNull();
    await chooseOption(user, 'Channel A');

    await waitForEnabled('候选渠道模型 1');
    await user.click(screen.getByLabelText('候选渠道模型 1'));
    expect(
      await screen.findByRole('option', { name: 'upstream-a' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('option', { name: 'upstream-disabled' }),
    ).toBeNull();
    await chooseOption(user, 'upstream-a');
    await user.type(screen.getByLabelText('候选权重 1'), '10');

    await user.click(screen.getByRole('button', { name: '添加候选渠道' }));
    await selectOption(user, '候选 Provider 2', 'Provider B');
    await waitForEnabled('候选渠道 2');
    await selectOption(user, '候选渠道 2', 'Channel B');
    await waitForEnabled('候选渠道模型 2');
    await selectOption(user, '候选渠道模型 2', 'upstream-b');
    await user.type(screen.getByLabelText('候选权重 2'), '20');
    await user.click(
      screen.getByRole('button', { name: '下移候选渠道 1' }),
    );

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(createAssetMock).toHaveBeenCalledTimes(1));
    expect(createAssetMock).toHaveBeenCalledWith('route', {
      name: 'route-a',
      model_id: 'model-a',
      group_id: null,
      priority: null,
      candidates: [
        {
          channel_id: 'channel-b',
          channel_model_id: 'channel-model-b',
          weight: 20,
        },
        {
          channel_id: 'channel-a',
          channel_model_id: 'channel-model-a',
          weight: 10,
        },
      ],
    });
  }, 120_000);

  it('shows row errors for duplicate channels and invalid route weights', async () => {
    const user = userEvent.setup();
    setupRouteAssetMocks();
    renderModal({ kind: 'route' });
    await user.type(screen.getByLabelText('名称'), 'route-a');
    await selectOption(user, '已启用的 Model', 'Model A');
    await selectOption(user, '候选 Provider 1', 'Provider A');
    await waitForEnabled('候选渠道 1');
    await selectOption(user, '候选渠道 1', 'Channel A');
    await waitForEnabled('候选渠道模型 1');
    await selectOption(user, '候选渠道模型 1', 'upstream-a');
    await user.type(screen.getByLabelText('候选权重 1'), '10');
    await user.click(screen.getByRole('button', { name: '添加候选渠道' }));
    await selectOption(user, '候选 Provider 2', 'Provider A');
    await waitForEnabled('候选渠道 2');
    await selectOption(user, '候选渠道 2', 'Channel A');
    await waitForEnabled('候选渠道模型 2');
    await selectOption(user, '候选渠道模型 2', 'upstream-a');
    await user.type(screen.getByLabelText('候选权重 2'), '0');

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(
      await screen.findAllByText('候选渠道不能重复。'),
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
  }, 60_000);

  it('loads later provider pages before presenting route provider options', async () => {
    const user = userEvent.setup();
    listAssetsMock.mockImplementation(async (kind, query) => {
      if (kind === 'model' || kind === 'channel') return listResponse([]);
      if (kind !== 'provider') return listResponse([]);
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
  }, 15_000);

  it('reads existing route channel_id and channel_model_id values in edit mode', async () => {
    const user = userEvent.setup();
    setupRouteAssetMocks();
    const existing = {
      ...asset('route', {
        model_id: 'model-a',
        candidates: [
          {
            channel_id: 'channel-a',
            channel_model_id: 'channel-model-a',
            weight: 10,
          },
        ],
      }),
      id: 'route-1',
      name: 'Route A',
    };
    const { onSuccess } = renderModal({
      kind: 'route',
      mode: 'edit',
      asset: existing,
    });

    await vi.waitFor(() =>
      expect(
        screen.getByLabelText('候选 Provider 1').closest('.ant-select'),
      ).toHaveTextContent('Provider A'),
    );
    await waitForEnabled('候选渠道 1');
    expect(
      screen.getByLabelText('候选渠道 1').closest('.ant-select'),
    ).toHaveTextContent('Channel A');
    expect(
      screen.getByLabelText('候选渠道模型 1').closest('.ant-select'),
    ).toHaveTextContent('upstream-a');
    expect(screen.getByLabelText('候选权重 1')).toHaveDisplayValue('10');
    await vi.waitFor(() =>
      expect(
        screen.getByLabelText('已启用的 Model').closest('.ant-select'),
      ).toHaveTextContent('Model A'),
    );

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));
    expect(updateAssetMock).toHaveBeenCalledWith('route', 'route-1', {
      model_id: 'model-a',
      group_id: null,
      priority: null,
      candidates: [
        {
          channel_id: 'channel-a',
          channel_model_id: 'channel-model-a',
          weight: 10,
        },
      ],
    });
    const body = updateAssetMock.mock.calls[0][2];
    expect(body).not.toHaveProperty('name');
  }, 30_000);

  it('keeps the modal and every model input after a mutation failure', async () => {
    const user = userEvent.setup();
    createAssetMock.mockRejectedValue(new Error('Asset store unavailable.'));
    const { onClose, onSuccess } = renderModal();
    await fillValidModel(user);

    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(await screen.findByText('Asset store unavailable.')).toBeInTheDocument();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByLabelText('模型 ID')).toHaveDisplayValue('deep-model');
    expect(screen.getByLabelText('最大上下文 Token 数')).toHaveDisplayValue(
      '8192',
    );
    expect(screen.queryByLabelText('最大请求字节数')).not.toBeInTheDocument();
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

  async function fillValidRouteCandidate(
    user: ReturnType<typeof userEvent.setup>,
    name = 'route-a',
  ) {
    if (name) await user.type(screen.getByLabelText('名称'), name);
    await selectOption(user, '已启用的 Model', 'Model A');
    await selectOption(user, '候选 Provider 1', 'Provider A');
    await waitForEnabled('候选渠道 1');
    await selectOption(user, '候选渠道 1', 'Channel A');
    await waitForEnabled('候选渠道模型 1');
    await selectOption(user, '候选渠道模型 1', 'upstream-a');
    await user.type(screen.getByLabelText('候选权重 1'), '10');
  }

  function groupRouteAsset(groupId = 'group-a', priority = 25): Asset {
    const definition: RouteDefinition = {
      model_id: 'model-a',
      group_id: groupId,
      priority,
      candidates: [
        {
          channel_id: 'channel-a',
          channel_model_id: 'channel-model-a',
          weight: 10,
        },
      ],
    };
    return {
      ...asset('route', definition),
      id: 'route-group-1',
      name: 'Group Route A',
    };
  }

  it('creates a default route with explicit null scope fields and never requests groups', async () => {
    const user = userEvent.setup();
    setupRouteAssetMocks();
    renderModal({ kind: 'route' });

    expect(screen.getByRole('radio', { name: '默认路由' })).toBeChecked();
    expect(screen.getByRole('radio', { name: '用户组路由' })).not.toBeChecked();
    await fillValidRouteCandidate(user, 'route-default');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(createAssetMock).toHaveBeenCalledTimes(1));
    expect(createAssetMock).toHaveBeenCalledWith('route', {
      name: 'route-default',
      model_id: 'model-a',
      group_id: null,
      priority: null,
      candidates: [
        {
          channel_id: 'channel-a',
          channel_model_id: 'channel-model-a',
          weight: 10,
        },
      ],
    });
    expect(listGroupsMock).not.toHaveBeenCalled();
  }, 60_000);

  it('creates a group route with explicit group_id and priority and warns on missing model grant', async () => {
    const user = userEvent.setup();
    setupRouteAssetMocks();
    listGroupsMock.mockResolvedValue({
      items: [
        {
          id: 'group-a',
          name: 'Team A',
          source: 'idp',
          member_count: 0,
          model_ids: ['model-a'],
          created_at: '2026-12-12T00:00:00Z',
          updated_at: '2026-12-12T00:00:00Z',
        },
        {
          id: 'group-b',
          name: 'Team B',
          source: 'idp',
          member_count: 0,
          model_ids: [],
          created_at: '2026-12-12T00:00:00Z',
          updated_at: '2026-12-12T00:00:00Z',
        },
      ],
    });
    renderModal({ kind: 'route' });

    await user.click(screen.getByRole('radio', { name: '用户组路由' }));
    await vi.waitFor(() => expect(listGroupsMock).toHaveBeenCalledTimes(1));
    await fillValidRouteCandidate(user, 'route-team-a');

    await selectOption(user, '用户组', 'Team B');
    expect(
      await screen.findByText('所选用户组尚未授权该模型，组路由暂不生效'),
    ).toBeInTheDocument();

    await selectOption(user, '用户组', 'Team A');
    await vi.waitFor(() =>
      expect(
        screen.queryByText('所选用户组尚未授权该模型，组路由暂不生效'),
      ).not.toBeInTheDocument(),
    );
    await user.type(screen.getByLabelText('优先级'), '5');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(createAssetMock).toHaveBeenCalledTimes(1));
    expect(createAssetMock).toHaveBeenCalledWith('route', {
      name: 'route-team-a',
      model_id: 'model-a',
      group_id: 'group-a',
      priority: 5,
      candidates: [
        {
          channel_id: 'channel-a',
          channel_model_id: 'channel-model-a',
          weight: 10,
        },
      ],
    });
  }, 60_000);

  it('blocks group routes missing a group or with missing, non-integer, or out-of-range priority', async () => {
    const user = userEvent.setup();
    setupRouteAssetMocks();
    listGroupsMock.mockResolvedValue({
      items: [
        {
          id: 'group-a',
          name: 'Team A',
          source: 'idp',
          member_count: 0,
          model_ids: ['model-a'],
          created_at: '2026-12-12T00:00:00Z',
          updated_at: '2026-12-12T00:00:00Z',
        },
      ],
    });
    renderModal({ kind: 'route' });

    await user.click(screen.getByRole('radio', { name: '用户组路由' }));
    await fillValidRouteCandidate(user);

    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(await screen.findByText('请选择用户组。')).toBeInTheDocument();
    expect(screen.getByText('请输入优先级。')).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();

    await selectOption(user, '用户组', 'Team A');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(await screen.findByText('请输入优先级。')).toBeInTheDocument();
    expect(screen.queryByText('请选择用户组。')).not.toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();

    for (const invalid of ['0', '10001', '1.5']) {
      await user.clear(screen.getByLabelText('优先级'));
      await user.type(screen.getByLabelText('优先级'), invalid);
      await user.click(screen.getByRole('button', { name: '保存并生效' }));
      expect(
        await screen.findByText('优先级必须是 1 到 10000 之间的整数。'),
      ).toBeInTheDocument();
      expect(createAssetMock).not.toHaveBeenCalled();
    }

    await user.clear(screen.getByLabelText('优先级'));
    await user.type(screen.getByLabelText('优先级'), '10000');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    await vi.waitFor(() => expect(createAssetMock).toHaveBeenCalledTimes(1));
    expect(createAssetMock.mock.calls[0][1]).toMatchObject({
      group_id: 'group-a',
      priority: 10_000,
    });
  }, 60_000);

  it('clears priority and ignores stale group fields after switching back to default scope', async () => {
    const user = userEvent.setup();
    setupRouteAssetMocks();
    listGroupsMock.mockResolvedValue({
      items: [
        {
          id: 'group-a',
          name: 'Team A',
          source: 'idp',
          member_count: 0,
          model_ids: ['model-a'],
          created_at: '2026-12-12T00:00:00Z',
          updated_at: '2026-12-12T00:00:00Z',
        },
      ],
    });
    renderModal({ kind: 'route' });

    await user.click(screen.getByRole('radio', { name: '用户组路由' }));
    await selectOption(user, '用户组', 'Team A');
    await user.type(screen.getByLabelText('优先级'), '0');
    await fillValidRouteCandidate(user, 'route-switch');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    expect(
      await screen.findByText('优先级必须是 1 到 10000 之间的整数。'),
    ).toBeInTheDocument();
    expect(createAssetMock).not.toHaveBeenCalled();

    await user.click(screen.getByRole('radio', { name: '默认路由' }));
    expect(screen.queryByLabelText('用户组')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('优先级')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(createAssetMock).toHaveBeenCalledTimes(1));
    expect(createAssetMock.mock.calls[0][1]).toMatchObject({
      group_id: null,
      priority: null,
    });
  }, 60_000);

  it('prefills an existing group route scope and updates group and default scopes explicitly', async () => {
    const user = userEvent.setup();
    setupRouteAssetMocks();
    listGroupsMock.mockResolvedValue({
      items: [
        {
          id: 'group-a',
          name: 'Team A',
          source: 'idp',
          member_count: 0,
          model_ids: ['model-a'],
          created_at: '2026-12-12T00:00:00Z',
          updated_at: '2026-12-12T00:00:00Z',
        },
      ],
    });
    const existing = groupRouteAsset('group-a', 25);
    updateAssetMock.mockResolvedValue({ asset: existing, changed: true });
    const { onSuccess } = renderModal({
      kind: 'route',
      mode: 'edit',
      asset: existing,
    });

    expect(screen.getByRole('radio', { name: '用户组路由' })).toBeChecked();
    expect(screen.getByLabelText('优先级')).toHaveDisplayValue('25');
    await vi.waitFor(() =>
      expect(
        screen.getByLabelText('用户组').closest('.ant-select'),
      ).toHaveTextContent('Team A'),
    );

    await user.clear(screen.getByLabelText('优先级'));
    await user.type(screen.getByLabelText('优先级'), '8');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    await vi.waitFor(() => expect(updateAssetMock).toHaveBeenCalledTimes(1));
    expect(updateAssetMock).toHaveBeenNthCalledWith(1, 'route', 'route-group-1', {
      model_id: 'model-a',
      group_id: 'group-a',
      priority: 8,
      candidates: [
        {
          channel_id: 'channel-a',
          channel_model_id: 'channel-model-a',
          weight: 10,
        },
      ],
    });
    expect(updateAssetMock.mock.calls[0][2]).not.toHaveProperty('name');
    await vi.waitFor(() => expect(onSuccess).toHaveBeenCalledTimes(1));

    await user.click(screen.getByRole('radio', { name: '默认路由' }));
    await user.click(screen.getByRole('button', { name: '保存并生效' }));
    await vi.waitFor(() => expect(updateAssetMock).toHaveBeenCalledTimes(2));
    expect(updateAssetMock).toHaveBeenNthCalledWith(2, 'route', 'route-group-1', {
      model_id: 'model-a',
      group_id: null,
      priority: null,
      candidates: [
        {
          channel_id: 'channel-a',
          channel_model_id: 'channel-model-a',
          weight: 10,
        },
      ],
    });
  }, 60_000);

  it('keeps the group route draft after a 409 conflict without retrying', async () => {
    const user = userEvent.setup();
    setupRouteAssetMocks();
    listGroupsMock.mockResolvedValue({
      items: [
        {
          id: 'group-a',
          name: 'Team A',
          source: 'idp',
          member_count: 0,
          model_ids: ['model-a'],
          created_at: '2026-12-12T00:00:00Z',
          updated_at: '2026-12-12T00:00:00Z',
        },
      ],
    });
    createAssetMock.mockRejectedValueOnce(
      new ApiError('优先级已被占用', 409, 'asset_conflict'),
    );
    const { onClose, onSuccess } = renderModal({ kind: 'route' });

    await user.click(screen.getByRole('radio', { name: '用户组路由' }));
    await selectOption(user, '用户组', 'Team A');
    await user.type(screen.getByLabelText('优先级'), '15');
    await fillValidRouteCandidate(user, 'route-conflict');
    await user.click(screen.getByRole('button', { name: '保存并生效' }));

    expect(await screen.findByText('优先级已被占用')).toBeInTheDocument();
    expect(screen.getByText('保存失败，输入内容已保留')).toBeInTheDocument();
    expect(screen.getByLabelText('优先级')).toHaveDisplayValue('15');
    expect(
      screen.getByLabelText('用户组').closest('.ant-select'),
    ).toHaveTextContent('Team A');
    expect(screen.getByLabelText('名称')).toHaveDisplayValue('route-conflict');
    expect(screen.getByRole('radio', { name: '用户组路由' })).toBeChecked();
    expect(createAssetMock).toHaveBeenCalledTimes(1);
    expect(onSuccess).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
  }, 60_000);

  it('disables scope fields and never requests groups for a non-admin session', () => {
    setupRouteAssetMocks();
    const existing = groupRouteAsset('group-a', 25);
    renderModal(
      { kind: 'route', mode: 'edit', asset: existing },
      ['viewer'],
    );

    expect(screen.getByText('当前为只读模式')).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: '用户组路由' })).toBeChecked();
    expect(screen.getByRole('radio', { name: '用户组路由' })).toBeDisabled();
    expect(screen.getByRole('radio', { name: '默认路由' })).toBeDisabled();
    expect(screen.getByLabelText('优先级')).toBeDisabled();
    expect(screen.getByLabelText('优先级')).toHaveDisplayValue('25');
    expect(screen.getByLabelText('用户组').closest('.ant-select')).toHaveClass(
      'ant-select-disabled',
    );
    expect(
      screen.getByRole('button', { name: '保存并生效' }),
    ).toBeDisabled();
    expect(listGroupsMock).not.toHaveBeenCalled();
  }, 30_000);
});
