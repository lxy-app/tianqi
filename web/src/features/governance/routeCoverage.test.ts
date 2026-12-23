import { describe, expect, it } from 'vitest';
import {
  computeGroupRouteCoverage,
  isRoutePageIncomplete,
  routeDisplayName,
} from './routeCoverage';
import type { RouteScopeSummary } from './types';

function makeRoute(
  id: string,
  overrides: Partial<RouteScopeSummary> = {},
): RouteScopeSummary {
  return {
    id,
    kind: 'route',
    name: id,
    tenant: 'default',
    status: 'enabled',
    model_id: null,
    group_id: null,
    route_priority: null,
    created_at: '2026-12-22T00:00:00Z',
    updated_at: '2026-12-22T00:00:00Z',
    ...overrides,
  };
}

describe('computeGroupRouteCoverage', () => {
  it('prefers enabled group-specific routes with priority over default routes and reports uncovered models', () => {
    const result = computeGroupRouteCoverage(
      'group-a',
      ['m-group', 'm-default', 'm-uncovered', 'm-group'],
      [
        makeRoute('default-group', {
          model_id: 'm-group',
          group_id: null,
        }),
        makeRoute('specific-group', {
          model_id: 'm-group',
          group_id: 'group-a',
          route_priority: 20,
        }),
        makeRoute('specific-other-group', {
          model_id: 'm-uncovered',
          group_id: 'group-b',
          route_priority: 5,
        }),
        makeRoute('default-m-default', {
          model_id: 'm-default',
          group_id: null,
        }),
        makeRoute('default-m-uncovered-disabled', {
          model_id: 'm-uncovered',
          group_id: null,
          status: 'disabled',
        }),
      ],
    );

    expect(result.group.map((item) => item.modelId)).toEqual(['m-group']);
    expect(result.group[0]?.route?.route_priority).toBe(20);
    expect(result.defaultRoutes.map((item) => item.modelId)).toEqual([
      'm-default',
    ]);
    expect(result.uncovered.map((item) => item.modelId)).toEqual([
      'm-uncovered',
    ]);
    expect(result.pending).toEqual([]);
    expect(result.ungrantedRoutes).toEqual([]);
    expect(result.isEmpty).toBe(false);
  });

  it('falls back to an enabled default route when the group-specific route is disabled', () => {
    const result = computeGroupRouteCoverage('group-a', ['m-1'], [
      makeRoute('specific-disabled', {
        model_id: 'm-1',
        group_id: 'group-a',
        route_priority: 1,
        status: 'disabled',
      }),
      makeRoute('default-enabled', { model_id: 'm-1', group_id: null }),
    ]);

    expect(result.group).toEqual([]);
    expect(result.defaultRoutes).toHaveLength(1);
    expect(result.defaultRoutes[0]?.route?.id).toBe('default-enabled');
  });

  it('marks models without a loaded group route as pending when pagination is incomplete', () => {
    const result = computeGroupRouteCoverage(
      'group-a',
      ['m-known-group', 'm-maybe-group'],
      [
        makeRoute('specific-known', {
          model_id: 'm-known-group',
          group_id: 'group-a',
          route_priority: 7,
        }),
        makeRoute('default-maybe', {
          model_id: 'm-maybe-group',
          group_id: null,
        }),
      ],
      true,
    );

    expect(result.group.map((item) => item.modelId)).toEqual(['m-known-group']);
    expect(result.defaultRoutes).toEqual([]);
    expect(result.uncovered).toEqual([]);
    expect(result.pending.map((item) => item.modelId)).toEqual(['m-maybe-group']);
  });

  it('collects group routes whose models are not granted, including missing model ids', () => {
    const ungranted = makeRoute('ungranted-enabled', {
      model_id: 'm-not-granted',
      group_id: 'group-a',
      route_priority: 3,
    });
    const ungrantedDisabled = makeRoute('ungranted-disabled', {
      model_id: 'm-not-granted',
      group_id: 'group-a',
      route_priority: 4,
      status: 'disabled',
    });
    const noModel = makeRoute('no-model', {
      model_id: null,
      group_id: 'group-a',
    });

    const result = computeGroupRouteCoverage('group-a', ['m-granted'], [
      makeRoute('granted-specific', {
        model_id: 'm-granted',
        group_id: 'group-a',
        route_priority: 9,
      }),
      ungranted,
      ungrantedDisabled,
      noModel,
      makeRoute('other-group-ungranted', {
        model_id: 'm-other',
        group_id: 'group-b',
      }),
    ]);

    expect(result.ungrantedRoutes.map((route) => route.id)).toEqual([
      'ungranted-enabled',
      'ungranted-disabled',
      'no-model',
    ]);
    expect(result.group.map((item) => item.modelId)).toEqual(['m-granted']);
  });

  it('treats a group with no grants and no group routes as empty, but reports uncovered models when routes are empty', () => {
    expect(computeGroupRouteCoverage('group-a', [], []).isEmpty).toBe(true);

    const uncoveredOnly = computeGroupRouteCoverage('group-a', ['m-1'], []);
    expect(uncoveredOnly.isEmpty).toBe(false);
    expect(uncoveredOnly.uncovered.map((item) => item.modelId)).toEqual(['m-1']);
  });

  it('detects incomplete pages by total versus loaded items and formats display names', () => {
    expect(isRoutePageIncomplete({ items: new Array(100).fill(null), total: 100 })).toBe(false);
    expect(isRoutePageIncomplete({ items: new Array(100).fill(null), total: 101 })).toBe(true);
    expect(isRoutePageIncomplete({ items: [], total: 5 })).toBe(true);
    expect(
      routeDisplayName(
        makeRoute('route-1', { name: 'r-name', display_name: '路由显示名' }),
      ),
    ).toBe('路由显示名');
  });
});
