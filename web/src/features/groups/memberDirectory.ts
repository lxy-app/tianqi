import { listGroupMembers } from '../governance/api';
import type { GroupMember } from '../governance/types';
import { listUsers } from '../users/api';
import type { AdminUser } from '../users/types';

export const GROUP_MEMBER_PAGE_SIZE = 100;
// Backend rejects full replacements above 1000 user_ids, so ten pages of 100
// bound snapshot loading while covering every replaceable membership set.
export const MAX_GROUP_MEMBER_PAGES = 10;

export const USER_DIRECTORY_PAGE_SIZE = 100;
export const MAX_USER_DIRECTORY_PAGES = 10;

export interface GroupMemberSnapshot {
  items: GroupMember[];
  userIds: string[];
  total: number;
  complete: boolean;
}

export async function fetchAllGroupMembers(
  groupId: string,
  signal?: AbortSignal,
): Promise<GroupMemberSnapshot> {
  const first = await listGroupMembers(
    groupId,
    { page: 1, page_size: GROUP_MEMBER_PAGE_SIZE },
    signal,
  );
  const total = first.total;
  const pageCount = Math.max(
    1,
    Math.ceil(total / GROUP_MEMBER_PAGE_SIZE),
  );
  const pagesToLoad = Math.min(pageCount, MAX_GROUP_MEMBER_PAGES);
  const rawItems = [...first.items];
  let pagesFetched = 1;

  for (let page = 2; page <= pagesToLoad; page += 1) {
    if (signal?.aborted) break;
    const next = await listGroupMembers(
      groupId,
      { page, page_size: GROUP_MEMBER_PAGE_SIZE },
      signal,
    );
    rawItems.push(...next.items);
    pagesFetched += 1;
  }

  const byId = new Map<string, GroupMember>();
  for (const item of rawItems) {
    if (!byId.has(item.id)) byId.set(item.id, item);
  }
  const items = [...byId.values()];
  return {
    items,
    userIds: items.map((item) => item.id),
    total,
    complete: pagesFetched === pageCount,
  };
}

export interface UserDirectoryBatch {
  items: AdminUser[];
  total: number;
  complete: boolean;
}

export async function fetchUserDirectoryOptions(
  query: string,
  signal?: AbortSignal,
  tenantId?: string,
): Promise<UserDirectoryBatch> {
  // Users list treats tenant_id=None as the entire platform; never fall back
  // to platform-wide users when adding members to a specific tenant's group.
  if (!tenantId) {
    throw new Error('用户目录必须指定租户 UUID，不能退回全平台用户查询。');
  }
  const trimmed = query.trim();
  const listQuery = {
    page_size: USER_DIRECTORY_PAGE_SIZE,
    query: trimmed || undefined,
    tenant_id: tenantId,
  };
  const first = await listUsers({ ...listQuery, page: 1 }, signal);
  const total = first.total;
  const pageCount = Math.max(
    1,
    Math.ceil(total / USER_DIRECTORY_PAGE_SIZE),
  );
  const pagesToLoad = Math.min(pageCount, MAX_USER_DIRECTORY_PAGES);
  const rawItems = [...first.items];
  let pagesFetched = 1;

  for (let page = 2; page <= pagesToLoad; page += 1) {
    if (signal?.aborted) break;
    const next = await listUsers({ ...listQuery, page }, signal);
    rawItems.push(...next.items);
    pagesFetched += 1;
  }

  const byId = new Map<string, AdminUser>();
  for (const item of rawItems) {
    if (!byId.has(item.id)) byId.set(item.id, item);
  }
  return {
    items: [...byId.values()],
    total,
    complete: pagesFetched === pageCount,
  };
}
