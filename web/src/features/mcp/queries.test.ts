import { describe, expect, it } from 'vitest';
import {
  mcpCurrentPolicyQueryKey,
  mcpRestApisListQueryKey,
  mcpServicesListQueryKey,
  mcpToolsListQueryKey,
} from './queries';

describe('mcp query keys include tenant_id', () => {
  it('isolates every MCP collection and policy cache by tenant_id', () => {
    const keyFactories = [
      mcpRestApisListQueryKey,
      mcpToolsListQueryKey,
      mcpServicesListQueryKey,
      mcpCurrentPolicyQueryKey,
    ];
    for (const factory of keyFactories) {
      const defaultKey = factory();
      const tenantAKey = factory('tenant-a-uuid');
      const tenantBKey = factory('tenant-b-uuid');
      expect(defaultKey).not.toEqual(tenantAKey);
      expect(tenantAKey).not.toEqual(tenantBKey);
      expect(JSON.stringify(defaultKey)).toContain('tenant_id');
      expect(JSON.stringify(tenantAKey)).toContain('tenant-a-uuid');
    }
  });
});
