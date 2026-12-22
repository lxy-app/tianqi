import type { AssetSummary } from '../assets/types';
import type { components } from '../../shared/api/generated';

export type ApiKeyPolicy = components['schemas']['ApiKeyPolicyResponse'];
export type Group = components['schemas']['GroupResponse'];
export type GroupListResponse = components['schemas']['GroupListResponse'];

// Optional intersections stay compatible both before and after generated.ts is regenerated.
export type RouteScopeSummary = AssetSummary & {
  model_id?: string | null;
  group_id?: string | null;
  route_group_name?: string | null;
  route_priority?: number | null;
};
