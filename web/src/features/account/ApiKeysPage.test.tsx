import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { App as AntdApp } from 'antd';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../../shared/api/errors';
import { renderWithProviders } from '../../test/render';
import { ApiKeysPage } from './ApiKeysPage';
import {
  createApiKey,
  getApiKeyPolicy,
  listApiKeys,
  listApiKeyRouteGroups,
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
    listApiKeyRouteGroups: vi.fn(),
    createApiKey: vi.fn(),
    revokeApiKey: vi.fn(),
  };
});

const listKeysMock = vi.mocked(listApiKeys);
const policyMock = vi.mocked(getApiKeyPolicy);
const routeGroupsMock = vi.mocked(listApiKeyRouteGroups);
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
    route_group_id: null,
    route_group_name: null,
    route_group_status: null,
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
    routeGroupsMock.mockReset();
    createKeyMock.mockReset();
    revokeKeyMock.mockReset();
    listKeysMock.mockResolvedValue({ items: [] });
    policyMock.mockResolvedValue({ enabled: true });
    routeGroupsMock.mockResolvedValue({
      items: [
        { id: 'group-a', name: '研发 A 组' },
        { id: 'group-b', name: '研发 B 组' },
      ],
    });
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
      route_group_id: null,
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

  it('defaults to following user group rules and submits route_group_id null', async () => {
    const user = userEvent.setup();
    createKeyMock.mockResolvedValue({
      api_key: apiKey({ id: 'key-default', label: '默认密钥' }),
      secret: 'tq_sk_default_secret',
    });
    renderWithProviders(<ApiKeysPage />);

    const createButton = await screen.findByRole('button', {
      name: '创建访问密钥',
    });
    await waitFor(() => expect(createButton).toBeEnabled());
    await user.click(createButton);

    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('高级路由设置')).toBeInTheDocument();
    expect(
      within(dialog).getByText(/不增加权限/),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(/创建后不可修改/),
    ).toBeInTheDocument();
    expect(within(dialog).getByText(/换组需新建 Key/)).toBeInTheDocument();

    const defaultRadio = within(dialog).getByRole('radio', {
      name: '跟随我的用户组规则',
    });
    expect(defaultRadio).toBeChecked();
    expect(
      await within(dialog).findByRole('radio', { name: '研发 A 组' }),
    ).toBeInTheDocument();
    expect(defaultRadio).toBeChecked();

    await user.type(within(dialog).getByLabelText('密钥标签'), '默认密钥');
    await user.click(
      within(dialog).getByRole('button', { name: '创建密钥' }),
    );

    await waitFor(() =>
      expect(createKeyMock).toHaveBeenCalledWith({
        label: '默认密钥',
        expires_at: null,
        route_group_id: null,
      }),
    );
  });

  it('submits the selected single route group and keeps selection on failure', async () => {
    const user = userEvent.setup();
    createKeyMock.mockRejectedValueOnce(
      new ApiError('上游繁忙', 503, 'overloaded_error'),
    );
    renderWithProviders(<ApiKeysPage />);

    const createButton = await screen.findByRole('button', {
      name: '创建访问密钥',
    });
    await waitFor(() => expect(createButton).toBeEnabled());
    await user.click(createButton);

    const dialog = await screen.findByRole('dialog');
    const groupRadio = await within(dialog).findByRole('radio', {
      name: '研发 B 组',
    });
    await user.click(groupRadio);
    expect(groupRadio).toBeChecked();
    expect(
      within(dialog).getByRole('radio', { name: '跟随我的用户组规则' }),
    ).not.toBeChecked();

    await user.type(within(dialog).getByLabelText('密钥标签'), '绑定 B 组');
    await user.click(
      within(dialog).getByRole('button', { name: '创建密钥' }),
    );

    await waitFor(() =>
      expect(createKeyMock).toHaveBeenCalledWith({
        label: '绑定 B 组',
        expires_at: null,
        route_group_id: 'group-b',
      }),
    );
    expect(await within(dialog).findByText(/结果可能未知/)).toBeInTheDocument();
    expect(createKeyMock).toHaveBeenCalledTimes(1);
    expect(groupRadio).toBeChecked();
  });

  it('disambiguates duplicate group names with short IDs and submits by group ID', async () => {
    const user = userEvent.setup();
    routeGroupsMock.mockResolvedValue({
      items: [
        { id: '11111111-local', name: '研发组' },
        { id: '22222222-idp', name: '研发组' },
      ],
    });
    createKeyMock.mockResolvedValue({
      api_key: apiKey({
        route_group_id: '22222222-idp',
        route_group_name: '研发组',
      }),
      secret: 'secret-value',
    });
    renderWithProviders(<ApiKeysPage />);

    const createButton = await screen.findByRole('button', {
      name: '创建访问密钥',
    });
    await waitFor(() => expect(createButton).toBeEnabled());
    await user.click(createButton);

    const dialog = await screen.findByRole('dialog');
    const localRadio = await within(dialog).findByRole('radio', {
      name: '研发组（11111111）',
    });
    const idpRadio = within(dialog).getByRole('radio', {
      name: '研发组（22222222）',
    });
    expect(within(dialog).queryByRole('radio', { name: '研发组' })).toBeNull();

    await user.click(idpRadio);
    expect(idpRadio).toBeChecked();
    expect(localRadio).not.toBeChecked();

    fireEvent.change(within(dialog).getByLabelText('密钥标签'), {
      target: { value: '绑定同名 IdP 组' },
    });
    await user.click(
      within(dialog).getByRole('button', { name: '创建密钥' }),
    );

    await waitFor(() =>
      expect(createKeyMock).toHaveBeenCalledWith({
        label: '绑定同名 IdP 组',
        expires_at: null,
        route_group_id: '22222222-idp',
      }),
    );
  });

  it('shows group catalog load failure without treating it as no groups and allows manual retry', async () => {
    const user = userEvent.setup();
    routeGroupsMock
      .mockRejectedValueOnce(new ApiError('服务暂不可用', 503, 'http_error'))
      .mockResolvedValueOnce({
        items: [{ id: 'group-a', name: '研发 A 组' }],
      });
    renderWithProviders(<ApiKeysPage />);

    const createButton = await screen.findByRole('button', {
      name: '创建访问密钥',
    });
    await waitFor(() => expect(createButton).toBeEnabled());
    await user.click(createButton);

    const dialog = await screen.findByRole('dialog');
    expect(
      await within(dialog).findByText('无法加载可选用户组'),
    ).toBeInTheDocument();
    expect(
      within(dialog).queryByText(/当前没有可单独绑定的用户组/),
    ).not.toBeInTheDocument();
    expect(
      within(dialog).queryByRole('radio', { name: '研发 A 组' }),
    ).not.toBeInTheDocument();
    expect(routeGroupsMock).toHaveBeenCalledTimes(1);
    expect(
      within(dialog).getByRole('radio', { name: '跟随我的用户组规则' }),
    ).toBeChecked();

    await user.click(within(dialog).getByRole('button', { name: '重试' }));

    expect(
      await within(dialog).findByRole('radio', { name: '研发 A 组' }),
    ).toBeInTheDocument();
    expect(
      within(dialog).queryByText('无法加载可选用户组'),
    ).not.toBeInTheDocument();
    expect(routeGroupsMock).toHaveBeenCalledTimes(2);
  });

  it('does not auto-retry route group catalog failures even with global retry enabled', async () => {
    const user = userEvent.setup();
    routeGroupsMock.mockRejectedValue(
      new ApiError('服务暂不可用', 503, 'http_error'),
    );
    const queryClient = new QueryClient({
      defaultOptions: {
        queries: { retry: 3, retryDelay: 0, refetchOnWindowFocus: false },
      },
    });
    renderWithProviders(
      <QueryClientProvider client={queryClient}>
        <AntdApp>
          <ApiKeysPage />
        </AntdApp>
      </QueryClientProvider>,
    );

    const createButton = await screen.findByRole('button', {
      name: '创建访问密钥',
    });
    await waitFor(() => expect(createButton).toBeEnabled());
    await user.click(createButton);

    const dialog = await screen.findByRole('dialog');
    expect(
      await within(dialog).findByText('无法加载可选用户组'),
    ).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(routeGroupsMock).toHaveBeenCalledTimes(1);
  });

  it('only shows the empty-group hint when catalog succeeds with an empty list', async () => {
    const user = userEvent.setup();
    routeGroupsMock.mockResolvedValue({ items: [] });
    renderWithProviders(<ApiKeysPage />);

    const createButton = await screen.findByRole('button', {
      name: '创建访问密钥',
    });
    await waitFor(() => expect(createButton).toBeEnabled());
    await user.click(createButton);

    const dialog = await screen.findByRole('dialog');
    expect(
      await within(dialog).findByText(/当前没有可单独绑定的用户组/),
    ).toBeInTheDocument();
    expect(
      within(dialog).queryByText('无法加载可选用户组'),
    ).not.toBeInTheDocument();
    expect(
      within(dialog).getByRole('radio', { name: '跟随我的用户组规则' }),
    ).toBeChecked();
  });

  it('renders bound group names, unbound labels, and group scope failures with lifecycle status priority', async () => {
    listKeysMock.mockResolvedValue({
      items: [
        apiKey({ id: 'k-unbound', label: '未绑定密钥' }),
        apiKey({
          id: 'k-active',
          label: '正常绑定密钥',
          route_group_id: 'group-a',
          route_group_name: '研发 A 组',
          route_group_status: 'active',
        }),
        apiKey({
          id: 'k-membership-revoked',
          label: '成员失效密钥',
          route_group_id: 'group-b',
          route_group_name: '研发 B 组',
          route_group_status: 'membership_revoked',
        }),
        apiKey({
          id: 'k-no-grants',
          label: '无模型授权密钥',
          route_group_id: 'group-c',
          route_group_name: '研发 C 组',
          route_group_status: 'no_model_grants',
        }),
        apiKey({
          id: 'k-revoked',
          label: '已撤销密钥',
          revoked_at: '2026-12-02T00:00:00Z',
          route_group_id: 'group-b',
          route_group_name: '研发 B 组',
          route_group_status: 'membership_revoked',
        }),
        apiKey({
          id: 'k-expired',
          label: '已过期密钥',
          expires_at: '2020-01-01T00:00:00Z',
          route_group_id: 'group-c',
          route_group_name: '研发 C 组',
          route_group_status: 'no_model_grants',
        }),
      ],
    });
    renderWithProviders(<ApiKeysPage />);

    await screen.findByText('未绑定密钥');
    expect(
      screen.getByRole('columnheader', { name: '关联组' }),
    ).toBeInTheDocument();

    const rowOf = (label: string) => {
      const row = screen.getByText(label).closest('tr');
      expect(row).not.toBeNull();
      return within(row as HTMLTableRowElement);
    };

    expect(rowOf('未绑定密钥').getByText('跟随用户组')).toBeInTheDocument();
    expect(rowOf('未绑定密钥').getByText('有效')).toBeInTheDocument();

    expect(rowOf('正常绑定密钥').getByText('研发 A 组')).toBeInTheDocument();
    expect(rowOf('正常绑定密钥').getByText('有效')).toBeInTheDocument();

    const membershipRow = rowOf('成员失效密钥');
    expect(membershipRow.getByText('研发 B 组')).toBeInTheDocument();
    expect(membershipRow.getByText('组关系失效')).toBeInTheDocument();
    expect(membershipRow.getByText(/不会自动回退/)).toBeInTheDocument();
    expect(membershipRow.queryByText('有效')).not.toBeInTheDocument();

    const noGrantsRow = rowOf('无模型授权密钥');
    expect(noGrantsRow.getByText('研发 C 组')).toBeInTheDocument();
    expect(noGrantsRow.getByText('组暂无模型授权')).toBeInTheDocument();
    expect(noGrantsRow.queryByText('有效')).not.toBeInTheDocument();

    const revokedRow = rowOf('已撤销密钥');
    expect(revokedRow.getByText('已撤销')).toBeInTheDocument();
    expect(revokedRow.queryByText('组关系失效')).not.toBeInTheDocument();
    expect(revokedRow.getByText('研发 B 组')).toBeInTheDocument();

    const expiredRow = rowOf('已过期密钥');
    expect(expiredRow.getByText('已过期')).toBeInTheDocument();
    expect(expiredRow.queryByText('组暂无模型授权')).not.toBeInTheDocument();
    expect(expiredRow.getByText('研发 C 组')).toBeInTheDocument();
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
