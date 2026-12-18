import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { AssetSummary } from '../assets/types';
import { SessionContext } from '../auth/session-context';
import type { Role, Session } from '../auth/types';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { AccessGovernancePage } from './AccessGovernancePage';
import { apiKeyPolicyRule } from './policy';
import type { Group } from './types';

const enabledModel: AssetSummary = {
  id: 'model-enabled',
  kind: 'model',
  name: 'model-enabled',
  status: 'enabled',
  created_at: '2026-12-12T00:00:00Z',
  updated_at: '2026-12-12T00:00:00Z',
};

const disabledModel: AssetSummary = {
  ...enabledModel,
  id: 'model-disabled',
  name: 'model-disabled',
  status: 'disabled',
  disabled_at: '2026-12-13T00:00:00Z',
};

const financeGroup: Group = {
  id: 'group-finance',
  name: '财务组',
  model_ids: ['model-disabled'],
};

function sessionWithRoles(roles: Role[]): Session {
  return {
    user: {
      id: 'current-admin',
      subject: 'current-admin',
      email: 'admin@example.com',
      display_name: '当前管理员',
      status: 'active',
      roles,
      last_login_at: null,
    },
    expires_at: '2026-12-17T23:00:00Z',
  };
}

type FetchHandler = (
  path: string,
  init?: RequestInit,
) => Response | Promise<Response> | undefined;

function stubGovernanceFetch(
  handler?: FetchHandler,
  options?: { groups?: Group[]; tenantEnabled?: boolean },
) {
  const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    const path = String(input);
    const custom = await handler?.(path, init);
    if (custom) return custom;
    const url = new URL(path, 'http://localhost');
    if (url.pathname === '/api/admin/v1/tenant/api-key-policy') {
      return jsonResponse({ enabled: options?.tenantEnabled ?? true });
    }
    if (url.pathname === '/api/admin/v1/groups') {
      return jsonResponse({ items: options?.groups ?? [financeGroup] });
    }
    if (url.pathname === '/api/admin/v1/models') {
      return jsonResponse({
        items: [enabledModel, disabledModel],
        page: 1,
        page_size: 100,
        total: 2,
      });
    }
    throw new Error(`Unexpected request: ${init?.method ?? 'GET'} ${path}`);
  });
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

function renderPage(roles: Role[] = ['platform_admin']) {
  return renderWithProviders(
    <SessionContext.Provider value={sessionWithRoles(roles)}>
      <AccessGovernancePage />
    </SessionContext.Provider>,
  );
}

describe('AccessGovernancePage', () => {
  it('explains OR semantics and confirms before disabling the tenant policy', async () => {
    const user = userEvent.setup();
    const fetchMock = stubGovernanceFetch((path, init) => {
      if (
        path === '/api/admin/v1/tenant/api-key-policy' &&
        init?.method === 'PUT'
      ) {
        return jsonResponse({ enabled: false });
      }
      return undefined;
    });
    renderPage();

    expect(await screen.findByText(apiKeyPolicyRule)).toBeInTheDocument();
    const policySwitch = await screen.findByRole('switch', {
      name: '租户 API Key 策略',
    });
    expect(policySwitch).toBeChecked();
    await user.click(policySwitch);

    expect(
      await screen.findByText('确认关闭租户访问密钥策略'),
    ).toBeInTheDocument();
    expect(
      fetchMock.mock.calls.filter(([, init]) => init?.method === 'PUT'),
    ).toHaveLength(0);

    await user.click(screen.getByRole('button', { name: '确认关闭' }));

    expect(
      await screen.findByText('租户策略已由后端确认更新'),
    ).toBeInTheDocument();
    const put = fetchMock.mock.calls.find(([, init]) => init?.method === 'PUT');
    expect(put?.[0]).toBe('/api/admin/v1/tenant/api-key-policy');
    expect(JSON.parse(String(put?.[1]?.body))).toEqual({ enabled: false });
    expect(
      screen.getByRole('switch', { name: '租户 API Key 策略' }),
    ).not.toBeChecked();
  });

  it('includes disabled models and preserves the complete draft across save failure', async () => {
    const user = userEvent.setup();
    let saveAttempts = 0;
    const fetchMock = stubGovernanceFetch((path, init) => {
      if (
        path === '/api/admin/v1/groups/group-finance/model-grants' &&
        init?.method === 'PUT'
      ) {
        saveAttempts += 1;
        if (saveAttempts === 1) {
          return jsonResponse(
            { error: { code: 'unavailable', message: 'store unavailable' } },
            503,
          );
        }
        return jsonResponse({
          ...financeGroup,
          model_ids: ['model-disabled', 'model-enabled'],
        });
      }
      return undefined;
    });
    renderPage();

    expect(
      (await screen.findAllByText(/model-disabled（已禁用）/)).length,
    ).toBeGreaterThan(0);
    const modelRequest = fetchMock.mock.calls.find(([path]) =>
      String(path).startsWith('/api/admin/v1/models?'),
    );
    expect(
      new URL(
        String(modelRequest?.[0]),
        'http://localhost',
      ).searchParams.has('status'),
    ).toBe(false);

    const editor = await screen.findByLabelText('编辑 财务组 模型授权');
    await user.click(editor);
    await user.click(
      await screen.findByText('model-enabled', {
        selector: '.ant-select-item-option-content',
      }),
    );
    await user.click(screen.getByRole('button', { name: '保存 财务组 授权' }));

    expect(
      await screen.findByText('财务组 授权保存失败，草稿已保留'),
    ).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '保存 财务组 授权' }));
    expect(
      await screen.findByText('财务组 授权已由后端确认更新'),
    ).toBeInTheDocument();

    const saves = fetchMock.mock.calls.filter(
      ([path, init]) =>
        path === '/api/admin/v1/groups/group-finance/model-grants' &&
        init?.method === 'PUT',
    );
    expect(saves).toHaveLength(2);
    for (const [, init] of saves) {
      expect(JSON.parse(String(init?.body))).toEqual({
        model_ids: ['model-disabled', 'model-enabled'],
      });
    }
  }, 15000);

  it('shows an explicit empty-group state and hides writes from non-admins', async () => {
    const fetchMock = stubGovernanceFetch(undefined, { groups: [] });
    renderPage(['auditor']);

    expect(
      await screen.findByText('当前角色不能查看用户组模型授权'),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole('switch', { name: '租户 API Key 策略' }),
    ).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /保存.*授权/ })).toBeNull();
    expect(
      fetchMock.mock.calls.some(([path]) =>
        String(path).startsWith('/api/admin/v1/groups'),
      ),
    ).toBe(false);
    expect(
      fetchMock.mock.calls.some(([path]) =>
        String(path).startsWith('/api/admin/v1/models'),
      ),
    ).toBe(false);
  });

  it('keeps unknown existing grant IDs visible instead of dropping them', async () => {
    stubGovernanceFetch(undefined, {
      groups: [{ ...financeGroup, model_ids: ['removed-model'] }],
    });
    renderPage();

    expect(
      (await screen.findAllByText(/removed-model（目录中不存在）/)).length,
    ).toBeGreaterThan(0);
    expect(
      await screen.findByText('存在目录外的历史模型授权'),
    ).toBeInTheDocument();
    expect(screen.getByText(/显式移除这些历史授权后再保存/)).toBeInTheDocument();
    await waitFor(() => {
      expect(
        screen.getByLabelText('编辑 财务组 模型授权'),
      ).toBeInTheDocument();
    });
  });
});
