import type { components } from '../../shared/api/generated';

export type AccountModelListResponse =
  components['schemas']['AccountModelListResponse'];
export type AccountModel = components['schemas']['AccountModelResponse'];
export type ApiKey = components['schemas']['ApiKeyResponse'];
export type ApiKeyListResponse = components['schemas']['ApiKeyListResponse'];
export type ApiKeyPolicyResponse =
  components['schemas']['ApiKeyPolicyResponse'];
export type ApiKeyRouteGroup =
  components['schemas']['ApiKeyRouteGroupResponse'];
export type ApiKeyRouteGroupListResponse =
  components['schemas']['ApiKeyRouteGroupListResponse'];
export type CreateApiKeyRequest = components['schemas']['CreateApiKeyRequest'];
export type CreateApiKeyResponse =
  components['schemas']['CreateApiKeyResponse'];
export type QuotaResponse = components['schemas']['QuotaResponse'];
export type AccountUsage = components['schemas']['AccountUsageResponse'];
export type UsagePageResponse = components['schemas']['UsagePageResponse'];
export type AccountUsageSummary = components['schemas']['AccountUsageSummaryResponse'];

export interface UsageQuery {
  page: number;
  page_size: number;
}
