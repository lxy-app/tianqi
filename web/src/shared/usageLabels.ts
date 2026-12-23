export const usageStatusLabels: Record<string, string> = {
  pending: '进行中',
  unknown: '结果未知',
  succeeded: '成功',
  failed: '失败',
  incomplete: '未完成（部分输出）',
};

export const chargeBasisLabels: Record<string, string> = {
  usage: '按实际用量扣费',
  reservation: '按预留金额扣费',
  none: '未扣费',
};

export const usageSourceLabels: Record<string, string> = {
  provider: '上游返回完整用量',
  partial: '上游返回部分用量',
  missing: '上游未返回用量',
};

export const authMethodLabels: Record<string, string> = {
  oidc: '登录令牌',
  api_key: '访问密钥',
};

export const routeSelectionLabels: Record<string, string> = {
  api_key_group: '密钥绑定组',
  group_priority: '组路由优先级',
  default: '默认路由',
};

export const errorCodeLabels: Record<string, string> = {
  authentication_error: '凭证无效',
  permission_error: '无权访问',
  not_found_error: '资源不存在',
  invalid_request_error: '请求参数无效',
  request_body_too_large: '请求体超过模型大小限制',
  unsupported_input_modality: '没有路由支持该输入模态',
  api_key_creation_disabled: '自助 API Key 已关闭',
  quota_exceeded: '余额不足',
  rate_limit_error: '并发调用过多',
  snapshot_unavailable: '资产快照不可用或已陈旧',
  route_unavailable: '模型没有可用路由',
  credential_unavailable: '渠道凭证不可用',
  upstream_unauthorized: '上游拒绝凭证',
  upstream_rate_limited: '上游限流',
  upstream_rejected: '上游拒绝请求',
  upstream_timeout: '上游超时',
  upstream_unavailable: '上游不可用',
  invalid_upstream_response: '上游返回无效响应',
  conflict: '状态冲突',
  store_unavailable: '存储不可用',
};

export function usageLabel(
  labels: Record<string, string>,
  value: string | null | undefined,
): string {
  if (!value) return '—';
  return labels[value] ?? value;
}

export function usageStatusColor(status: string): string {
  if (status === 'succeeded') return 'green';
  if (status === 'failed' || status === 'incomplete') return 'red';
  if (status === 'unknown' || status === 'pending') return 'orange';
  return 'default';
}
