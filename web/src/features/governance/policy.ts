import type { ApiKeyPolicy } from './types';

export const apiKeyPolicyRule =
  '租户或用户任一开启即可创建；两侧都关闭后已有 Key 也不可调用。';

export function isApiKeyAccessEnabled(
  tenantPolicy: ApiKeyPolicy,
  userPolicy: ApiKeyPolicy,
) {
  return tenantPolicy.enabled || userPolicy.enabled;
}
