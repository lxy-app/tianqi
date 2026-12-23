import type { Group } from './types';

export function isLocalGroup(group: Pick<Group, 'source'>): boolean {
  return group.source === 'local';
}

export function groupSourceText(group: Pick<Group, 'source'>): string {
  return isLocalGroup(group) ? '本地组' : 'IdP 只读';
}

export function shortGroupId(id: string): string {
  return id.length > 8 ? id.slice(0, 8) : id;
}

/**
 * Labels options by group name; appends a unique ID prefix only when multiple
 * groups share the same name (local and IdP groups may legally share a name).
 * Never matches or keys by name — the returned map is keyed by group ID.
 */
export function disambiguateGroupLabels(
  groups: readonly { id: string; name: string }[],
): Map<string, string> {
  const idsByName = new Map<string, string[]>();
  for (const group of groups) {
    const ids = idsByName.get(group.name) ?? [];
    if (!ids.includes(group.id)) ids.push(group.id);
    idsByName.set(group.name, ids);
  }

  const labels = new Map<string, string>();
  for (const group of groups) {
    const ids = idsByName.get(group.name) ?? [group.id];
    if (ids.length <= 1) {
      labels.set(group.id, group.name);
      continue;
    }

    let prefixLength = Math.min(8, group.id.length);
    while (prefixLength < group.id.length) {
      const prefix = group.id.slice(0, prefixLength);
      const collides = ids.some(
        (otherId) => otherId !== group.id && otherId.startsWith(prefix),
      );
      if (!collides) break;
      prefixLength += 1;
    }
    labels.set(group.id, `${group.name}（${group.id.slice(0, prefixLength)}）`);
  }
  return labels;
}
