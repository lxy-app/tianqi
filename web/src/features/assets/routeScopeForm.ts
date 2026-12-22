import type { RouteDefinition } from './types';

export type RouteScopeKind = 'default' | 'group';

export const ROUTE_PRIORITY_MIN = 1;
export const ROUTE_PRIORITY_MAX = 10_000;

export interface RouteScopeFormValue {
  route_scope: RouteScopeKind;
  group_id: string;
  priority: number | null;
}

export interface RouteScopeFormErrors {
  group_id?: string;
  priority?: string;
}

export function emptyRouteScope(): RouteScopeFormValue {
  return {
    route_scope: 'default',
    group_id: '',
    priority: null,
  };
}

export function routeScopeFromDefinition(
  definition: Pick<RouteDefinition, 'group_id' | 'priority'>,
): RouteScopeFormValue {
  const groupId = definition.group_id ?? null;
  if (!groupId) {
    return emptyRouteScope();
  }
  return {
    route_scope: 'group',
    group_id: groupId,
    priority: definition.priority ?? null,
  };
}

export function validateRouteScope(
  value: RouteScopeFormValue,
): RouteScopeFormErrors {
  if (value.route_scope === 'default') return {};

  const errors: RouteScopeFormErrors = {};
  if (!value.group_id) {
    errors.group_id = '请选择用户组。';
  }
  if (value.priority === null || value.priority === undefined) {
    errors.priority = '请输入优先级。';
  } else if (
    !Number.isInteger(value.priority) ||
    value.priority < ROUTE_PRIORITY_MIN ||
    value.priority > ROUTE_PRIORITY_MAX
  ) {
    errors.priority = `优先级必须是 ${ROUTE_PRIORITY_MIN} 到 ${ROUTE_PRIORITY_MAX} 之间的整数。`;
  }
  return errors;
}

export function routeScopeToRequest(value: RouteScopeFormValue): {
  group_id: string | null;
  priority: number | null;
} {
  if (value.route_scope === 'default') {
    return { group_id: null, priority: null };
  }
  return {
    group_id: value.group_id,
    priority: value.priority as number,
  };
}

export function routeScopeSummaryText(summary: {
  group_id?: string | null;
  route_group_name?: string | null;
  route_priority?: number | null;
}): string {
  if (!summary.group_id) return '默认';
  const groupLabel = summary.route_group_name?.trim() || summary.group_id;
  return `${groupLabel} · 优先级 ${summary.route_priority ?? '—'}`;
}

export function routeGroupLabel(
  groupId: string | null | undefined,
  groups?: { id: string; name: string }[],
): string {
  if (!groupId) return '—';
  const group = groups?.find((item) => item.id === groupId);
  return group ? `${group.name}（${groupId}）` : groupId;
}

export function groupMissingModelGrant(
  group: { model_ids: string[] } | undefined,
  modelId: string,
): boolean {
  return Boolean(group && modelId && !group.model_ids.includes(modelId));
}
