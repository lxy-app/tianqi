import { configure, fireEvent, screen, waitFor, within } from '@testing-library/react';

configure({ asyncUtilTimeout: 10_000 });
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import type { Role } from '../auth/types';
import { SessionContext } from '../auth/session-context';
import type { Session } from '../auth/types';
import type { Group } from '../governance/types';
import { emptyResponse, jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { GroupsPage } from './GroupsPage';

function sessionWith(roles: Role[]): Session {
  return {
    user: {
      id: 'current-user',
      subject: 'subject-current',
      email: 'current@example.com',
      display_name: '当前用户',
      status: 'active',
      roles,
      last_login_at: null,
    },
    expires_at: '2026-12-31T00:00:00Z',
  };
}

function group(overrides: Partial<Group> = {}): Group {
  return {
    id: 'g-local-1',
    name: '研发一组',
    source: 'local',
    member_count: 2,
    model_ids: ['model-1', 'model-2'],
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-20T10:00:00Z',
    ...overrides,
  };
}

interface StubOptions {
  groups: Group[];
  onPostGroup?: (name: string) => Response | undefined;
  onPutGroup?: (id: string, name: string) => Response | undefined;
  onDeleteGroup?: (id: string) => Response | undefined;
  onListGroups?: () => Response | undefined;
}

function stubGroupListBackend(options: StubOptions) {
  const state = { groups: [...options.groups] };
  const calls: { method: string; path: string; body?: unknown }[] = [];
  const fetchMock = vi.fn(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), 'http://localhost');
      const path = decodeURIComponent(url.pathname);
      const method = (init?.method ?? 'GET').toUpperCase();
      const body =
        init?.body && typeof init.body === 'string'
          ? (JSON.parse(init.body) as unknown)
          : undefined;
      calls.push({ method, path, body });

      if (path === '/api/admin/v1/tenants' && method === 'GET') {
        return jsonResponse({
          items: [
            {
              id: 'tenant-default-uuid',
              slug: 'default',
              name: '默认租户',
              status: 'active',
            },
          ],
          page: 1,
          page_size: 100,
          total: 1,
        });
      }

      if (path === '/api/admin/v1/groups' && method === 'GET') {
        const custom = options.onListGroups?.();
        if (custom) return custom;
        return jsonResponse({ items: state.groups });
      }
      if (path === '/api/admin/v1/groups' && method === 'POST') {
        const name = (body as { name: string }).name;
        const custom = options.onPostGroup?.(name);
        if (custom) return custom;
        const created = group({
          id: `g-created-${state.groups.length + 1}`,
          name,
          source: 'local',
          member_count: 0,
          model_ids: [],
        });
        state.groups = [...state.groups, created];
        return jsonResponse(created, 201);
      }

      const groupMatch = /^\/api\/admin\/v1\/groups\/([^/]+)$/.exec(path);
      if (groupMatch && method === 'PUT') {
        const id = groupMatch[1];
        const name = (body as { name: string }).name;
        const custom = options.onPutGroup?.(id, name);
        if (custom) return custom;
        const target = state.groups.find((item) => item.id === id);
        if (!target) {
          return jsonResponse(
            { error: { code: 'not_found', message: '分组不存在' } },
            404,
          );
        }
        const updated: Group = {
          ...target,
          name,
          updated_at: '2026-12-21T00:00:00Z',
        };
        state.groups = state.groups.map((item) =>
          item.id === id ? updated : item,
        );
        return jsonResponse(updated);
      }

      const deleteMatch = /^\/api\/admin\/v1\/groups\/([^/]+)\/delete$/.exec(
        path,
      );
      if (deleteMatch && method === 'POST') {
        const id = deleteMatch[1];
        const custom = options.onDeleteGroup?.(id);
        if (custom) return custom;
        state.groups = state.groups.filter((item) => item.id !== id);
        return emptyResponse(204);
      }

      return jsonResponse(
        { error: { code: 'not_found', message: `unexpected ${method} ${path}` } },
        404,
      );
    },
  );
  vi.stubGlobal('fetch', fetchMock);
  return { fetchMock, state, calls };
}

