import { describe, expect, it, vi } from 'vitest';
import { emptyResponse, jsonResponse } from '../../test/http';
import {
  createGroup,
  deleteGroup,
  listGroupMembers,
  renameGroup,
  replaceGroupMembers,
} from '../governance/api';
import {
  disambiguateGroupLabels,
  groupSourceText,
  isLocalGroup,
} from '../governance/groupLabels';
import type { Group, GroupMember } from '../governance/types';
import type { AdminUser } from '../users/types';
import { sameIdSet, validateGroupName } from './groupForm';
import {
  MAX_GROUP_MEMBER_PAGES,
  MAX_USER_DIRECTORY_PAGES,
  fetchAllGroupMembers,
  fetchUserDirectoryOptions,
} from './memberDirectory';
import {
  prependGroupToList,
  removeGroupFromList,
  replaceGroupInList,
} from './groupCache';

function makeGroup(overrides: Partial<Group> = {}): Group {
  return {
    id: 'g-default',
    name: '默认组',
    source: 'idp',
    member_count: 0,
    model_ids: [],
    created_at: '2026-12-12T00:00:00Z',
    updated_at: '2026-12-12T00:00:00Z',
    ...overrides,
  };
}

function makeMember(index: number): GroupMember {
  return {
    id: `user-${index}`,
    display_name: `成员 ${index}`,
    email: `user${index}@example.com`,
    status: index % 2 === 0 ? 'active' : 'disabled',
  };
}

function makeAdminUser(index: number): AdminUser {
  return {
    id: `user-${index}`,
    subject: `subject-${index}`,
    email: `user${index}@example.com`,
    display_name: `成员 ${index}`,
    source: 'oidc',
    tenant: 'default',
    status: index % 2 === 0 ? 'active' : 'disabled',
    roles: [],
    groups: [],
    session_count: 0,
    last_login_at: null,
  };
}

describe('groupForm and labels', () => {
  it('validates group names like the backend (trim, 100 UTF-8 bytes, no control chars)', () => {
    expect(validateGroupName('  研发一组  ')).toBeUndefined();
    expect(validateGroupName('')).toBeTruthy();
    expect(validateGroupName('   ')).toBeTruthy();
    expect(validateGroupName('a'.repeat(100))).toBeUndefined();
    expect(validateGroupName('a'.repeat(101))).toBeTruthy();
    // 34 CJK characters are 102 UTF-8 bytes despite being only 34 code points.
    expect(validateGroupName('组'.repeat(33))).toBeUndefined();
    expect(validateGroupName('组'.repeat(34))).toBeTruthy();
    expect(validateGroupName('研发\n一组')).toBeTruthy();
    expect(validateGroupName('研发\u0007组')).toBeTruthy();
  });

  it('compares ID sets irrespective of order', () => {
    expect(sameIdSet(['a', 'b'], ['b', 'a'])).toBe(true);
    expect(sameIdSet(['a'], ['a', 'b'])).toBe(false);
  });

  it('marks only source === local as local and IdP as read-only', () => {
    expect(isLocalGroup(makeGroup({ source: 'local' }))).toBe(true);
    expect(groupSourceText(makeGroup({ source: 'local' }))).toBe('本地组');
    expect(isLocalGroup(makeGroup({ source: 'idp' }))).toBe(false);
    expect(groupSourceText(makeGroup({ source: 'idp' }))).toBe('IdP 只读');
  });

  it('keeps unique group labels unchanged and disambiguates duplicate names by short ID', () => {
    const labels = disambiguateGroupLabels([
      { id: '11111111-aaaa-4000-8000-000000000001', name: '研发一组' },
      { id: '22222222-bbbb-4000-8000-000000000002', name: '研发一组' },
      { id: '33333333-cccc-4000-8000-000000000003', name: '唯一组' },
    ]);

    expect(labels.get('11111111-aaaa-4000-8000-000000000001')).toBe(
      '研发一组（11111111）',
    );
    expect(labels.get('22222222-bbbb-4000-8000-000000000002')).toBe(
      '研发一组（22222222）',
    );
    expect(labels.get('33333333-cccc-4000-8000-000000000003')).toBe('唯一组');
  });

  it('lengthens colliding ID prefixes until disambiguated labels are unique', () => {
    const labels = disambiguateGroupLabels([
      { id: '12345678-aaaa', name: '同名' },
      { id: '12345678-bbbb', name: '同名' },
    ]);
    expect(labels.get('12345678-aaaa')).toBe('同名（12345678-a）');
    expect(labels.get('12345678-bbbb')).toBe('同名（12345678-b）');
  });

  it('updates group list caches by ID and never by name across sources', () => {
    const idp = makeGroup({ id: 'idp-1', name: '同名组', source: 'idp' });
    const local = makeGroup({ id: 'local-1', name: '同名组', source: 'local' });
    const initial = { items: [idp, local] };

    const renamed = replaceGroupInList(initial, {
      ...local,
      name: '本地新名',
    });
    expect(renamed?.items).toEqual([idp, { ...local, name: '本地新名' }]);

    const prepended = prependGroupToList(initial, {
      ...makeGroup({ id: 'new-1', name: '新建组', source: 'local' }),
    });
    expect(prepended.items[0].id).toBe('new-1');

    const removed = removeGroupFromList(initial, 'local-1');
    expect(removed?.items).toEqual([idp]);
  });
});

