import type { components } from '../../shared/api/generated';

export type McpRestApi = components['schemas']['RestApiResponse'];
export type McpRestOperation = components['schemas']['RestOperationResponse'];
export type McpTool = components['schemas']['ToolResponse'];
export type McpToolVersion = components['schemas']['ToolVersionResponse'];
export type McpService = components['schemas']['ServiceResponse'];
export type McpServiceVersion = components['schemas']['ServiceVersionResponse'];
export type McpToolExposure = components['schemas']['ToolExposureResponse'];
export type McpPolicyRelease = components['schemas']['PolicyReleaseResponse'];
export type McpPolicyRule = components['schemas']['PolicyRuleDto'];
export type McpCurrentPolicy = components['schemas']['CurrentPolicyResponse'];
export type McpPolicyAction = components['schemas']['PolicyActionDto'];
export type McpPolicyEffect = components['schemas']['PolicyEffectDto'];
export type McpHttpMethod = components['schemas']['HttpMethodDto'];
export type McpToolEffect = components['schemas']['ToolEffectDto'];
export type McpRiskLevel = components['schemas']['RiskLevelDto'];
type TenantScopedCreate<T> = T & { tenant_id?: string };

export type CreateMcpRestApiRequest = TenantScopedCreate<
  components['schemas']['CreateRestApiRequest']
>;
export type CreateMcpOperationRequest = components['schemas']['CreateOperationRequest'];
export type CreateMcpToolRequest = TenantScopedCreate<
  components['schemas']['CreateToolRequest']
>;
export type CreateMcpToolVersionRequest =
  components['schemas']['CreateToolVersionRequest'];
export type CreateMcpServiceRequest = TenantScopedCreate<
  components['schemas']['CreateServiceRequest']
>;
export type CreateMcpServiceVersionRequest =
  components['schemas']['CreateServiceVersionRequest'];
export type McpToolExposureRequest = components['schemas']['ToolExposureRequest'];
export type PublishMcpPolicyRequest = components['schemas']['PublishPolicyRequest'];
