import type { components } from '../../shared/api/generated';

export type AccountUsageSummary = components['schemas']['AccountUsageSummaryResponse'];
export type UsageSummary = components['schemas']['UsageSummaryResponse'];
export type UsageRangeResponse = components['schemas']['UsageRangeResponse'];
export type UsageTotals = components['schemas']['UsageTotalsResponse'];
export type UsageBucket = components['schemas']['UsageBucketResponse'];
export type UsageAmounts = components['schemas']['UsageAmountsResponse'];
export type UsageTokenTotals = components['schemas']['UsageTokenTotalsResponse'];
export type UsageModelUsage = components['schemas']['UsageModelUsageResponse'];
export type AccountUsageModelUsage = components['schemas']['AccountUsageModelUsageResponse'];
export type UsageModelRow = UsageModelUsage | AccountUsageModelUsage;
export type UsageUserUsage = components['schemas']['UsageUserUsageResponse'];
export type UsageBreakdownItem = components['schemas']['UsageBreakdownItemResponse'];
export type UsageBreakdownResponse = components['schemas']['UsageBreakdownResponse'];
export type AdminUsagePageResponse = components['schemas']['AdminUsagePageResponse'];
export type AdminUsage = components['schemas']['AdminUsageResponse'];
export type UsageGranularity = 'day' | 'hour';
export type UsageDimension = 'user' | 'model';
export type UsageOrder = 'tokens_total' | 'calls' | 'charged';

export interface UsageRangeValue {
  from: string;
  to: string;
  granularity: UsageGranularity;
  preset?: string;
}

export interface UsageListFilters {
  from?: string;
  to?: string;
  logical_model?: string;
  status?: string;
  charge_basis?: string;
}

export interface AdminUsageScope {
  user_id?: string;
  logical_model_id?: string;
  tenant_id?: string;
}
