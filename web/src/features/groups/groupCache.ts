import type { Group, GroupListResponse } from '../governance/types';

export function replaceGroupInList(
  current: GroupListResponse | undefined,
  saved: Group,
): GroupListResponse | undefined {
  if (!current) return current;
  let found = false;
  const items = current.items.map((group) => {
    if (group.id !== saved.id) return group;
    found = true;
    return { ...group, ...saved };
  });
  return found ? { ...current, items } : current;
}

export function prependGroupToList(
  current: GroupListResponse | undefined,
  created: Group,
): GroupListResponse {
  if (!current) return { items: [created] };
  if (current.items.some((group) => group.id === created.id)) {
    return replaceGroupInList(current, created) ?? current;
  }
  return { ...current, items: [created, ...current.items] };
}

export function removeGroupFromList(
  current: GroupListResponse | undefined,
  groupId: string,
): GroupListResponse | undefined {
  if (!current) return current;
  return {
    ...current,
    items: current.items.filter((group) => group.id !== groupId),
  };
}
