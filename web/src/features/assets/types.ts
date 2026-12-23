import type { components } from '../../shared/api/generated';

export type AssetKind = components['schemas']['AssetKindDto'];
export type AssetStatus = components['schemas']['AssetStatusDto'];
export type AssetSummary = components['schemas']['AssetSummaryResponse'];
export type Asset = components['schemas']['AssetResponse'];
export type AssetDefinition = components['schemas']['AssetDefinitionResponse'];
export type ModelDefinition = components['schemas']['ModelDefinitionResponse'];
export type ProviderDefinition = components['schemas']['ProviderDefinitionResponse'];
export type ChannelDefinition = components['schemas']['ChannelDefinitionResponse'];
export type RouteDefinition = components['schemas']['RouteDefinitionResponse'];
export type RouteCandidate = components['schemas']['RouteCandidateResponse'];
export type ProviderProtocol = components['schemas']['ProviderProtocolDto'];
export type ProviderModel = components['schemas']['ProviderModelResponse'];
export type ProviderModelRequest = components['schemas']['ProviderModelRequest'];
export type ChannelModel = components['schemas']['ChannelModelResponse'];
export type ChannelModelRequest = components['schemas']['ChannelModelRequest'];
export type ProviderReasoning = components['schemas']['ProviderReasoningResponse'];
export type ProviderReasoningLevel = components['schemas']['ProviderReasoningLevelResponse'];
export type InputModality = components['schemas']['InputModalityDto'];
export type ReasoningLevel = components['schemas']['ReasoningLevelKeyDto'];
export type Currency = components['schemas']['CurrencyDto'];
export type ModelPricing = components['schemas']['PricingDto'];
export type AssetListResponse = components['schemas']['AssetListResponse'];
export type AssetMutationResponse = components['schemas']['AssetMutationResponse'];
export type AssetSnapshot = components['schemas']['AssetSnapshotResponse'];
export type SnapshotHealth = components['schemas']['SnapshotHealthDto'];
export type SnapshotFailure = components['schemas']['SnapshotFailureDto'];
export type ModelDiscoveryResponse = components['schemas']['ModelDiscoveryResponse'];
export type ModelDiscoveryItem = components['schemas']['ModelDiscoveryItemResponse'];
export type ChannelCredential =
  components['schemas']['ChannelCredentialStatusResponse'];
export type ChannelCredentialList =
  components['schemas']['ChannelCredentialListResponse'];
export type ChannelCredentialMutation =
  components['schemas']['ChannelCredentialMutationResponse'];

// Optional tenant_id until generated.ts is regenerated from updated OpenAPI.
type TenantScopedCreate<T> = T & { tenant_id?: string };

export type CreateModelRequest = TenantScopedCreate<
  components['schemas']['CreateModelRequest']
>;
export type CreateProviderRequest = TenantScopedCreate<
  components['schemas']['CreateProviderRequest']
>;
export type CreateChannelRequest = TenantScopedCreate<
  components['schemas']['CreateChannelRequest']
>;
export type CreateRouteRequest = TenantScopedCreate<
  components['schemas']['CreateRouteRequest']
>;
export type UpdateModelRequest = components['schemas']['UpdateModelRequest'];
export type UpdateProviderRequest = components['schemas']['UpdateProviderRequest'];
export type UpdateChannelRequest = components['schemas']['UpdateChannelRequest'];
export type UpdateRouteRequest = components['schemas']['UpdateRouteRequest'];
export type CreateChannelCredentialRequest =
  components['schemas']['CreateChannelCredentialRequest'];
export type RotateChannelCredentialRequest =
  components['schemas']['RotateChannelCredentialRequest'];

export type CreateAssetRequest =
  | CreateModelRequest
  | CreateProviderRequest
  | CreateChannelRequest
  | CreateRouteRequest;
export type UpdateAssetRequest =
  | UpdateModelRequest
  | UpdateProviderRequest
  | UpdateChannelRequest
  | UpdateRouteRequest;

export interface AssetListQuery {
  page: number;
  page_size: number;
  query?: string;
  status?: AssetStatus;
  model_id?: string;
  group_id?: string;
  tenant_id?: string;
}

export function isModelDefinition(
  definition: AssetDefinition,
): definition is ModelDefinition {
  return 'max_context_tokens' in definition && 'max_request_bytes' in definition;
}

export function isProviderDefinition(
  definition: AssetDefinition,
): definition is ProviderDefinition {
  return (
    'models' in definition &&
    'protocol' in definition &&
    'base_url' in definition &&
    !('provider_id' in definition)
  );
}

export function isChannelDefinition(
  definition: AssetDefinition,
): definition is ChannelDefinition {
  return 'provider_id' in definition && 'models' in definition;
}

export function isRouteDefinition(
  definition: AssetDefinition,
): definition is RouteDefinition {
  return 'model_id' in definition;
}
