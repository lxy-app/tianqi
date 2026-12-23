import {
  configure,
  fireEvent,
  screen,
  waitFor,
  within,
} from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';
import type { AssetSummary, ChannelModel } from '../assets/types';
import type { Role } from '../auth/types';
import { SessionContext } from '../auth/session-context';
import type { Session } from '../auth/types';
import type { Group, GroupMember } from '../governance/types';
import type { AdminUser } from '../users/types';
import { jsonResponse } from '../../test/http';
import { renderWithProviders } from '../../test/render';
import { MAX_GROUP_MEMBER_PAGES } from './memberDirectory';
import { GroupDetailPage } from './GroupDetailPage';

configure({ asyncUtilTimeout: 12_000 });

function sessionWith(roles: Role[]): Session {
  return {
    user: {
      id: 'current-admin',
      subject: 'subject-admin',
      email: 'admin@example.com',
      display_name: '管理员',
      status: 'active',
      roles,
      last_login_at: null,
    },
    expires_at: '2026-12-31T00:00:00Z',
  };
}

function makeGroup(overrides: Partial<Group> = {}): Group {
  return {
    id: 'g-local',
    name: '研发一组',
    source: 'local',
    member_count: 0,
    model_ids: [],
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-20T00:00:00Z',
    ...overrides,
  };
}

function makeMember(
  index: number,
  overrides: Partial<GroupMember> = {},
): GroupMember {
  return {
    id: `user-${index}`,
    display_name: `成员 ${index}`,
    email: `user${index}@example.com`,
    status: index % 2 === 0 ? 'active' : 'disabled',
    ...overrides,
  };
}

function toAdminUser(member: GroupMember): AdminUser {
  return {
    id: member.id,
    subject: `subject-${member.id}`,
    email: member.email ?? null,
    display_name: member.display_name,
    source: 'oidc',
    tenant: 'default',
    status: member.status,
    roles: [],
    groups: [],
    session_count: 0,
    last_login_at: null,
  };
}

function makeModelSummary(
  id: string,
  name: string,
  displayName: string,
): AssetSummary {
  return {
    id,
    kind: 'model',
    name,
    tenant: 'default',
    display_name: displayName,
    status: 'enabled',
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
  };
}

function makeRouteSummary(overrides: Record<string, unknown>) {
  return {
    id: 'route-default-1',
    kind: 'route',
    name: 'default-route',
    tenant: 'default',
    status: 'enabled',
    created_at: '2026-12-01T00:00:00Z',
    updated_at: '2026-12-01T00:00:00Z',
    model_id: 'm-alpha',
    group_id: null,
    route_priority: null,
    ...overrides,
  } as AssetSummary;
}

const channelModel: ChannelModel = {
  channel_model_id: 'cm-1',
  provider_model_id: 'pm-1',
  upstream_model: 'upstream-alpha',
  disabled: false,
  position: 0,
};

interface DetailBackendOptions {
  groups: Group[];
  membersByGroup: Record<string, GroupMember[]>;
  directoryUsers?: AdminUser[];
  models?: AssetSummary[];
  routes?: AssetSummary[];
  onPutMembers?: (
    groupId: string,
    userIds: string[],
    attempt: number,
  ) => Response | undefined;
  onPutModelGrants?: (
    groupId: string,
    modelIds: string[],
    attempt: number,
  ) => Response | undefined;
}

