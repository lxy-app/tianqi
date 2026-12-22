import type { AssetListResponse } from '../assets/types';
import type { RouteScopeSummary } from './types';

export type RouteCoverageCategory = 'group' | 'default' | 'uncovered' | 'pending';

export interface ModelRouteCoverage {
  modelId: string;
  category: RouteCoverageCategory;
  route: RouteScopeSummary | null;
}

export interface GroupRouteCoverageResult {
  group: ModelRouteCoverage[];
  defaultRoutes: ModelRouteCoverage[];
  uncovered: ModelRouteCoverage[];
  pending: ModelRouteCoverage[];
  ungrantedRoutes: RouteScopeSummary[];
  isEmpty: boolean;
}

function isEnabled(route: RouteScopeSummary) {
  return route.status === 'enabled';
}

function routeModelId(route: RouteScopeSummary): string | null {
  return route.model_id ?? null;
}

function routeGroupId(route: RouteScopeSummary): string | null {
  return route.group_id ?? null;
}

function priorityRank(route: RouteScopeSummary) {
  return route.route_priority ?? Number.MAX_SAFE_INTEGER;
}

export function routeDisplayName(route: RouteScopeSummary) {
  return route.display_name || route.name;
}

/**
 * Mirrors runtime selection for one group (docs/group-routing.md §4.2-§4.3):
 * only enabled Routes participate; disabled group Routes drop out and fall back
 * to an enabled default Route. When the route page is incomplete, models without
 * a loaded group-specific Route are reported as `pending` instead of claiming
 * default or uncovered status.
 */
export function computeGroupRouteCoverage(
  groupId: string,
  modelIds: readonly string[],
  routes: readonly RouteScopeSummary[],
  incomplete = false,
): GroupRouteCoverageResult {
  const uniqueModelIds = [...new Set(modelIds)];
  const authorized = new Set(uniqueModelIds);
  const groupRoutes = routes.filter((route) => routeGroupId(route) === groupId);

  const result: GroupRouteCoverageResult = {
    group: [],
    defaultRoutes: [],
    uncovered: [],
    pending: [],
    ungrantedRoutes: [],
    isEmpty: false,
  };

  for (const route of groupRoutes) {
    const modelId = routeModelId(route);
    if (modelId === null || !authorized.has(modelId)) {
      result.ungrantedRoutes.push(route);
    }
  }

  for (const modelId of uniqueModelIds) {
    const specific = groupRoutes
      .filter((route) => isEnabled(route) && routeModelId(route) === modelId)
      .sort((a, b) => priorityRank(a) - priorityRank(b))[0];
    if (specific) {
      result.group.push({ modelId, category: 'group', route: specific });
      continue;
    }

    if (incomplete) {
      result.pending.push({ modelId, category: 'pending', route: null });
      continue;
    }

    const fallback = routes
      .filter(
        (route) =>
          isEnabled(route) &&
          routeGroupId(route) === null &&
          routeModelId(route) === modelId,
      )
      .sort((a, b) => priorityRank(a) - priorityRank(b))[0];
    if (fallback) {
      result.defaultRoutes.push({
        modelId,
        category: 'default',
        route: fallback,
      });
    } else {
      result.uncovered.push({ modelId, category: 'uncovered', route: null });
    }
  }

  result.isEmpty =
    uniqueModelIds.length === 0 && result.ungrantedRoutes.length === 0;
  return result;
}

export function isRoutePageIncomplete(
  data: Pick<AssetListResponse, 'items' | 'total'>,
) {
  // Coverage fetches page 1 with the maximum page size (100), so any total above
  // the returned item count means additional pages exist.
  return data.total > data.items.length;
}
