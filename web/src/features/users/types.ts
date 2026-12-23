import type { components } from '../../shared/api/generated';

export type { Role, UserStatus } from '../auth/types';

export type AdminUser = components['schemas']['UserResponse'];
export type AuditEvent = components['schemas']['AuditEventResponse'];
export type UserListResponse = components['schemas']['UserListResponse'];
export type UserDetailResponse = components['schemas']['UserDetailResponse'];
export type UserResponse = components['schemas']['UserMutationResponse'];
export type AuditEventsResponse = components['schemas']['AuditListResponse'];
export type ApiKeyPolicy = components['schemas']['ApiKeyPolicyResponse'];
export type AdminQuota = components['schemas']['AdminQuotaResponse'];
export type AdjustQuotaRequest = components['schemas']['AdjustQuotaRequest'];

export interface Page<T> {
  items: T[];
  page: number;
  page_size: number;
  total: number;
}

export interface UserListQuery {
  page: number;
  page_size: number;
  query?: string;
  status?: AdminUser['status'];
  tenant_id?: string;
}
