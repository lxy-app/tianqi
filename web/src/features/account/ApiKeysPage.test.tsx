import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../shared/api/errors';
import { renderWithProviders } from '../../test/render';
import { ApiKeysPage } from './ApiKeysPage';
import {
  createApiKey,
  getApiKeyPolicy,
  listApiKeys,
  revokeApiKey,
} from './api';
import { expiryToRfc3339 } from './apiKeyExpiry';
import type { ApiKey } from './types';

vi.mock('./api', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api')>();
  return {
    ...actual,
    listApiKeys: vi.fn(),
    getApiKeyPolicy: vi.fn(),
    createApiKey: vi.fn(),
    revokeApiKey: vi.fn(),
  };
});

const listKeysMock = vi.mocked(listApiKeys);
const policyMock = vi.mocked(getApiKeyPolicy);
const createKeyMock = vi.mocked(createApiKey);
const revokeKeyMock = vi.mocked(revokeApiKey);

function apiKey(overrides: Partial<ApiKey> = {}): ApiKey {
  return {
    id: 'key-1',
    label: '开发机',
    prefix: 'tq_sk_prefix',
    created_at: '2026-12-01T00:00:00Z',
    expires_at: null,
    last_used_at: null,
    revoked_at: null,
    ...overrides,
  };
}

function installClipboard() {
  const writeText = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(window.navigator, 'clipboard', {
    configurable: true,
    value: { writeText },
  });
  return writeText;
}

function storageSnapshot() {
  return JSON.stringify([
    ...Object.entries(window.localStorage),
    ...Object.entries(window.sessionStorage),
  ]);
}