function stubDetailBackend(options: DetailBackendOptions) {
  const groups = [...options.groups];
  const membersByGroup: Record<string, GroupMember[]> = Object.fromEntries(
    Object.entries(options.membersByGroup).map(([key, list]) => [
      key,
      [...list],
    ]),
  );
  const directoryUsers =
    options.directoryUsers ??
    Object.values(membersByGroup)
      .flat()
      .map(toAdminUser);
  const models = options.models ?? [
    makeModelSummary('m-alpha', 'model-alpha', 'Model Alpha'),
    makeModelSummary('m-beta', 'model-beta', 'Model Beta'),
  ];
  const routes = [...(options.routes ?? [])];

  let memberPutAttempts = 0;
  let grantPutAttempts = 0;

  const fetchMock = vi.fn(
    async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), 'http://localhost');
      const path = decodeURIComponent(url.pathname);
      const method = (init?.method ?? 'GET').toUpperCase();
      const body =
        init?.body && typeof init.body === 'string'
          ? (JSON.parse(init.body) as Record<string, unknown>)
          : undefined;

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
        return jsonResponse({ items: groups });
      }

      if (path === '/api/admin/v1/users' && method === 'GET') {
        const query = (url.searchParams.get('query') ?? '').toLowerCase();
        const page = Number(url.searchParams.get('page') ?? '1');
        const pageSize = Number(url.searchParams.get('page_size') ?? '20');
        const filtered = query
          ? directoryUsers.filter(
              (user) =>
                user.display_name.toLowerCase().includes(query) ||
                (user.email ?? '').toLowerCase().includes(query) ||
                user.subject.toLowerCase().includes(query),
            )
          : directoryUsers;
        const start = (page - 1) * pageSize;
        return jsonResponse({
          items: filtered.slice(start, start + pageSize),
          page,
          page_size: pageSize,
          total: filtered.length,
        });
      }

      const membersMatch = /^\/api\/admin\/v1\/groups\/([^/]+)\/members$/.exec(
        path,
      );
      if (membersMatch) {
        const groupId = membersMatch[1];
        const current = membersByGroup[groupId] ?? [];
        if (method === 'GET') {
          const query = (
            url.searchParams.get('query') ?? ''
          ).toLowerCase();
          const page = Number(url.searchParams.get('page') ?? '1');
          const pageSize = Number(url.searchParams.get('page_size') ?? '20');
          const filtered = query
            ? current.filter(
                (member) =>
                  member.display_name.toLowerCase().includes(query) ||
                  (member.email ?? '').toLowerCase().includes(query),
              )
            : current;
          const start = (page - 1) * pageSize;
          return jsonResponse({
            items: filtered.slice(start, start + pageSize),
            page,
            page_size: pageSize,
            total: filtered.length,
          });
        }
        if (method === 'PUT') {
          memberPutAttempts += 1;
          const userIds = (body as { user_ids: string[] }).user_ids;
          const custom = options.onPutMembers?.(
            groupId,
            userIds,
            memberPutAttempts,
          );
          if (custom) return custom;
          if (current.length >= 0) {
            const nextMembers = userIds.map((userId) => {
              const existing =
                current.find((member) => member.id === userId) ??
                directoryUsers.find((user) => user.id === userId);
              if (existing && 'display_name' in existing) {
                return {
                  id: existing.id,
                  display_name: existing.display_name,
                  email: existing.email ?? null,
                  status: existing.status,
                } satisfies GroupMember;
              }
              return makeMember(0, {
                id: userId,
                display_name: userId,
                email: null,
              });
            });
            membersByGroup[groupId] = nextMembers;
            const index = groups.findIndex((item) => item.id === groupId);
            if (index >= 0) {
              groups[index] = {
                ...groups[index],
                member_count: nextMembers.length,
                updated_at: '2026-12-22T00:00:00Z',
              };
              return jsonResponse(groups[index]);
            }
          }
        }
      }

      const grantsMatch = /^\/api\/admin\/v1\/groups\/([^/]+)\/model-grants$/.exec(
        path,
      );
      if (grantsMatch && method === 'PUT') {
        const groupId = grantsMatch[1];
        grantPutAttempts += 1;
        const modelIds = (body as { model_ids: string[] }).model_ids;
        const custom = options.onPutModelGrants?.(
          groupId,
          modelIds,
          grantPutAttempts,
        );
        if (custom) return custom;
        const index = groups.findIndex((item) => item.id === groupId);
        if (index >= 0) {
          groups[index] = { ...groups[index], model_ids: modelIds };
          return jsonResponse(groups[index]);
        }
      }

      if (path === '/api/admin/v1/models' && method === 'GET') {
        const status = url.searchParams.get('status');
        const filtered = status
          ? models.filter((model) => model.status === status)
          : models;
        return jsonResponse({
          items: filtered,
          page: 1,
          page_size: 100,
          total: filtered.length,
        });
      }

      if (path === '/api/admin/v1/providers' && method === 'GET') {
        return jsonResponse({
          items: [
            {
              id: 'prov-1',
              kind: 'provider',
              name: 'Provider One',
              status: 'enabled',
              created_at: '2026-12-01T00:00:00Z',
              updated_at: '2026-12-01T00:00:00Z',
            },
          ],
          page: 1,
          page_size: 100,
          total: 1,
        });
      }

      if (path === '/api/admin/v1/channels' && method === 'GET') {
        return jsonResponse({
          items: [
            {
              id: 'ch-1',
              kind: 'channel',
              name: 'Channel One',
              status: 'enabled',
              created_at: '2026-12-01T00:00:00Z',
              updated_at: '2026-12-01T00:00:00Z',
            },
          ],
          page: 1,
          page_size: 100,
          total: 1,
        });
      }

      if (path === '/api/admin/v1/channels/ch-1' && method === 'GET') {
        return jsonResponse({
          id: 'ch-1',
          tenant: 'default',
          kind: 'channel',
          name: 'Channel One',
          disabled_at: null,
          created_at: '2026-12-01T00:00:00Z',
          updated_at: '2026-12-01T00:00:00Z',
          definition: {
            provider_id: 'prov-1',
            account_label: null,
            plan_label: null,
            models: [channelModel],
          },
        });
      }

      if (path === '/api/admin/v1/routes' && method === 'GET') {
        const groupId = url.searchParams.get('group_id');
        const modelId = url.searchParams.get('model_id');
        const status = url.searchParams.get('status');
        const page = Number(url.searchParams.get('page') ?? '1');
        const pageSize = Number(url.searchParams.get('page_size') ?? '20');
        const filtered = routes.filter((route) => {
          if (groupId && route.group_id !== groupId) return false;
          if (modelId && route.model_id !== modelId) return false;
          if (status && route.status !== status) return false;
          return true;
        });
        const start = (page - 1) * pageSize;
        return jsonResponse({
          items: filtered.slice(start, start + pageSize),
          page,
          page_size: pageSize,
          total: filtered.length,
        });
      }

      const routeDetailMatch = /^\/api\/admin\/v1\/routes\/([^/]+)$/.exec(path);
      if (routeDetailMatch && method === 'GET') {
        const route = routes.find((item) => item.id === routeDetailMatch[1]);
        if (!route) return jsonResponse({ error: { message: 'not found' } }, 404);
        return jsonResponse({
          id: route.id,
          tenant: 'default',
          kind: 'route',
          name: route.name,
          disabled_at: route.status === 'disabled' ? '2026-12-02T00:00:00Z' : null,
          created_at: route.created_at,
          updated_at: route.updated_at,
          definition: {
            model_id: route.model_id,
            group_id: route.group_id,
            priority: route.route_priority,
            candidates: [
              {
                channel_id: 'ch-1',
                channel_model_id: 'cm-1',
                weight: 10,
              },
            ],
          },
        });
      }

      if (path === '/api/admin/v1/routes' && method === 'POST') {
        const routeId = `route-created-${routes.length + 1}`;
        const asset = {
          id: routeId,
          tenant: 'default',
          kind: 'route',
          name: (body as { name: string }).name,
          disabled_at: null,
          created_at: '2026-12-23T00:00:00Z',
          updated_at: '2026-12-23T00:00:00Z',
          definition: body,
        };
        routes.push({
          id: routeId,
          tenant: 'default',
          kind: 'route',
          name: asset.name,
          status: 'enabled',
          created_at: asset.created_at,
          updated_at: asset.updated_at,
          model_id: (body as { model_id: string }).model_id,
          group_id: (body as { group_id: string | null }).group_id,
          route_priority: (body as { priority: number | null }).priority,
        });
        return jsonResponse({ asset, changed: true }, 201);
      }

      return jsonResponse(
        { error: { code: 'not_found', message: `unhandled ${method} ${path}` } },
        404,
      );
    },
  );
  vi.stubGlobal('fetch', fetchMock);
  return { fetchMock, groups, membersByGroup, routes };
}