describe('governance group CRUD and member HTTP contract', () => {
  it('sends exact create, rename, delete and member payloads', async () => {
    const group = makeGroup({ source: 'local', id: 'g/1' });
    const fetchMock = vi
      .fn()
      .mockResolvedValueOnce(jsonResponse(group))
      .mockResolvedValueOnce(jsonResponse({ ...group, name: '改名后' }))
      .mockResolvedValueOnce(emptyResponse(204))
      .mockResolvedValueOnce(
        jsonResponse({
          items: [{ id: 'u1', display_name: '张三', email: null, status: 'active' }],
          page: 2,
          page_size: 20,
          total: 21,
        }),
      )
      .mockResolvedValueOnce(jsonResponse(group));
    vi.stubGlobal('fetch', fetchMock);

    await createGroup('研发组');
    expect(fetchMock.mock.calls[0][0]).toBe('/api/admin/v1/groups');
    expect(fetchMock.mock.calls[0][1]).toMatchObject({
      method: 'POST',
      body: JSON.stringify({ name: '研发组' }),
    });

    await renameGroup('g/1', '改名后');
    expect(fetchMock.mock.calls[1][0]).toBe('/api/admin/v1/groups/g%2F1');
    expect(fetchMock.mock.calls[1][1]).toMatchObject({
      method: 'PUT',
      body: JSON.stringify({ name: '改名后' }),
    });

    await expect(deleteGroup('g/1')).resolves.toBeUndefined();
    expect(fetchMock.mock.calls[2][0]).toBe(
      '/api/admin/v1/groups/g%2F1/delete',
    );
    expect(fetchMock.mock.calls[2][1]).toMatchObject({ method: 'POST' });

    await listGroupMembers('g/1', {
      page: 2,
      page_size: 20,
      query: '张 三',
    });
    const memberUrl = new URL(
      String(fetchMock.mock.calls[3][0]),
      'http://localhost',
    );
    expect(memberUrl.pathname).toBe('/api/admin/v1/groups/g%2F1/members');
    expect(memberUrl.searchParams.get('page')).toBe('2');
    expect(memberUrl.searchParams.get('page_size')).toBe('20');
    expect(memberUrl.searchParams.get('query')).toBe('张 三');
    expect([...memberUrl.searchParams.keys()].sort()).toEqual([
      'page',
      'page_size',
      'query',
    ]);

    await replaceGroupMembers('g/1', ['u1', 'u2']);
    expect(fetchMock.mock.calls[4][1]).toMatchObject({
      method: 'PUT',
      body: JSON.stringify({ user_ids: ['u1', 'u2'] }),
    });
  });
});

