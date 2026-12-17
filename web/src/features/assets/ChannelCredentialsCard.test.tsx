import { screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../shared/api/errors';
import { renderWithProviders } from '../../test/render';
import { ChannelCredentialsCard } from './ChannelCredentialsCard';
import {
  createChannelCredential,
  disableChannelCredential,
  listChannelCredentials,
  rotateChannelCredential,
} from './api';
import type {
  ChannelCredential,
  ChannelCredentialList,
  ChannelCredentialMutation,
} from './types';

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>();
  return {
    ...actual,
    listChannelCredentials: vi.fn(),
    createChannelCredential: vi.fn(),
    rotateChannelCredential: vi.fn(),
    disableChannelCredential: vi.fn(),
  };
});

const listCredentialsMock = vi.mocked(listChannelCredentials);
const createCredentialMock = vi.mocked(createChannelCredential);
const rotateCredentialMock = vi.mocked(rotateChannelCredential);
const disableCredentialMock = vi.mocked(disableChannelCredential);

function credential(
  label: string,
  overrides: Partial<ChannelCredential> = {},
): ChannelCredential {
  return {
    id: `credential-${label}`,
    channel_id: 'channel-1',
    label,
    origin: 'https://channel.example.com',
    disabled_at: null,
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T01:00:00Z',
    ...overrides,
  };
}

function listResponse(items: ChannelCredential[]): ChannelCredentialList {
  return { items };
}

function mutationResponse(
  value: ChannelCredential,
  changed = true,
): ChannelCredentialMutation {
  return { credential: value, changed };
}

function storageSnapshot() {
  return [
    ...Object.entries(window.localStorage),
    ...Object.entries(window.sessionStorage),
  ];
}

function expectSecretNotExposed(secret: string) {
  expect(document.body.textContent ?? '').not.toContain(secret);
  expect(JSON.stringify(storageSnapshot())).not.toContain(secret);
}

function renderCard(canWrite = true) {
  return renderWithProviders(
    <ChannelCredentialsCard channelId="channel-1" canWrite={canWrite} />,
  );
}