function renderDetail(
  groupId = 'g-local',
  roles: Role[] = ['platform_admin'],
  initialEntry = `/admin/groups/${groupId}`,
) {
  return renderWithProviders(
    <SessionContext.Provider value={sessionWith(roles)}>
      <MemoryRouter initialEntries={[initialEntry]}>
        <Routes>
          <Route path="/admin/groups/:groupId" element={<GroupDetailPage />} />
        </Routes>
      </MemoryRouter>
    </SessionContext.Provider>,
  );
}

function memberRowsText(): string {
  return Array.from(document.querySelectorAll('.ant-table-row'))
    .map((row) => row.textContent ?? '')
    .join('|');
}

async function openSelectAndChoose(
  user: ReturnType<typeof userEvent.setup>,
  selectLabel: string,
  optionText: string,
) {
  await user.click(screen.getByLabelText(selectLabel));
  const texts = await screen.findAllByText(optionText);
  const optionContent = texts.find((element) =>
    element.closest('.ant-select-item-option-content'),
  );
  await user.click(optionContent ?? texts[texts.length - 1]);
}

describe('GroupDetailPage - 成员 tab', () => {
  it('paginates and searches current members with status, and renders local multi-select initialized from full member pages', async () => {
    const user = userEvent.setup();
    const allMembers = Array.from({ length: 105 }, (_, index) =>
      makeMember(index, {
        display_name: index === 104 ? '末端成员104' : `成员 ${index}`,
        status: index === 0 ? 'disabled' : 'active',
      }),
    );
    const { fetchMock } = stubDetailBackend({
      groups: [
        makeGroup({ id: 'g-local', member_count: allMembers.length }),
      ],
      membersByGroup: { 'g-local': allMembers },
      directoryUsers: allMembers.map(toAdminUser),
    });

    renderDetail('g-local');

    // Multi-select only renders after full snapshot loaded all 2 pages (105 items).
    const multiSelect = await screen.findByLabelText('组成员多选');
    expect(multiSelect).toBeEnabled();

    await waitFor(() => expect(memberRowsText()).toContain('成员 0'));
    expect(memberRowsText()).not.toContain('末端成员104');
    expect(memberRowsText()).toContain('正常');
    expect(memberRowsText()).toContain('已禁用');

    // Snapshot loaded page 1 and page 2 at page_size=100.
    const snapshotPages = fetchMock.mock.calls
      .map(([input]) => new URL(String(input), 'http://localhost'))
      .filter(
        (url) =>
          url.pathname === '/api/admin/v1/groups/g-local/members' &&
          url.searchParams.get('page_size') === '100',
      )
      .map((url) => url.searchParams.get('page'));
    expect(snapshotPages).toEqual(['1', '2']);

    // Paginate table to page 2.
    const pageTwoLink = document.querySelector('.ant-pagination-item-2 a');
    if (!(pageTwoLink instanceof HTMLElement)) {
      throw new Error('pagination page 2 link not found');
    }
    await user.click(pageTwoLink);
    await waitFor(() => expect(memberRowsText()).toContain('成员 20'));

    // Search via Input.Search button.
    const searchInput = screen.getByLabelText('搜索组成员');
    fireEvent.change(searchInput, { target: { value: '104' } });
    const searchWrap = searchInput.closest('.ant-input-search');
    if (!(searchWrap instanceof HTMLElement)) throw new Error('no search wrap');
    await user.click(
      within(searchWrap).getByRole('button', { name: 'search' }),
    );

    await waitFor(() => {
      expect(memberRowsText()).toContain('末端成员104');
      expect(memberRowsText()).not.toContain('成员 20');
    });
  });

  it('replaces full membership via directory multi-select across search pages without losing unloaded members', async () => {
    const user = userEvent.setup();
    const directoryUsers = Array.from({ length: 130 }, (_, index) =>
      toAdminUser(
        makeMember(index, {
          display_name:
            index === 129 ? '远端搜索用户' : `普通用户 ${index}`,
          status: index === 129 ? 'active' : index % 2 === 0 ? 'active' : 'disabled',
        }),
      ),
    );
    // Group currently has u-0, u-1 and u-104 (u-104 only exists beyond small pages/search).
    const initialMembers = [0, 1, 104].map((index) => {
      const userItem = directoryUsers[index];
      return {
        id: userItem.id,
        display_name: userItem.display_name,
        email: userItem.email ?? null,
        status: userItem.status,
      };
    });

    const { fetchMock } = stubDetailBackend({
      groups: [makeGroup({ id: 'g-local', member_count: 3 })],
      membersByGroup: { 'g-local': initialMembers },
      directoryUsers,
    });

    renderDetail('g-local');
    await screen.findByLabelText('组成员多选');

    // Search user directory via Select input (debounced 300ms + backend query).
    const selectInput = screen.getByLabelText('组成员多选');
    await user.click(selectInput);
    await user.type(selectInput, '远端搜索');

    await waitFor(
      () => {
        expect(screen.getAllByText('远端搜索用户').length).toBeGreaterThan(0);
      },
      { timeout: 10_000 },
    );

    // Click the dropdown option for 远端搜索用户.
    const optionNodes = screen
      .getAllByText('远端搜索用户')
      .filter((el) => el.closest('.ant-select-item-option-content'));
    expect(optionNodes.length).toBeGreaterThan(0);
    await user.click(optionNodes[0]);

    // Remove initial member 普通用户 1 via its selected tag close icon.
    const tags = Array.from(
      document.querySelectorAll('.ant-select-selection-item'),
    );
    const tagOne = tags.find((el) =>
      el.textContent?.includes('普通用户 1'),
    );
    const closeIcon = tagOne?.querySelector('.ant-select-selection-item-remove');
    if (!(closeIcon instanceof HTMLElement)) {
      throw new Error('tag close icon not found for 普通用户 1');
    }
    await user.click(closeIcon);

    // Before saving, save button enabled; press save.
    const saveButton = screen.getByRole('button', { name: '保存成员' });
    expect(saveButton).toBeEnabled();
    await user.click(saveButton);

    await waitFor(() => {
      const putCalls = fetchMock.mock.calls.filter(
        ([input, init]) =>
          String(input).startsWith(
            '/api/admin/v1/groups/g-local/members',
          ) && init?.method === 'PUT',
      );
      expect(putCalls).toHaveLength(1);
    });

    const putCall = fetchMock.mock.calls.find(
      ([input, init]) =>
        String(input).startsWith('/api/admin/v1/groups/g-local/members') &&
        init?.method === 'PUT',
    );
    const sentBody = JSON.parse(String(putCall?.[1]?.body)) as Record<
      string,
      unknown
    >;
    expect(Object.keys(sentBody)).toEqual(['user_ids']);
    const sentIds = sentBody.user_ids as string[];
    // u-104 preserved even though it was not in search results, u-1 removed, u-129 added.
    expect(new Set(sentIds)).toEqual(
      new Set(['user-0', 'user-104', 'user-129']),
    );

    expect(
      await screen.findByText('成员已由后端确认更新（全量替换完成）'),
    ).toBeInTheDocument();
  }, 90_000);

  it('clears all members with user_ids: [] and updates member table and count', async () => {
    const user = userEvent.setup();
    const initial = [makeMember(1), makeMember(2)];
    const { fetchMock } = stubDetailBackend({
      groups: [makeGroup({ id: 'g-local', member_count: 2 })],
      membersByGroup: { 'g-local': initial },
      directoryUsers: initial.map(toAdminUser),
    });

    renderDetail('g-local');
    await screen.findByLabelText('组成员多选');

    await user.click(screen.getByRole('button', { name: '清空成员' }));
    expect(await screen.findByText('当前成员草稿为空')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '保存成员' }));

    await waitFor(() => {
      const putCall = fetchMock.mock.calls.find(
        ([input, init]) =>
          String(input).includes('/members') && init?.method === 'PUT',
      );
      expect(putCall).toBeDefined();
      expect(JSON.parse(String(putCall?.[1]?.body))).toEqual({ user_ids: [] });
    });

    expect(
      await screen.findByText('成员已由后端确认更新（全量替换完成）'),
    ).toBeInTheDocument();
    expect(await screen.findByText('该本地组暂无成员')).toBeInTheDocument();
  });

  it('preserves member draft after failed save and succeeds on retry with same payload', async () => {
    const user = userEvent.setup();
    const initial = [makeMember(1)];
    const { fetchMock } = stubDetailBackend({
      groups: [makeGroup({ id: 'g-local', member_count: 1 })],
      membersByGroup: { 'g-local': initial },
      directoryUsers: initial.map(toAdminUser),
      onPutMembers: (_groupId, _ids, attempt) =>
        attempt === 1
          ? jsonResponse(
              { error: { code: 'write_failed', message: '成员写入事务回滚' } },
              500,
            )
          : undefined,
    });

    renderDetail('g-local');
    await screen.findByLabelText('组成员多选');

    await user.click(screen.getByRole('button', { name: '清空成员' }));
    await user.click(screen.getByRole('button', { name: '保存成员' }));

    expect(
      await screen.findByText('成员保存失败，草稿已保留'),
    ).toBeInTheDocument();
    expect(screen.getByText('成员写入事务回滚')).toBeInTheDocument();
    // Draft still empty (dirty), not reverted to original [user-1].
    expect(screen.getByText('当前成员草稿为空')).toBeInTheDocument();
    expect(screen.getByText(/尚未保存/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '保存成员' }));
    await waitFor(() => {
      const putCalls = fetchMock.mock.calls.filter(
        ([input, init]) =>
          String(input).includes('/members') && init?.method === 'PUT',
      );
      expect(putCalls).toHaveLength(2);
      expect(JSON.parse(String(putCalls[1]?.[1]?.body))).toEqual({
        user_ids: [],
      });
    });
  });

  it('disables member editing and full save with explicit warning when member pagination is incomplete', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = new URL(String(input), 'http://localhost');
      if (url.pathname === '/api/admin/v1/groups/g-huge/members') {
        const page = Number(url.searchParams.get('page') ?? '1');
        const pageSize = Number(url.searchParams.get('page_size') ?? '20');
        return jsonResponse({
          items: Array.from({ length: pageSize }, (_, i) =>
            makeMember((page - 1) * pageSize + i),
          ),
          page,
          page_size: pageSize,
          total: 1500,
        });
      }
      if (url.pathname === '/api/admin/v1/groups') {
        return jsonResponse({
          items: [makeGroup({ id: 'g-huge', member_count: 1500 })],
        });
      }
      return jsonResponse({ items: [], page: 1, page_size: 100, total: 0 });
    });
    vi.stubGlobal('fetch', fetchMock);

    renderDetail('g-huge');

    expect(
      await screen.findByText('成员分页未完整加载，已禁用保存以避免误删'),
    ).toBeInTheDocument();
    expect(screen.getByLabelText('组成员多选')).toBeDisabled();
    expect(
      screen.getByRole('button', { name: '保存成员' }),
    ).toBeDisabled();

    const snapshotPageParams = fetchMock.mock.calls
      .map(([input]) => new URL(String(input), 'http://localhost'))
      .filter(
        (url) =>
          url.pathname === '/api/admin/v1/groups/g-huge/members' &&
          url.searchParams.get('page_size') === '100',
      )
      .map((url) => Number(url.searchParams.get('page')));
    expect(Math.max(...snapshotPageParams)).toBe(MAX_GROUP_MEMBER_PAGES);
  });

  it('keeps IdP members read-only with OIDC sync explanation and never calls /users or member PUT', async () => {
    const members = [makeMember(1), makeMember(2)];
    const { fetchMock } = stubDetailBackend({
      groups: [
        makeGroup({
          id: 'g-idp',
          name: 'IdP 研发组',
          source: 'idp',
          member_count: 2,
        }),
      ],
      membersByGroup: { 'g-idp': members },
    });

    renderDetail('g-idp');

    expect(
      await screen.findByText('IdP 组成员只读'),
    ).toBeInTheDocument();
    expect(screen.getByText(/同步来源：身份提供方/)).toBeInTheDocument();
    expect(screen.getAllByText(/OIDC/).length).toBeGreaterThan(0);
    expect(screen.getByText('idp')).toBeInTheDocument();
    await waitFor(() => expect(memberRowsText()).toContain('成员 1'));

    expect(screen.queryByLabelText('组成员多选')).toBeNull();
    expect(screen.queryByRole('button', { name: '保存成员' })).toBeNull();
    expect(screen.queryByRole('button', { name: '清空成员' })).toBeNull();
    expect(
      screen.queryByRole('button', { name: /改\s*名/ }),
    ).toBeNull();

    const paths = fetchMock.mock.calls.map(([input]) =>
      new URL(String(input), 'http://localhost').pathname,
    );
    expect(paths).not.toContain('/api/admin/v1/users');
    expect(fetchMock.mock.calls.some(([, init]) => init?.method === 'PUT')).toBe(
      false,
    );
  });
});

