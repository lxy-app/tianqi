import type { components } from '../../shared/api/generated';

export type TenantScopeTenantStatus = components['schemas']['TenantStatusDto'];
export type TenantScopeTenant = Pick<
  components['schemas']['TenantResponse'],
  'id' | 'slug' | 'name' | 'status'
>;
export type TenantScopeTenantListResponse =
  components['schemas']['TenantListResponse'];
