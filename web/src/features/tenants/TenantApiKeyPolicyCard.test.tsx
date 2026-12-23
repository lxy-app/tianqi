import type { PropsWithChildren } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { configure, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { App as AntdApp, ConfigProvider } from 'antd';
import { describe, expect, it, vi } from 'vitest';
import { ThemeProvider } from '../../app/theme';
import { jsonResponse } from '../../test/http';
import { apiKeyPolicyRule } from '../governance/policy';
import {
  tenantApiKeyPolicyQueryKey as governanceTenantApiKeyPolicyQueryKey,
  userTenantApiKeyPolicyQueryKey,
} from '../governance/queries';
import { tenantDetailQueryKey } from './queries';
configure({ asyncUtilTimeout: 20_000 });
vi.setConfig({ testTimeout: 60_000 });
import { TenantApiKeyPolicyCard } from './TenantApiKeyPolicyCard';
import type { TenantResponse } from './types';

const baseTenant: TenantResponse = {
  id: 'tenant-1',
  slug: 'team-a',
  name: '研发一组',
  description: null,
  status: 'active',
  api_keys_enabled: false,
  counts: {
    user_count: 3,
    active_user_count: 2,
    model_count: 4,
    channel_count: 2,
    mcp_service_count: 1,
  },
  created_at: '2026-12-12T01:00:00Z',
  updated_at: '2026-12-12T01:00:00Z',
  disabled_at: null,
};

function stubPolicyFetch(
  tenant: TenantResponse,
  options?: {
    initialEnabled?: boolean;
    putHandler?: (enabled: boolean, attempt: number) => Response | Promise<Response>;
  },
) {
  let currentEnabled = options?.initialEnabled ?? tenant.api_keys_enabled;
  let putAttempts = 0;
  const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input), 'http://localhost');
    const method = init?.method ?? 'GET';
    if (url.pathname === `/api/admin/v1/tenants/${tenant.id}/api-key-policy`) {
      if (method === 'GET') {
        return jsonResponse({ enabled: currentEnabled });
      }
      if (method === 'PUT') {
        putAttempts += 1;
        const body = JSON.parse(String(init?.body)) as { enabled: boolean };
        if (options?.putHandler) {
          const custom = await options.putHandler(body.enabled, putAttempts);
          if (!custom.ok) return custom;
          const parsed = (await custom.json()) as { enabled: boolean };
          currentEnabled = parsed.enabled;
          return jsonResponse({ enabled: currentEnabled });
        }
        currentEnabled = body.enabled;
        return jsonResponse({ enabled: currentEnabled });
      }
    }
    if (url.pathname === `/api/admin/v1/tenants/${tenant.id}` && method === 'GET') {
      return jsonResponse({ ...tenant, api_keys_enabled: currentEnabled });
    }
    throw new Error(`Unexpected request: ${method} ${url.pathname}`);
  });
  vi.stubGlobal('fetch', fetchMock);
  return { fetchMock, putCount: () => putAttempts };
}

function renderCard(tenant: TenantResponse, canWrite = true) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  queryClient.setQueryData(tenantDetailQueryKey(tenant.id), tenant);
  queryClient.setQueryData(
    governanceTenantApiKeyPolicyQueryKey,
    { enabled: false },
  );
  queryClient.setQueryData(
    userTenantApiKeyPolicyQueryKey('user-42'),
    { enabled: false },
  );

  function Wrapper({ children }: PropsWithChildren) {
    return (
      <ThemeProvider>
        <ConfigProvider>
          <AntdApp>
            <QueryClientProvider client={queryClient}>
              {children}
            </QueryClientProvider>
          </AntdApp>
        </ConfigProvider>
      </ThemeProvider>
    );
  }

  render(
    <TenantApiKeyPolicyCard tenant={tenant} canWrite={canWrite} />,
    { wrapper: Wrapper },
  );
  return queryClient;
}