describe('GroupDetailPage - 模型与渠道 tab 与权限', () => {
  it('edits model grants, shows channel copy, group-filtered routes, and opens Route create with preset and edit from definition', async () => {
    const user = userEvent.setup();
    const localGroup = makeGroup({
      id: 'g-local',
      name: '同名研发组',
      source: 'local',
      model_ids: ['m-alpha'],
    });
    const idpSameName = makeGroup({
      id: 'g-idp-same',
      name: '同名研发组',
      source: 'idp',
      model_ids: ['m-alpha'],
    });

    const { fetchMock } = stubDetailBackend({
      groups: [localGroup, idpSameName],
      membersByGroup: { 'g-local': [], 'g-idp-same': [] },
      routes: [
        makeRouteSummary({
          id: 'r-local-1',
          name: 'group-local-route',
          model_id: 'm-alpha',
          group_id: 'g-local',
          route_priority: 5,
          status: 'enabled',
        }),
        makeRouteSummary({
          id: 'r-other-1',
          name: 'other-group-route',
          model_id: 'm-alpha',
          group_id: 'g-idp-same',
          route_priority: 8,
          status: 'enabled',
        }),
      ],
    });

    renderDetail('g-local');
    await screen.findByText('同名研发组');

    await user.click(screen.getByRole('tab', { name: '模型与渠道' }));

    expect(
      await screen.findByText('渠道按模型路由维护，同一渠道可服务多个组和模型'),
    ).toBeInTheDocument();

    // Route list filtered by group_id on server request and table.
    expect(await screen.findByText('group-local-route')).toBeInTheDocument();
    expect(screen.queryByText('other-group-route')).toBeNull();
    const groupScopedRouteRequests = fetchMock.mock.calls
      .map(([input]) => new URL(String(input), 'http://localhost'))
      .filter(
        (url) =>
          url.pathname === '/api/admin/v1/routes' &&
          url.searchParams.get('group_id') === 'g-local',
      );
    expect(groupScopedRouteRequests.length).toBeGreaterThan(0);

    // Model grant full replacement.
    await openSelectAndChoose(user, '模型授权选择', 'Model Beta');
    await user.click(screen.getByRole('button', { name: '保存模型授权' }));
    await waitFor(() => {
      const grantPut = fetchMock.mock.calls.find(
        ([input, init]) =>
          String(input).includes('/model-grants') && init?.method === 'PUT',
      );
      expect(grantPut).toBeDefined();
      expect(JSON.parse(String(grantPut?.[1]?.body))).toEqual({
        model_ids: ['m-alpha', 'm-beta'],
      });
    });
    expect(
      await screen.findByText('模型授权已由后端确认更新'),
    ).toBeInTheDocument();

    // Create Route preset: group scope and current group preselected (by ID, not same-name IdP group).
    await user.click(screen.getByRole('button', { name: '创建组路由' }));
    const dialog = await screen.findByRole('dialog');
    expect(
      await within(dialog).findByRole('radio', { name: '用户组路由' }),
    ).toBeChecked();
    expect(within(dialog).getByLabelText('优先级')).toHaveDisplayValue('10');
    await waitFor(() =>
      expect(
        within(dialog).getByLabelText('用户组').closest('.ant-select'),
      ).toHaveTextContent('同名研发组'),
    );
    // Close create modal without saving.
    await user.click(within(dialog).getByRole('button', { name: /取\s*消/ }));
    await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());

    // Edit existing route: loads full Asset by ID and uses its definition priority 5.
    await user.click(screen.getByRole('button', { name: /编\s*辑/ }));
    const editDialog = await screen.findByRole('dialog');
    await waitFor(() =>
      expect(within(editDialog).getByLabelText('优先级')).toHaveDisplayValue(
        '5',
      ),
    );
    expect(
      within(editDialog).getByRole('radio', { name: '用户组路由' }),
    ).toBeChecked();
  }, 90_000);

  it.each([
    { label: 'viewer', roles: ['viewer'] as Role[] },
    { label: 'auditor', roles: ['auditor'] as Role[] },
    { label: 'no-role', roles: [] as Role[] },
  ])('renders 403 for $label on group detail with zero network requests', async ({ roles }) => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    renderDetail('g-local', roles);

    expect(await screen.findByText('无权访问')).toBeInTheDocument();
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it('shows 404 result for an unknown group id and retryable error for list failure', async () => {
    stubDetailBackend({
      groups: [makeGroup({ id: 'g-exists' })],
      membersByGroup: { 'g-exists': [] },
    });
    const first = renderDetail('g-missing');
    expect(await screen.findByText('未找到该分组')).toBeInTheDocument();
    first.unmount();

    const fetchMock = vi.fn().mockResolvedValue(
      jsonResponse({ error: { code: 'db_error', message: '组查询失败' } }, 500),
    );
    vi.stubGlobal('fetch', fetchMock);
    renderDetail('g-exists');
    expect(await screen.findByText('无法加载分组详情')).toBeInTheDocument();
    expect(screen.getByText('组查询失败')).toBeInTheDocument();
  });
});