describe('ApiKeysPage', () => {
  beforeEach(() => {
    window.localStorage.clear();
    window.sessionStorage.clear();
    listKeysMock.mockReset();
    policyMock.mockReset();
    createKeyMock.mockReset();
    revokeKeyMock.mockReset();
    listKeysMock.mockResolvedValue({ items: [] });
    policyMock.mockResolvedValue({ enabled: true });
  });

  afterEach(() => {
    Reflect.deleteProperty(window.navigator, 'clipboard');
  });

  it('disables creation and asks the user to contact an administrator when policy is off', async () => {
    policyMock.mockResolvedValue({ enabled: false });
    listKeysMock.mockResolvedValue({ items: [apiKey()] });
    renderWithProviders(<ApiKeysPage />);

    expect(await screen.findByText('自助创建访问密钥已关闭')).toBeInTheDocument();
    expect(screen.getByText(/请联系管理员/)).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '创建访问密钥' }),
    ).toBeDisabled();
    expect(screen.getByText('开发机')).toBeInTheDocument();
  });

  it('shows a created secret only in the one-time modal and never stores it', async () => {
    const user = userEvent.setup();
    const writeText = installClipboard();
    const storageSpy = vi.spyOn(Storage.prototype, 'setItem');
    const secret = 'tq_sk_one_time_secret_never_store';
    createKeyMock.mockResolvedValue({
      api_key: apiKey({ id: 'key-new', label: '新密钥' }),
      secret,
    });
    renderWithProviders(<ApiKeysPage />);

    const createButton = await screen.findByRole('button', {
      name: '创建访问密钥',
    });
    await waitFor(() => expect(createButton).toBeEnabled());
    await user.click(createButton);
    const createDialog = await screen.findByRole('dialog');
    await user.type(within(createDialog).getByLabelText('密钥标签'), '  新密钥  ');
    await user.click(
      within(createDialog).getByRole('button', { name: '创建密钥' }),
    );

    expect(createKeyMock).toHaveBeenCalledWith({
      label: '新密钥',
      expires_at: null,
    });
    const secretDialog = await screen.findByRole('dialog');
    expect(within(secretDialog).getByText('访问密钥仅显示一次')).toBeInTheDocument();
    expect(within(secretDialog).getByLabelText('一次性访问密钥秘密')).toHaveValue(
      secret,
    );
    expect(screen.getByRole('table').textContent).not.toContain(secret);
    expect(window.location.href).not.toContain(secret);

    await user.keyboard('{Escape}');
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await user.click(within(secretDialog).getByRole('button', { name: '复制秘密' }));
    expect(writeText).toHaveBeenCalledWith(secret);
    expect(storageSnapshot()).not.toContain(secret);
    expect(storageSpy).not.toHaveBeenCalled();

    await user.click(
      within(secretDialog).getByRole('button', { name: '我已保存' }),
    );
    await waitFor(() =>
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument(),
    );
    expect(screen.queryByDisplayValue(secret)).not.toBeInTheDocument();
    expect(storageSnapshot()).not.toContain(secret);
    expect(window.location.href).not.toContain(secret);
  });

  it('keeps create input and explains a conflict', async () => {
    const user = userEvent.setup();
    createKeyMock.mockRejectedValue(
      new ApiError('密钥标签已存在。', 409, 'api_key_conflict'),
    );
    renderWithProviders(<ApiKeysPage />);
    const createButton = await screen.findByRole('button', {
      name: '创建访问密钥',
    });
    await waitFor(() => expect(createButton).toBeEnabled());
    await user.click(createButton);
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByLabelText('密钥标签'), '重复标签');
    await user.click(within(dialog).getByRole('button', { name: '创建密钥' }));

    expect(await within(dialog).findByText(/发生冲突/)).toBeInTheDocument();
    expect(within(dialog).getByText(/请修改标签/)).toBeInTheDocument();
    expect(within(dialog).getByLabelText('密钥标签')).toHaveValue('重复标签');
    expect(screen.queryByDisplayValue(/tq_sk_/)).not.toBeInTheDocument();
  });

  it('keeps create input and reports an unknown network outcome', async () => {
    const user = userEvent.setup();
    createKeyMock.mockRejectedValue(new TypeError('Failed to fetch'));
    renderWithProviders(<ApiKeysPage />);
    const createButton = await screen.findByRole('button', {
      name: '创建访问密钥',
    });
    await waitFor(() => expect(createButton).toBeEnabled());
    await user.click(createButton);
    const dialog = await screen.findByRole('dialog');
    await user.type(within(dialog).getByLabelText('密钥标签'), '网络密钥');
    await user.click(within(dialog).getByRole('button', { name: '创建密钥' }));

    expect(await within(dialog).findByText('创建访问密钥失败')).toBeInTheDocument();
    expect(within(dialog).getByText(/结果可能未知/)).toBeInTheDocument();
    expect(within(dialog).getByLabelText('密钥标签')).toHaveValue('网络密钥');
    expect(createKeyMock).toHaveBeenCalledTimes(1);
  });

  it('revokes a key only after confirmation and refreshes metadata', async () => {
    const user = userEvent.setup();
    listKeysMock.mockResolvedValue({ items: [apiKey()] });
    revokeKeyMock.mockResolvedValue(undefined);
    renderWithProviders(<ApiKeysPage />);

    await user.click(
      await screen.findByRole('button', { name: '撤销密钥 开发机' }),
    );
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('撤销访问密钥')).toBeInTheDocument();
    expect(revokeKeyMock).not.toHaveBeenCalled();
    await user.click(within(dialog).getByRole('button', { name: '确认撤销' }));

    expect(revokeKeyMock).toHaveBeenCalledWith('key-1');
    expect(
      await screen.findByText('访问密钥已撤销，后端已确认。'),
    ).toBeInTheDocument();
    await waitFor(() => expect(listKeysMock.mock.calls.length).toBeGreaterThan(1));
  });

  it('converts a future local Date value to ISO and rejects past expiry', () => {
    const now = Date.parse('2026-12-17T00:00:00.000Z');
    const localFuture = new Date(2027, 0, 2, 3, 4, 5);

    expect(
      expiryToRfc3339({ toISOString: () => localFuture.toISOString() }, now),
    ).toEqual({ value: localFuture.toISOString() });
    expect(
      expiryToRfc3339(
        { toISOString: () => '2026-12-16T23:59:59.000Z' },
        now,
      ),
    ).toEqual({ value: null, error: '过期时间必须晚于当前时间。' });
    expect(expiryToRfc3339(null, now)).toEqual({ value: null });
  });
});
