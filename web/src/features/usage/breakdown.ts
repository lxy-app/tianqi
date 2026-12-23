import type { UsageBreakdownItem, UsageModelUsage, UsageUserUsage } from './types';

export function breakdownUsers(items: UsageBreakdownItem[]): UsageUserUsage[] {
  return items.filter((item): item is UsageUserUsage => 'user_id' in item);
}

export function breakdownModels(items: UsageBreakdownItem[]): UsageModelUsage[] {
  return items.filter((item): item is UsageModelUsage => 'logical_model_id' in item);
}
