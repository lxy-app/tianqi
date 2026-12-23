import type { AssetSummary } from '../assets/types';
import type { components } from '../../shared/api/generated';

export type ApiKeyPolicy = components['schemas']['ApiKeyPolicyResponse'];
export type Group = components['schemas']['GroupResponse'];
export type GroupListResponse =
  components['schemas']['GroupListResponse'];
export type GroupSource = components['schemas']['GroupSourceDto'];
export type CreateGroupRequest = components['schemas']['CreateGroupRequest'];
export type UpdateGroupRequest =
  components['schemas']['UpdateGroupRequest'];
export type GroupMember =
  components['schemas']['GroupMemberResponse'];
export type GroupMembersPage =
  components['schemas']['GroupMemberListResponse'];
export type ReplaceGroupMembersRequest =
  components['schemas']['UpdateGroupMembersRequest'];

export interface GroupMembersQuery {
  page: number;
  page_size: number;
  query?: string;
}

// Optional intersections stay compatible both before and after generated.ts is regenerated.
export type RouteScopeSummary = AssetSummary & {
  model_id?: string | null;
  group_id?: string | null;
  route_group_name?: string | null;
  route_priority?: number | null;
};