describe('TenantApiKeyPolicyCard', () => {
  it('loads {enabled} and reuses governance policy copy and rule', async () => {
    const { fetchMock } = stubPolicyFetch(baseTenant, { initialEnabled: true });
    renderCard(baseTenant);

    expect(await screen.findByText(apiKeyPolicyRule)).toBeInTheDocument();
    const switchEl = await screen.findByRole('switch', {
      name: '租户 API Key 策略',
    });
    await waitFor(() => expect(switchEl).toHaveAttribute('aria-checked', 'true'));
    expect(screen.getByText('允许租户用户创建 API Key')).toBeInTheDocument();
    expect(String(fetchMock.mock.calls[0][0])).toBe(
      '/api/admin/v1/tenants/tenant-1/api-key-policy',
    );
  });

  it('enables immediately and updates cached tenant api_keys_enabled', async () => {
    const user = userEvent.setup({ delay: null });
    const { putCount } = stubPolicyFetch(baseTenant, { initialEnabled: false });
    const queryClient = renderCard(baseTenant);

    const switchEl = await screen.findByRole('switch', {
      name: '租户 API Key 策略',
    });
    await user.click(switchEl);

    expect(
      await screen.findByText('租户策略已由后端确认更新'),
    ).toBeInTheDocument();
    expect(putCount()).toBe(1);
    expect(screen.queryByText('确认关闭租户访问密钥策略')).toBeNull();
    await waitFor(() => expect(switchEl).toHaveAttribute('aria-checked', 'true'));
    expect(
      queryClient.getQueryData<TenantResponse>(tenantDetailQueryKey(baseTenant.id))
        ?.api_keys_enabled,
    ).toBe(true);
  });

  it('requires confirmation before disabling and sends no PUT until confirmed', async () => {
    const user = userEvent.setup({ delay: null });
    const tenant = { ...baseTenant, api_keys_enabled: true };
    const { putCount } = stubPolicyFetch(tenant, { initialEnabled: true });
    renderCard(tenant);

    const switchEl = await screen.findByRole('switch', {
      name: '租户 API Key 策略',
    });
    await waitFor(() => expect(switchEl).toHaveAttribute('aria-checked', 'true'));

    await user.click(switchEl);
    const dialog = await screen.findByRole('dialog', {
      name: '确认关闭租户访问密钥策略',
    });
    expect(dialog).toHaveTextContent(apiKeyPolicyRule);
    expect(putCount()).toBe(0);

    // Cancel keeps the policy unchanged.
    await user.click(screen.getByRole('button', { name: /取\s*消/ }));
    await waitFor(() =>
      expect(screen.queryByText('确认关闭租户访问密钥策略')).toBeNull(),
    );
    expect(putCount()).toBe(0);

    await user.click(switchEl);
    await screen.findByRole('dialog', { name: '确认关闭租户访问密钥策略' });
    await user.click(screen.getByRole('button', { name: '确认关闭' }));

    expect(
      await screen.findByText('租户策略已由后端确认更新'),
    ).toBeInTheDocument();
    await waitFor(() => expect(putCount()).toBe(1));
    await waitFor(() => expect(switchEl).toHaveAttribute('aria-checked', 'false'));
  });

  it('invalidates governance tenantApiKeyPolicyQueryKey only for default slug', async () => {
    const user = userEvent.setup({ delay: null });
    const defaultTenant = { ...baseTenant, slug: 'default', name: '默认租户' };
    const { putCount } = stubPolicyFetch(defaultTenant, { initialEnabled: false });
    const queryClient = renderCard(defaultTenant);

    const switchEl = await screen.findByRole('switch', {
      name: '租户 API Key 策略',
    });
    await user.click(switchEl);

    expect(
      await screen.findByText('租户策略已由后端确认更新'),
    ).toBeInTheDocument();
    await waitFor(() => expect(putCount()).toBe(1));
    expect(
      queryClient.getQueryState(governanceTenantApiKeyPolicyQueryKey)
        ?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryData(governanceTenantApiKeyPolicyQueryKey),
    ).toEqual({ enabled: true });
    expect(
      queryClient.getQueryState(userTenantApiKeyPolicyQueryKey('user-42'))
        ?.isInvalidated,
    ).toBe(true);
  });

  it('invalidates user-tenant-api-key-policy for any tenant but legacy key only for default', async () => {
    const user = userEvent.setup({ delay: null });
    stubPolicyFetch(baseTenant, { initialEnabled: false });
    const queryClient = renderCard(baseTenant);

    const switchEl = await screen.findByRole('switch', {
      name: '租户 API Key 策略',
    });
    await user.click(switchEl);

    expect(
      await screen.findByText('租户策略已由后端确认更新'),
    ).toBeInTheDocument();
    expect(
      queryClient.getQueryState(userTenantApiKeyPolicyQueryKey('user-42'))
        ?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(governanceTenantApiKeyPolicyQueryKey)
        ?.isInvalidated,
    ).toBe(false);
    expect(
      queryClient.getQueryData(governanceTenantApiKeyPolicyQueryKey),
    ).toEqual({ enabled: false });
  });

  it('shows unknown outcome warning with refresh button and does not retry PUT', async () => {
    const user = userEvent.setup({ delay: null });
    const { putCount, fetchMock } = stubPolicyFetch(baseTenant, {
      initialEnabled: false,
      putHandler: async () =>
        jsonResponse(
          { error: { code: 'tenant_unavailable', message: '存储暂不可用' } },
          503,
        ),
    });
    renderCard(baseTenant);

    const switchEl = await screen.findByRole('switch', {
      name: '租户 API Key 策略',
    });
    await user.click(switchEl);

    expect(
      await screen.findByText('策略更新结果未知，请先刷新核对'),
    ).toBeInTheDocument();
    expect(screen.getByText(/不会自动重试/)).toBeInTheDocument();
    expect(putCount()).toBe(1);
    expect(switchEl).toHaveAttribute('aria-checked', 'false');

    // Server state changed out-of-band to enabled; refresh should reconcile it.
    fetchMock.mockImplementationOnce(async () => jsonResponse({ enabled: true }));
    await user.click(screen.getByRole('button', { name: '刷新策略核对' }));

    await waitFor(() =>
      expect(switchEl).toHaveAttribute('aria-checked', 'true'),
    );
    expect(screen.queryByText('策略更新结果未知，请先刷新核对')).toBeNull();
    expect(putCount()).toBe(1);
  });

  it('shows read-only tag without toggle when canWrite is false', async () => {
    stubPolicyFetch(baseTenant, { initialEnabled: true });
    renderCard(baseTenant, false);

    expect(await screen.findByText('当前为只读模式')).toBeInTheDocument();
    expect(screen.queryByRole('switch')).toBeNull();
    expect(screen.getByText('已开启')).toBeInTheDocument();
  });
});
