import { describe, expect, it } from 'vitest';
import {
  emptyRouteScope,
  groupMissingModelGrant,
  routeGroupLabel,
  routeScopeFromDefinition,
  routeScopeSummaryText,
  routeScopeToRequest,
  validateRouteScope,
} from './routeScopeForm';

describe('routeScopeForm', () => {
  it('treats missing or null group_id as a default route with null scope fields', () => {
    expect(routeScopeFromDefinition({})).toEqual(emptyRouteScope());
    expect(
      routeScopeFromDefinition({ group_id: null, priority: null }),
    ).toEqual({ route_scope: 'default', group_id: '', priority: null });
    expect(routeScopeToRequest(emptyRouteScope())).toEqual({
      group_id: null,
      priority: null,
    });
  });

  it('prefills group scope and priority from an existing group route', () => {
    const value = routeScopeFromDefinition({
      group_id: 'group-a',
      priority: 20,
    });
    expect(value).toEqual({
      route_scope: 'group',
      group_id: 'group-a',
      priority: 20,
    });
    expect(validateRouteScope(value)).toEqual({});
    expect(routeScopeToRequest(value)).toEqual({
      group_id: 'group-a',
      priority: 20,
    });
  });

  it('validates required group and integer priority within 1..=10000', () => {
    expect(
      validateRouteScope({ route_scope: 'group', group_id: '', priority: 10 }),
    ).toEqual({ group_id: '请选择用户组。' });
    expect(
      validateRouteScope({
        route_scope: 'group',
        group_id: 'group-a',
        priority: null,
      }),
    ).toEqual({ priority: '请输入优先级。' });

    for (const priority of [0, -1, 10_001, 1.5, Number.NaN]) {
      expect(
        validateRouteScope({ route_scope: 'group', group_id: 'group-a', priority })
          .priority,
      ).toBeTruthy();
    }
    for (const priority of [1, 10_000]) {
      expect(
        validateRouteScope({ route_scope: 'group', group_id: 'group-a', priority }),
      ).toEqual({});
    }
  });

  it('ignores and clears priority for default scope even with stale values', () => {
    const value = {
      route_scope: 'default' as const,
      group_id: 'group-a',
      priority: 99_999,
    };
    expect(validateRouteScope(value)).toEqual({});
    expect(routeScopeToRequest(value)).toEqual({
      group_id: null,
      priority: null,
    });
  });

  it('formats list summary and detail group labels with name or ID fallback', () => {
    expect(routeScopeSummaryText({})).toBe('默认');
    expect(routeScopeSummaryText({ group_id: null })).toBe('默认');
    expect(
      routeScopeSummaryText({
        group_id: 'group-a',
        route_group_name: '核心组',
        route_priority: 5,
      }),
    ).toBe('核心组 · 优先级 5');
    expect(
      routeScopeSummaryText({
        group_id: 'group-a',
        route_group_name: null,
        route_priority: 5,
      }),
    ).toBe('group-a · 优先级 5');

    const groups = [{ id: 'group-a', name: '核心组' }];
    expect(routeGroupLabel('group-a', groups)).toBe('核心组（group-a）');
    expect(routeGroupLabel('group-b', groups)).toBe('group-b');
    expect(routeGroupLabel(null, groups)).toBe('—');
  });

  it('detects a group route whose group lacks the model grant', () => {
    expect(
      groupMissingModelGrant({ model_ids: ['model-b'] }, 'model-a'),
    ).toBe(true);
    expect(
      groupMissingModelGrant({ model_ids: ['model-a'] }, 'model-a'),
    ).toBe(false);
    expect(groupMissingModelGrant(undefined, 'model-a')).toBe(false);
    expect(groupMissingModelGrant({ model_ids: [] }, '')).toBe(false);
  });
});