function renderGroups(roles: Role[] = ['platform_admin']) {
  return renderWithProviders(
    <SessionContext.Provider value={sessionWith(roles)}>
      <MemoryRouter initialEntries={['/admin/groups']}>
        <Routes>
          <Route path="/admin/groups" element={<GroupsPage />} />
          <Route
            path="/admin/groups/:groupId"
            element={<div>详情子路由</div>}
          />
        </Routes>
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

function rowWithLink(href: string): HTMLElement {
  const link = screen
    .getAllByRole('link')
    .find((item) => item.getAttribute('href') === href);
  const row = link?.closest('tr');
  if (!(row instanceof HTMLElement)) {
    throw new Error(`Table row with link ${href} not found`);
  }
  return row;
}

describe('GroupsPage', () => {
  it('renders required columns, source badges, counts and IdP read-only actions', async () => {
    stubGroupListBackend({
      groups: [
        group({ id: 'g-local-1', name: '研发一组', source: 'local', model_ids: ['model-1', 'model-2', 'model-3'] }),
        group({
          id: 'g-idp-1',
          name: '研发一组',
          source: 'idp',
          member_count: 30,
          model_ids: ['model-1'],
        }),
      ],
    });
    renderGroups();

    expect(await screen.findByRole('columnheader', { name: '成员数' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '来源' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '授权模型数' })).toBeInTheDocument();
    expect(screen.getByRole('columnheader', { name: '更新时间' })).toBeInTheDocument();

    const localLinks = screen.getAllByRole('link', { name: '研发一组' });
    expect(localLinks.map((link) => link.getAttribute('href'))).toEqual([
      '/admin/groups/g-local-1',
      '/admin/groups/g-idp-1',
    ]);

    const localRow = rowWithLink('/admin/groups/g-local-1');
    const idpRow = rowWithLink('/admin/groups/g-idp-1');

    const localCells = within(localRow).getAllByRole('cell');
    expect(within(localRow).getByText('本地组')).toBeInTheDocument();
    expect(localCells[2]).toHaveTextContent('2');
    expect(localCells[3]).toHaveTextContent('3');
    expect(within(localRow).getByRole('button', { name: /改\s*名/ })).toBeInTheDocument();
    expect(within(localRow).getByRole('button', { name: /删\s*除/ })).toBeInTheDocument();

    const idpCells = within(idpRow).getAllByRole('cell');
    expect(within(idpRow).getByText('IdP 只读')).toBeInTheDocument();
    expect(idpCells[2]).toHaveTextContent('30');
    expect(idpCells[3]).toHaveTextContent('1');
    expect(
      within(idpRow).queryByRole('button', { name: /改\s*名/ }),
    ).toBeNull();
    expect(
      within(idpRow).queryByRole('button', { name: /删\s*除/ }),
    ).toBeNull();
    expect(
      screen.queryByRole('button', { name: /编辑 IdP/ }),
    ).toBeNull();
  });

  it('creates a local group with trimmed name and shows confirmation', async () => {
    const user = userEvent.setup();
    const { calls } = stubGroupListBackend({
      groups: [group({ id: 'g-local-1', name: '研发一组' })],
    });
    renderGroups();

    await screen.findByText('研发一组');
    await user.click(screen.getByRole('button', { name: '新建本地组' }));

    const dialog = await screen.findByRole('dialog');
    const createButton = within(dialog).getByRole('button', { name: /^创\s*建$/ });
    expect(createButton).toBeDisabled();

    fireEvent.change(within(dialog).getByLabelText('组名称'), {
      target: { value: '  平台本地组  ' },
    });
    expect(createButton).toBeEnabled();
    await user.click(createButton);

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls).toContainEqual(
      expect.objectContaining({
        method: 'POST',
        path: '/api/admin/v1/groups',
        body: { name: '平台本地组' },
      }),
    );
    expect(await screen.findByText('本地组「平台本地组」已创建')).toBeInTheDocument();
    expect(screen.getAllByRole('link', { name: '平台本地组' }).length).toBeGreaterThan(0);
  });

  it('rejects invalid local group names client-side before calling POST', async () => {
    const user = userEvent.setup();
    const { calls } = stubGroupListBackend({ groups: [] });
    renderGroups();

    await user.click(
      await screen.findByRole('button', { name: '新建本地组' }),
    );
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('组名称'), {
      target: { value: '组'.repeat(34) },
    });

    expect(within(dialog).getByText(/100 字节/)).toBeInTheDocument();
    expect(
      within(dialog).getByRole('button', { name: /^创\s*建$/ }),
    ).toBeDisabled();
    expect(
      calls.filter((call) => call.method === 'POST'),
    ).toHaveLength(0);
  });

  it('keeps create draft and shows error when backend returns 409', async () => {
    const user = userEvent.setup();
    stubGroupListBackend({
      groups: [],
      onPostGroup: () =>
        jsonResponse(
          { error: { code: 'group_conflict', message: '同名本地组已存在' } },
          409,
        ),
    });
    renderGroups();

    await user.click(
      await screen.findByRole('button', { name: '新建本地组' }),
    );
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('组名称'), {
      target: { value: '重名本地组' },
    });
    await user.click(within(dialog).getByRole('button', { name: /^创\s*建$/ }));

    expect(
      await within(dialog).findByText('创建分组失败，输入草稿已保留'),
    ).toBeInTheDocument();
    expect(within(dialog).getByText(/同名本地组已存在/)).toBeInTheDocument();
    expect(within(dialog).getByLabelText('组名称')).toHaveValue('重名本地组');
  });

  it('renames a local group by ID without touching same-name IdP group', async () => {
    const user = userEvent.setup();
    const { calls } = stubGroupListBackend({
      groups: [
        group({ id: 'g-local-1', name: '同名组', source: 'local' }),
        group({ id: 'g-idp-1', name: '同名组', source: 'idp' }),
      ],
    });
    renderGroups();

    await screen.findAllByText('同名组');
    const localRow = rowWithLink('/admin/groups/g-local-1');

    await user.click(within(localRow).getByRole('button', { name: /改\s*名/ }));
    const dialog = await screen.findByRole('dialog');
    const input = within(dialog).getByLabelText('组名称');
    expect(input).toHaveValue('同名组');

    fireEvent.change(input, { target: { value: '本地改名后' } });
    await user.click(within(dialog).getByRole('button', { name: '保存名称' }));

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls).toContainEqual(
      expect.objectContaining({
        method: 'PUT',
        path: '/api/admin/v1/groups/g-local-1',
        body: { name: '本地改名后' },
      }),
    );
    expect(await screen.findByText('本地改名后')).toBeInTheDocument();
    expect(screen.getAllByText('同名组').length).toBe(1);
  });

  it('keeps rename draft after failure and allows retry', async () => {
    const user = userEvent.setup();
    let failNext = true;
    stubGroupListBackend({
      groups: [group({ id: 'g-local-1', name: '旧名称' })],
      onPutGroup: () => {
        if (failNext) {
          return jsonResponse(
            { error: { code: 'conflict', message: '同来源名称冲突' } },
            409,
          );
        }
        return undefined;
      },
    });
    renderGroups();

    await user.click(
      await screen.findByRole('button', { name: /改\s*名/ }),
    );
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(within(dialog).getByLabelText('组名称'), {
      target: { value: '尝试新名称' },
    });
    await user.click(within(dialog).getByRole('button', { name: '保存名称' }));

    expect(
      await within(dialog).findByText('改名失败，草稿已保留'),
    ).toBeInTheDocument();
    expect(within(dialog).getByLabelText('组名称')).toHaveValue('尝试新名称');

    failNext = false;
    await user.click(within(dialog).getByRole('button', { name: '保存名称' }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(await screen.findByText('尝试新名称')).toBeInTheDocument();
  });

  it('confirms empty local group deletion after reference risk notice and removes on 204', async () => {
    const user = userEvent.setup();
    const { calls } = stubGroupListBackend({
      groups: [
        group({
          id: 'g-empty',
          name: '空本地组',
          source: 'local',
          member_count: 0,
          model_ids: [],
        }),
        group({ id: 'g-idp', name: 'IdP 组', source: 'idp' }),
      ],
    });
    renderGroups();

    await screen.findByText('空本地组');
    const emptyRow = rowWithLink('/admin/groups/g-empty');

    await user.click(within(emptyRow).getByRole('button', { name: /删\s*除/ }));
    const dialog = await screen.findByRole('dialog');

    expect(within(dialog).getByText('删除前请确认引用风险')).toBeInTheDocument();
    for (const keyword of [
      '用户成员',
      '模型授权',
      'API Key',
      'MCP 策略',
      '历史 Messages 调用归因',
    ]) {
      expect(dialog.textContent).toContain(keyword);
    }

    const okButton = within(dialog).getByRole('button', { name: '确认删除' });
    expect(okButton).toBeDisabled();

    fireEvent.change(
      within(dialog).getByLabelText('输入组名确认删除'),
      { target: { value: '错的名字' } },
    );
    expect(okButton).toBeDisabled();

    fireEvent.change(
      within(dialog).getByLabelText('输入组名确认删除'),
      { target: { value: '空本地组' } },
    );
    expect(okButton).toBeEnabled();
    await user.click(okButton);

    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
    expect(calls).toContainEqual(
      expect.objectContaining({
        method: 'POST',
        path: '/api/admin/v1/groups/g-empty/delete',
      }),
    );
    expect(screen.queryByRole('link', { name: '空本地组' })).toBeNull();
  });

  it('keeps delete modal and confirmation draft on 409 reference conflict', async () => {
    const user = userEvent.setup();
    stubGroupListBackend({
      groups: [group({ id: 'g-used', name: '被引用组', member_count: 0, model_ids: [] })],
      onDeleteGroup: () =>
        jsonResponse(
          { error: { code: 'group_in_use', message: '分组仍被 Route 引用' } },
          409,
        ),
    });
    renderGroups();

    await user.click(await screen.findByRole('button', { name: /删\s*除/ }));
    const dialog = await screen.findByRole('dialog');
    fireEvent.change(
      within(dialog).getByLabelText('输入组名确认删除'),
      { target: { value: '被引用组' } },
    );
    await user.click(within(dialog).getByRole('button', { name: '确认删除' }));

    expect(
      await within(dialog).findByText(/删除被后端拒绝（409/),
    ).toBeInTheDocument();
    expect(within(dialog).getByText(/分组仍被 Route 引用/)).toBeInTheDocument();
    expect(within(dialog).getByLabelText('输入组名确认删除')).toHaveValue(
      '被引用组',
    );
    expect(screen.getByRole('link', { name: '被引用组' })).toBeInTheDocument();
  });

  it('shows loading, retryable error, and empty states in sequence', async () => {
    const user = userEvent.setup();
    let mode: 'loading' | 'error' | 'empty' = 'loading';
    let resolveInitial: ((response: Response) => void) | undefined;
    const initialPromise = new Promise<Response>((resolve) => {
      resolveInitial = resolve;
    });

    vi.stubGlobal(
      'fetch',
      vi.fn(async () => {
        if (mode === 'loading') return initialPromise;
        if (mode === 'error') {
          return jsonResponse(
            { error: { code: 'internal', message: '数据库连接失败' } },
            500,
          );
        }
        return jsonResponse({ items: [] });
      }),
    );

    renderGroups();
    expect(await screen.findByRole('status')).toHaveTextContent(
      '正在加载分组列表',
    );

    mode = 'error';
    resolveInitial?.(
      jsonResponse({ error: { code: 'internal', message: '数据库连接失败' } }, 500),
    );
    expect(await screen.findByText('无法加载分组列表')).toBeInTheDocument();
    expect(screen.getByText('数据库连接失败')).toBeInTheDocument();

    mode = 'empty';
    const errorAlert = screen
      .getByText('无法加载分组列表')
      .closest('.ant-alert') as HTMLElement;
    await user.click(within(errorAlert).getByRole('button'));
    expect(await screen.findByText(/暂无分组/)).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: '新建本地组' }),
    ).toBeEnabled();
  });
});

describe('GroupsPage permissions', () => {
  it.each([
    { label: 'viewer', roles: ['viewer'] as Role[] },
    { label: 'auditor', roles: ['auditor'] as Role[] },
    { label: 'viewer+auditor', roles: ['viewer', 'auditor'] as Role[] },
    { label: 'no-role', roles: [] as Role[] },
  ])(
    'renders forbidden without any groups/members/users requests for $label',
    async ({ roles }) => {
      const fetchMock = vi.fn();
      vi.stubGlobal('fetch', fetchMock);
      renderGroups(roles);

      expect(await screen.findByText('无权访问')).toBeInTheDocument();
      expect(fetchMock).not.toHaveBeenCalled();
    },
  );
});