describe('bounded pagination loaders', () => {
  it('loads all pages of current group members with page_size=100', async () => {
    const all = Array.from({ length: 230 }, (_, index) => makeMember(index));
    const urls: URL[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = new URL(String(input), 'http://localhost');
        urls.push(url);
        const page = Number(url.searchParams.get('page') ?? '1');
        const pageSize = Number(url.searchParams.get('page_size') ?? '100');
        const start = (page - 1) * pageSize;
        return jsonResponse({
          items: all.slice(start, start + pageSize),
          page,
          page_size: pageSize,
          total: all.length,
        });
      }),
    );

    const snapshot = await fetchAllGroupMembers('group-1');
    expect(snapshot.complete).toBe(true);
    expect(snapshot.userIds).toHaveLength(230);
    expect(snapshot.userIds[229]).toBe('user-229');
    expect(urls).toHaveLength(3);
    expect(urls.map((url) => url.searchParams.get('page'))).toEqual([
      '1',
      '2',
      '3',
    ]);
    expect(urls.every((url) => url.searchParams.get('page_size') === '100')).toBe(
      true,
    );
    expect(urls.every((url) => !url.searchParams.has('status'))).toBe(true);
  });

  it('caps member snapshot pages at MAX_GROUP_MEMBER_PAGES and marks incomplete', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = new URL(String(input), 'http://localhost');
      const page = Number(url.searchParams.get('page') ?? '1');
      return jsonResponse({
        items: Array.from({ length: 100 }, (_, i) =>
          makeMember((page - 1) * 100 + i),
        ),
        page,
        page_size: 100,
        total: 1500,
      });
    });
    vi.stubGlobal('fetch', fetchMock);

    const snapshot = await fetchAllGroupMembers('group-big');
    expect(snapshot.complete).toBe(false);
    expect(snapshot.total).toBe(1500);
    expect(snapshot.items.length).toBe(MAX_GROUP_MEMBER_PAGES * 100);
    expect(fetchMock).toHaveBeenCalledTimes(MAX_GROUP_MEMBER_PAGES);
  });

  it('fails snapshot loading rather than treating partial pages as complete', async () => {
    vi.stubGlobal(
      'fetch',
      vi
        .fn()
        .mockResolvedValueOnce(
          jsonResponse({
            items: Array.from({ length: 100 }, (_, i) => makeMember(i)),
            page: 1,
            page_size: 100,
            total: 200,
          }),
        )
        .mockResolvedValueOnce(
          jsonResponse({ error: { message: '服务繁忙' } }, 500),
        ),
    );

    await expect(fetchAllGroupMembers('group-fail')).rejects.toThrow('服务繁忙');
  });

  it('loads user directory pages and passes search query without status filter', async () => {
    const all = Array.from({ length: 105 }, (_, index) =>
      makeAdminUser(index),
    );
    const urls: URL[] = [];
    vi.stubGlobal(
      'fetch',
      vi.fn(async (input: RequestInfo | URL) => {
        const url = new URL(String(input), 'http://localhost');
        urls.push(url);
        const query = url.searchParams.get('query');
        const filtered = query
          ? all.filter((user) => user.display_name.includes(query))
          : all;
        const page = Number(url.searchParams.get('page') ?? '1');
        const pageSize = Number(url.searchParams.get('page_size') ?? '100');
        return jsonResponse({
          items: filtered.slice((page - 1) * pageSize, page * pageSize),
          page,
          page_size: pageSize,
          total: filtered.length,
        });
      }),
    );

    const directoryTenantId = 'tenant-directory-uuid';
    const unfiltered = await fetchUserDirectoryOptions(
      '',
      undefined,
      directoryTenantId,
    );
    expect(unfiltered.complete).toBe(true);
    expect(unfiltered.items).toHaveLength(105);
    expect(urls).toHaveLength(2);
    expect(urls[0].searchParams.has('query')).toBe(false);
    expect(urls.every((url) => !url.searchParams.has('status'))).toBe(true);
    expect(
      urls.every(
        (url) => url.searchParams.get('tenant_id') === directoryTenantId,
      ),
    ).toBe(true);

    urls.length = 0;
    const searched = await fetchUserDirectoryOptions(
      '成员 1',
      undefined,
      directoryTenantId,
    );
    expect(searched.complete).toBe(true);
    expect(urls.length).toBeGreaterThanOrEqual(1);
    expect(urls[0].searchParams.get('query')).toBe('成员 1');
    expect(urls[0].searchParams.get('page')).toBe('1');
    expect(urls[0].searchParams.get('tenant_id')).toBe(directoryTenantId);
  });

  it('refuses to fetch platform-wide users without a tenant UUID and scopes cache keys', async () => {
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);

    await expect(fetchUserDirectoryOptions('')).rejects.toThrow(
      /租户 UUID/,
    );
    expect(fetchMock).not.toHaveBeenCalled();

    const { userDirectoryOptionsQueryKey } = await import(
      '../governance/queries'
    );
    expect(userDirectoryOptionsQueryKey('', 'tenant-a-uuid')).not.toEqual(
      userDirectoryOptionsQueryKey('', 'tenant-b-uuid'),
    );
    expect(
      JSON.stringify(userDirectoryOptionsQueryKey('', 'tenant-a-uuid')),
    ).toContain('tenant-a-uuid');
  });

  it('caps preloaded user directory pages and flags incomplete batches', async () => {
    const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
      const url = new URL(String(input), 'http://localhost');
      const page = Number(url.searchParams.get('page') ?? '1');
      return jsonResponse({
        items: Array.from({ length: 100 }, (_, i) =>
          makeAdminUser((page - 1) * 100 + i),
        ),
        page,
        page_size: 100,
        total: 2500,
      });
    });
    vi.stubGlobal('fetch', fetchMock);

    const batch = await fetchUserDirectoryOptions(
      '',
      undefined,
      'tenant-directory-uuid',
    );
    expect(batch.complete).toBe(false);
    expect(batch.items.length).toBe(MAX_USER_DIRECTORY_PAGES * 100);
    expect(fetchMock).toHaveBeenCalledTimes(MAX_USER_DIRECTORY_PAGES);
  });
});
