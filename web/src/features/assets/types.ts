import type { components } from '../../shared/api/generated';

export type AssetKind = components['schemas']['AssetKindDto'];
export type AssetStatus = components['schemas']['AssetStatusDto'];
export type ReviewState = components['schemas']['ReviewStateDto'];
export type AssetSummary = components['schemas']['AssetSummaryResponse'];
export type Asset = components['schemas']['AssetResponse'];
export type AssetVersion = components['schemas']['VersionResponse'];
export type AssetDefinition = components['schemas']['AssetDefinitionResponse'];
export type ModelDefinition = components['schemas']['ModelDefinitionResponse'];
export type ProviderDefinition = components['schemas']['ProviderDefinitionResponse'];
export type RouteDefinition = components['schemas']['RouteDefinitionResponse'];
export type RouteCandidate = components['schemas']['RouteCandidateResponse'];
export type ProviderProtocol = components['schemas']['ProviderProtocolDto'];
export type ProviderModel = components['schemas']['ProviderModelResponse'];
export type ProviderModelRequest = components['schemas']['ProviderModelRequest'];
export type ProviderReasoning = components['schemas']['ProviderReasoningResponse'];
export type ProviderReasoningLevel = components['schemas']['ProviderReasoningLevelResponse'];
export type InputModality = components['schemas']['InputModalityDto'];
export type ReasoningLevel = components['schemas']['ReasoningLevelKeyDto'];
export type AssetListResponse = components['schemas']['AssetListResponse'];
export type AssetMutationResponse = components['schemas']['AssetMutationResponse'];
export type AssetDiff = components['schemas']['AssetDiffResponse'];
export type AssetSnapshot = components['schemas']['AssetSnapshotResponse'];
export type SnapshotHealth = components['schemas']['SnapshotHealthDto'];
export type SnapshotFailure = components['schemas']['SnapshotFailureDto'];
export type ModelDiscoveryResponse = components['schemas']['ModelDiscoveryResponse'];
export type ModelDiscoveryItem = components['schemas']['ModelDiscoveryItemResponse'];

export type CreateModelRequest = components['schemas']['CreateModelRequest'];
export type CreateProviderRequest = components['schemas']['CreateProviderRequest'];
export type CreateRouteRequest = components['schemas']['CreateRouteRequest'];
export type UpdateModelDraftRequest = components['schemas']['UpdateModelDraftRequest'];
export type UpdateProviderDraftRequest = components['schemas']['UpdateProviderDraftRequest'];
export type UpdateRouteDraftRequest = components['schemas']['UpdateRouteDraftRequest'];

export type CreateAssetRequest =
  | CreateModelRequest
  | CreateProviderRequest
  | CreateRouteRequest;
export type UpdateAssetDraftRequest =
  | UpdateModelDraftRequest
  | UpdateProviderDraftRequest
  | UpdateRouteDraftRequest;
export type AssetVersionAction = 'publish' | 'disable';

export interface AssetListQuery {
  page: number;
  page_size: number;
  query?: string;
  status?: AssetStatus;
}

export function isModelDefinition(
  definition: AssetDefinition,
): definition is ModelDefinition {
  return 'capabilities' in definition;
}

export function isProviderDefinition(
  definition: AssetDefinition,
): definition is ProviderDefinition {
  return 'base_url' in definition;
}

export function isRouteDefinition(
  definition: AssetDefinition,
): definition is RouteDefinition {
  return 'model_id' in definition;
}
