import type {
  McpPolicyAction,
  McpPolicyEffect,
  McpRiskLevel,
  McpToolEffect,
} from './types';

export const mcpTabLabels = {
  rest: 'REST API',
  tools: '工具',
  services: '服务',
  policy: '授权策略',
} as const;

export type McpTab = keyof typeof mcpTabLabels;

export const mcpTabs = Object.keys(mcpTabLabels) as McpTab[];

export function isMcpTab(value: string | null): value is McpTab {
  return value !== null && mcpTabs.includes(value as McpTab);
}

export const policyActionLabels: Record<McpPolicyAction, string> = {
  'service.use': '使用服务',
  'tool.discover': '发现工具',
  'tool.invoke': '调用工具',
};

export const policyActions = Object.keys(
  policyActionLabels,
) as McpPolicyAction[];

export const policyEffectLabels: Record<McpPolicyEffect, string> = {
  allow: '允许',
  deny: '拒绝',
};

export const policyEffects = Object.keys(
  policyEffectLabels,
) as McpPolicyEffect[];

export const policyActionOptions = policyActions.map((action) => ({
  value: action,
  label: `${policyActionLabels[action]}（${action}）`,
}));

export const policyEffectOptions = policyEffects.map((effect) => ({
  value: effect,
  label: policyEffectLabels[effect],
}));

export const riskLevelLabels: Record<McpRiskLevel, string> = {
  low: '低',
  medium: '中',
  high: '高',
};

export const riskLevelOptions = (Object.keys(riskLevelLabels) as McpRiskLevel[]).map(
  (level) => ({
    value: level,
    label: `${riskLevelLabels[level]}（${level}）`,
  }),
);

export const toolEffectLabels: Record<McpToolEffect, string> = {
  read: '只读',
  write: '写入',
};