describe('ChannelCredentialsCard', () => {
  beforeEach(() => {
    window.localStorage.clear();
    window.sessionStorage.clear();
    listCredentialsMock.mockReset();
    createCredentialMock.mockReset();
    rotateCredentialMock.mockReset();
    disableCredentialMock.mockReset();
    listCredentialsMock.mockResolvedValue(listResponse([]));
  });

  it('lists credential metadata without exposing response secrets or writing storage', async () => {
    const storageSpy = vi.spyOn(Storage.prototype, 'setItem');
    listCredentialsMock.mockResolvedValue({
      items: [
        {
          ...credential('seat-01'),
          api_key: 'sk-list-response-secret',
          ciphertext: 'ciphertext-response-secret',
        },
        credential('seat-02', {
          disabled_at: '2026-12-12T02:00:00Z',
        }),
      ],
      api_key: 'sk-list-envelope-secret',
    } as unknown as ChannelCredentialList);
    renderCard();

    expect(await screen.findByText('seat-01')).toBeInTheDocument();
    expect(screen.getByText('seat-02')).toBeInTheDocument();
    expect(screen.getAllByText('https://channel.example.com')).toHaveLength(2);
    expect(screen.getAllByText('已启用').length).toBeGreaterThan(0);
    expect(screen.getAllByText('已禁用').length).toBeGreaterThan(0);
    expect(
      screen.getByRole('button', { name: '轮换凭证 seat-01' }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '禁用凭证 seat-01' }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '轮换凭证 seat-02' }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '禁用凭证 seat-02' }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '新增凭证' }),
    ).toBeInTheDocument();

    expectSecretNotExposed('sk-list-response-secret');
    expectSecretNotExposed('ciphertext-response-secret');
    expectSecretNotExposed('sk-list-envelope-secret');
    expect(storageSpy).not.toHaveBeenCalled();
  });

  it('shows an explicit empty state with credential requirements', async () => {
    renderCard();

    expect(
      await screen.findByText('该渠道尚未配置凭证'),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/请新增至少一个与当前 Provider Origin 匹配的启用凭证/),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/切换为不同 Origin 的 Provider 前，必须先禁用旧 Origin 的启用凭证/),
    ).toBeInTheDocument();
    expect(screen.queryByRole('table')).not.toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '新增凭证' }),
    ).toBeInTheDocument();
  });

  it('creates a credential with a write-only API key and refreshes the list', async () => {
    const user = userEvent.setup();
    const storageSpy = vi.spyOn(Storage.prototype, 'setItem');
    const secret = 'sk-new-credential-secret';
    listCredentialsMock.mockResolvedValue(
      listResponse([credential('seat-01')]),
    );
    createCredentialMock.mockResolvedValue({
      credential: {
        ...credential('seat-03'),
        api_key: 'sk-create-response-secret',
      },
      changed: true,
      api_key: 'sk-create-envelope-secret',
    } as unknown as ChannelCredentialMutation);
    renderCard();
    await screen.findByText('seat-01');

    await user.click(screen.getByRole('button', { name: '新增凭证' }));
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByLabelText('凭证标签'), 'seat-03');
    await user.type(within(dialog).getByLabelText('API Key'), secret);
    await user.click(within(dialog).getByRole('button', { name: '保存凭证' }));

    expect(createCredentialMock).toHaveBeenCalledWith('channel-1', {
      label: 'seat-03',
      api_key: secret,
    });
    expect(
      await screen.findByText('凭证已新增，后端已确认。'),
    ).toBeInTheDocument();
    await vi.waitFor(() =>
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument(),
    );
    await vi.waitFor(() =>
      expect(listCredentialsMock.mock.calls.length).toBeGreaterThan(1),
    );
    expectSecretNotExposed(secret);
    expectSecretNotExposed('sk-create-response-secret');
    expectSecretNotExposed('sk-create-envelope-secret');
    expect(storageSpy).not.toHaveBeenCalled();
  });

  it('rotates a credential with only the new API key and refreshes the list', async () => {
    const user = userEvent.setup();
    const storageSpy = vi.spyOn(Storage.prototype, 'setItem');
    const secret = 'sk-rotated-secret';
    listCredentialsMock.mockResolvedValue(
      listResponse([credential('seat-01')]),
    );
    rotateCredentialMock.mockResolvedValue(
      mutationResponse(credential('seat-01')),
    );
    renderCard();
    await screen.findByText('seat-01');

    await user.click(
      screen.getByRole('button', { name: '轮换凭证 seat-01' }),
    );
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/凭证标签：/)).toBeInTheDocument();
    expect(within(dialog).getByText('seat-01')).toBeInTheDocument();
    expect(
      within(dialog).getByText(
        /凭证标签保持不变，按当前已保存 Provider 的 Origin 重新加密绑定；禁用状态不变，不会重新启用/,
      ),
    ).toBeInTheDocument();
    await user.type(within(dialog).getByLabelText('新 API Key'), secret);
    await user.click(
      within(dialog).getByRole('button', { name: '轮换凭证' }),
    );

    expect(rotateCredentialMock).toHaveBeenCalledWith(
      'channel-1',
      'credential-seat-01',
      { api_key: secret },
    );
    expect(
      await screen.findByText('凭证已轮换，后端已确认。'),
    ).toBeInTheDocument();
    await vi.waitFor(() =>
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument(),
    );
    await vi.waitFor(() =>
      expect(listCredentialsMock.mock.calls.length).toBeGreaterThan(1),
    );
    expectSecretNotExposed(secret);
    expect(storageSpy).not.toHaveBeenCalled();
  });

  it('keeps the rotate dialog and input when the write fails', async () => {
    const user = userEvent.setup();
    const secret = 'sk-rotated-secret';
    listCredentialsMock.mockResolvedValue(
      listResponse([credential('seat-01')]),
    );
    rotateCredentialMock.mockRejectedValue(
      new ApiError('凭证存储暂时不可用。', 503, 'channel_write_unavailable'),
    );
    renderCard();
    await screen.findByText('seat-01');

    await user.click(
      screen.getByRole('button', { name: '轮换凭证 seat-01' }),
    );
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByLabelText('新 API Key'), secret);
    await user.click(
      within(dialog).getByRole('button', { name: '轮换凭证' }),
    );

    expect(
      await within(dialog).findByText('轮换凭证失败'),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText('凭证存储暂时不可用。'),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(/网络失败或 503 的结果可能未知/),
    ).toBeInTheDocument();
    expect(within(dialog).getByLabelText('新 API Key')).toHaveValue(secret);
    expect(screen.queryByRole('dialog')).toBeInTheDocument();
    expect(
      screen.queryByText('凭证已轮换，后端已确认。'),
    ).not.toBeInTheDocument();
    expect(rotateCredentialMock).toHaveBeenCalledTimes(1);
    expectSecretNotExposed(secret);
  });

  it('disables a credential after confirmation', async () => {
    const user = userEvent.setup();
    const storageSpy = vi.spyOn(Storage.prototype, 'setItem');
    listCredentialsMock.mockResolvedValue(
      listResponse([credential('seat-01')]),
    );
    disableCredentialMock.mockResolvedValue(
      mutationResponse(
        credential('seat-01', { disabled_at: '2026-12-12T03:00:00Z' }),
      ),
    );
    renderCard();
    await screen.findByText('seat-01');

    await user.click(
      screen.getByRole('button', { name: '禁用凭证 seat-01' }),
    );
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('禁用凭证')).toBeInTheDocument();
    await user.click(
      within(dialog).getByRole('button', { name: '确认禁用' }),
    );

    expect(disableCredentialMock).toHaveBeenCalledWith(
      'channel-1',
      'credential-seat-01',
    );
    expect(
      await screen.findByText('凭证已禁用，后端已确认。'),
    ).toBeInTheDocument();
    await vi.waitFor(() =>
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument(),
    );
    await vi.waitFor(() =>
      expect(listCredentialsMock.mock.calls.length).toBeGreaterThan(1),
    );
    expect(storageSpy).not.toHaveBeenCalled();
  });

  it('keeps the disable dialog open and shows write failures', async () => {
    const user = userEvent.setup();
    listCredentialsMock.mockResolvedValue(
      listResponse([credential('seat-01')]),
    );
    disableCredentialMock.mockRejectedValue(
      new ApiError('禁用写入失败。', 409, 'asset_conflict'),
    );
    renderCard();
    await screen.findByText('seat-01');

    await user.click(
      screen.getByRole('button', { name: '禁用凭证 seat-01' }),
    );
    const dialog = await screen.findByRole('dialog');
    await user.click(
      within(dialog).getByRole('button', { name: '确认禁用' }),
    );

    expect(
      await within(dialog).findByText('禁用凭证失败'),
    ).toBeInTheDocument();
    expect(within(dialog).getByText('禁用写入失败。')).toBeInTheDocument();
    expect(
      within(dialog).getByRole('button', { name: '确认禁用' }),
    ).toBeEnabled();
    expect(screen.queryByRole('dialog')).toBeInTheDocument();
    expect(
      screen.queryByText('凭证已禁用，后端已确认。'),
    ).not.toBeInTheDocument();
    expect(disableCredentialMock).toHaveBeenCalledTimes(1);
  });

  it('is read-only for non-admin management roles', async () => {
    listCredentialsMock.mockResolvedValue(
      listResponse([credential('seat-01')]),
    );
    renderCard(false);

    expect(await screen.findByText('seat-01')).toBeInTheDocument();
    expect(screen.getByText('当前为只读模式')).toBeInTheDocument();
    expect(
      screen.getByText(/只有 platform_admin 可以新增、轮换或禁用渠道凭证/),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '新增凭证' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '轮换凭证 seat-01' }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole('button', { name: '禁用凭证 seat-01' }),
    ).not.toBeInTheDocument();
  });

  it('shows credential list load failures with a retry action', async () => {
    listCredentialsMock.mockRejectedValue(
      new ApiError('凭证存储不可用。', 503, 'asset_store_unavailable'),
    );
    renderCard();

    expect(
      await screen.findByText('无法加载渠道凭证'),
    ).toBeInTheDocument();
    expect(screen.getByText('凭证存储不可用。')).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: /重\s*试/ }),
    ).toBeInTheDocument();
  });
});
