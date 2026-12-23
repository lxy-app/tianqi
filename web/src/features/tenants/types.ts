import type { components } from '../../shared/api/generated';

export type TenantStatus = components['schemas']['TenantStatusDto'];
export type TenantCounts = components['schemas']['TenantCountsResponse'];
export type TenantResponse = components['schemas']['TenantResponse'];
export type Tenant = TenantResponse;

export type TenantListResponse =
  components['schemas']['TenantListResponse'];
export type TenantMutationResponse =
  components['schemas']['TenantMutationResponse'];

export type CreateTenantRequest =
  components['schemas']['CreateTenantRequest'];
export type UpdateTenantRequest =
  components['schemas']['UpdateTenantRequest'];

export interface TenantListQuery {
  page: number;
  page_size: number;
  query?: string;
  status?: TenantStatus;
}

export type TenantApiKeyPolicy =
  components['schemas']['ApiKeyPolicyResponse'];
export type ApiKeyPolicy = TenantApiKeyPolicy;

export type IdentityBindingResponse =
  components['schemas']['IdentityBindingResponse'];
export type IdentityBinding = IdentityBindingResponse;
export type IdentityBindingListResponse =
  components['schemas']['IdentityBindingListResponse'];
export type CreateIdentityBindingRequest =
  components['schemas']['CreateIdentityBindingRequest'];
