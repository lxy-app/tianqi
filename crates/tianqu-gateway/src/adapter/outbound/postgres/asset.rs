use std::collections::{BTreeMap, BTreeSet};

use async_trait::async_trait;
use serde_json::Value;
use sqlx::{FromRow, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    NewAuditEvent, PgTransaction, PostgresStore, escape_like_pattern, insert_audit_event,
    pagination,
};
use crate::{
    application::asset::{
        AssetApplicationError, AssetListQuery, AssetPage, AssetSnapshotStore, AssetStatusFilter,
        AssetStore, AssetSummary, AssetWriteTransaction, AuditContext,
    },
    domain::{
        asset::{
            Asset, AssetDefinition, AssetDiff, AssetError, AssetKind, AssetVersion, DisablePlan,
            DraftPlan, InputModality, ModelCapability, ModelDefinition, ProviderBaseUrl,
            ProviderDefinition, ProviderModelDefinition, ProviderReasoning, PublishPlan,
            ReasoningLevel, ReasoningLevelKey, ReviewState, RouteCandidate, RouteDefinition,
            validate_asset_name,
        },
        snapshot::{SnapshotAsset, SnapshotData},
    },
};

type AssetResult<T> = Result<T, AssetApplicationError>;

const ASSET_LIST_FROM: &str = r#"
FROM assets a
JOIN tenants t ON t.id = a.tenant_id
LEFT JOIN LATERAL (
    SELECT av.version, av.state
    FROM asset_versions av
    WHERE av.asset_id = a.id
      AND av.state = 'draft'
    ORDER BY av.version DESC
    LIMIT 1
) open_asset ON true
LEFT JOIN LATERAL (
    SELECT pav.display_name
    FROM provider_asset_versions pav
    WHERE pav.asset_id = a.id
      AND pav.version = COALESCE(open_asset.version, a.current_version)
) provider_meta ON true
"#;

#[derive(FromRow)]
struct AssetListRow {
    id: Uuid,
    kind: String,
    name: String,
    display_name: Option<String>,
    disabled_at: Option<OffsetDateTime>,
    current_version: Option<i64>,
    open_version: Option<i64>,
    open_state: Option<String>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

#[derive(FromRow)]
struct AssetRow {
    id: Uuid,
    tenant: String,
    kind: String,
    name: String,
    disabled_at: Option<OffsetDateTime>,
    current_version: Option<i64>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

#[derive(FromRow)]
struct AssetVersionRow {
    version: i64,
    state: String,
    submitted_by: Option<Uuid>,
    submitted_at: Option<OffsetDateTime>,
    reviewed_by: Option<Uuid>,
    reviewed_at: Option<OffsetDateTime>,
    published_by: Option<Uuid>,
    published_at: Option<OffsetDateTime>,
}

#[derive(FromRow)]
struct ModelDefinitionRow {
    text_chat: bool,
    max_context_tokens: i64,
    max_request_bytes: i64,
}

#[derive(FromRow)]
struct ProviderDefinitionRow {
    protocol: String,
    base_url: String,
    credential_ref: String,
    display_name: Option<String>,
}

#[derive(FromRow)]
struct ProviderModelRow {
    provider_model_id: Uuid,
    upstream_model: String,
    display_name: Option<String>,
    max_context_tokens: i64,
    max_output_tokens: i64,
    input_modalities: Vec<String>,
    reasoning_enabled: bool,
    position: i32,
}

#[derive(FromRow)]
struct ProviderReasoningLevelRow {
    provider_model_id: Uuid,
    level: String,
    api_value: Option<String>,
    position: i32,
}

#[derive(FromRow)]
struct RouteDefinitionRow {
    model_asset_id: Uuid,
}

#[derive(FromRow)]
struct RouteCandidateRow {
    provider_asset_id: Uuid,
    provider_model_id: Option<Uuid>,
    position: i32,
    weight: i32,
}

#[derive(FromRow)]
struct SnapshotAssetRow {
    id: Uuid,
    tenant: String,
    kind: String,
    name: String,
    version: i64,
    state: String,
    disabled_at: Option<OffsetDateTime>,
}

struct PostgresAssetWriteTransaction {
    transaction: PgTransaction,
    kind: AssetKind,
    asset_id: Uuid,
    locked_release_version: Option<u64>,
}

fn unavailable<T>() -> AssetResult<T> {
    Err(AssetApplicationError::StoreUnavailable)
}

fn database_version(version: u64) -> AssetResult<i64> {
    i64::try_from(version).map_err(|_| AssetApplicationError::StoreUnavailable)
}

fn domain_version(version: i64) -> AssetResult<u64> {
    u64::try_from(version).map_err(|_| AssetApplicationError::StoreUnavailable)
}

fn require_one_row(rows_affected: u64) -> AssetResult<()> {
    if rows_affected == 1 {
        Ok(())
    } else {
        Err(AssetApplicationError::VersionConflict)
    }
}

fn is_constraint_violation(error: &sqlx::Error, constraint: &str) -> bool {
    error
        .as_database_error()
        .is_some_and(|database| database.constraint() == Some(constraint))
}

fn push_list_filters(
    query: &mut QueryBuilder<Postgres>,
    kind: AssetKind,
    filters: &AssetListQuery,
) {
    query.push(" WHERE a.kind = ");
    query.push_bind(kind.as_str());
    if let Some(search) = filters.query.as_deref() {
        query.push(" AND a.name ILIKE ");
        query.push_bind(format!("%{}%", escape_like_pattern(search)));
        query.push(" ESCAPE '\\'");
    }
    match filters.status {
        Some(AssetStatusFilter::Draft) => {
            query.push(" AND a.disabled_at IS NULL AND open_asset.state = 'draft'")
        }
        Some(AssetStatusFilter::Published) => query.push(
            " AND a.disabled_at IS NULL AND a.current_version IS NOT NULL AND open_asset.version IS NULL",
        ),
        Some(AssetStatusFilter::Disabled) => query.push(" AND a.disabled_at IS NOT NULL"),
        None => query.push(""),
    };
}

impl TryFrom<AssetListRow> for AssetSummary {
    type Error = AssetApplicationError;

    fn try_from(row: AssetListRow) -> AssetResult<Self> {
        let kind = AssetKind::from_str(&row.kind).ok_or(AssetApplicationError::StoreUnavailable)?;
        let current_version = row.current_version.map(domain_version).transpose()?;
        let open_version = row.open_version.map(domain_version).transpose()?;
        let open_state = row
            .open_state
            .as_deref()
            .map(|state| {
                ReviewState::from_str(state).ok_or(AssetApplicationError::StoreUnavailable)
            })
            .transpose()?;
        if open_version.is_some() != open_state.is_some()
            || current_version == Some(0)
            || open_version == Some(0)
        {
            return unavailable();
        }
        Ok(Self {
            id: row.id,
            kind,
            name: row.name,
            display_name: row.display_name,
            disabled_at: row.disabled_at,
            current_version,
            open_version,
            open_state,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

async fn load_definition(
    transaction: &mut PgTransaction,
    kind: AssetKind,
    asset_id: Uuid,
    version: i64,
) -> AssetResult<AssetDefinition> {
    match kind {
        AssetKind::Model => {
            let row = sqlx::query_as::<_, ModelDefinitionRow>(
                "SELECT text_chat, max_context_tokens, max_request_bytes
                 FROM model_asset_versions
                 WHERE asset_id = $1 AND version = $2",
            )
            .bind(asset_id)
            .bind(version)
            .fetch_one(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let mut capabilities = BTreeSet::new();
            if row.text_chat {
                capabilities.insert(ModelCapability::TextChat);
            }
            Ok(AssetDefinition::Model(ModelDefinition {
                capabilities,
                max_context_tokens: u32::try_from(row.max_context_tokens)
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?,
                max_request_bytes: u32::try_from(row.max_request_bytes)
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?,
            }))
        }
        AssetKind::Provider => {
            let row = sqlx::query_as::<_, ProviderDefinitionRow>(
                "SELECT protocol, base_url, credential_ref, display_name
                 FROM provider_asset_versions
                 WHERE asset_id = $1 AND version = $2",
            )
            .bind(asset_id)
            .bind(version)
            .fetch_one(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let protocol = crate::domain::asset::ProviderProtocol::from_str(&row.protocol)
                .ok_or(AssetApplicationError::StoreUnavailable)?;
            let base_url = ProviderBaseUrl::parse(&row.base_url)
                .map_err(|_| AssetApplicationError::StoreUnavailable)?;

            let model_rows = sqlx::query_as::<_, ProviderModelRow>(
                "SELECT version.provider_model_id, model.upstream_model,
                        version.display_name, version.max_context_tokens,
                        version.max_output_tokens, version.input_modalities,
                        version.reasoning_enabled, version.position
                 FROM provider_model_versions version
                 JOIN provider_models model
                   ON model.id = version.provider_model_id
                  AND model.provider_asset_id = version.asset_id
                 WHERE version.asset_id = $1 AND version.version = $2
                 ORDER BY version.position",
            )
            .bind(asset_id)
            .bind(version)
            .fetch_all(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let mut reasoning_rows = sqlx::query_as::<_, ProviderReasoningLevelRow>(
                "SELECT provider_model_id, level, api_value, position
                 FROM provider_model_reasoning_levels
                 WHERE asset_id = $1 AND version = $2
                 ORDER BY provider_model_id, position",
            )
            .bind(asset_id)
            .bind(version)
            .fetch_all(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .into_iter()
            .fold(BTreeMap::<Uuid, Vec<_>>::new(), |mut grouped, row| {
                grouped.entry(row.provider_model_id).or_default().push(row);
                grouped
            });

            let mut models = Vec::with_capacity(model_rows.len());
            for (index, model_row) in model_rows.into_iter().enumerate() {
                let position = usize::try_from(model_row.position)
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
                if position != index {
                    return unavailable();
                }
                let mut input_modalities = BTreeSet::new();
                for modality in model_row.input_modalities {
                    input_modalities.insert(
                        InputModality::from_str(&modality)
                            .ok_or(AssetApplicationError::StoreUnavailable)?,
                    );
                }
                let levels = reasoning_rows
                    .remove(&model_row.provider_model_id)
                    .unwrap_or_default();
                let reasoning = if model_row.reasoning_enabled {
                    if levels.is_empty() {
                        return unavailable();
                    }
                    let mut parsed_levels = Vec::with_capacity(levels.len());
                    for (level_index, level_row) in levels.into_iter().enumerate() {
                        if usize::try_from(level_row.position)
                            .map_err(|_| AssetApplicationError::StoreUnavailable)?
                            != level_index
                        {
                            return unavailable();
                        }
                        parsed_levels.push(ReasoningLevel {
                            level: ReasoningLevelKey::from_str(&level_row.level)
                                .ok_or(AssetApplicationError::StoreUnavailable)?,
                            api_value: level_row.api_value,
                        });
                    }
                    Some(ProviderReasoning {
                        levels: parsed_levels,
                    })
                } else {
                    if !levels.is_empty() {
                        return unavailable();
                    }
                    None
                };
                let provider_model_id = model_row.provider_model_id;
                models.push(ProviderModelDefinition {
                    provider_model_id,
                    upstream_model: model_row.upstream_model,
                    display_name: model_row.display_name,
                    max_context_tokens: u32::try_from(model_row.max_context_tokens)
                        .map_err(|_| AssetApplicationError::StoreUnavailable)?,
                    max_output_tokens: u32::try_from(model_row.max_output_tokens)
                        .map_err(|_| AssetApplicationError::StoreUnavailable)?,
                    input_modalities,
                    reasoning,
                    position: u32::try_from(index)
                        .map_err(|_| AssetApplicationError::StoreUnavailable)?,
                });
            }
            if !reasoning_rows.is_empty() {
                return unavailable();
            }

            Ok(AssetDefinition::Provider(ProviderDefinition {
                protocol,
                base_url,
                credential_ref: row.credential_ref,
                display_name: row.display_name,
                models,
            }))
        }
        AssetKind::Route => {
            let route = sqlx::query_as::<_, RouteDefinitionRow>(
                "SELECT model_asset_id
                 FROM route_asset_versions
                 WHERE asset_id = $1 AND version = $2",
            )
            .bind(asset_id)
            .bind(version)
            .fetch_one(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let rows = sqlx::query_as::<_, RouteCandidateRow>(
                "SELECT provider_asset_id, provider_model_id, position, weight
                 FROM route_asset_candidates
                 WHERE asset_id = $1 AND version = $2
                 ORDER BY position",
            )
            .bind(asset_id)
            .bind(version)
            .fetch_all(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let mut candidates = Vec::with_capacity(rows.len());
            for (index, row) in rows.into_iter().enumerate() {
                let position = usize::try_from(row.position)
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
                if position != index {
                    return unavailable();
                }
                candidates.push(RouteCandidate {
                    provider_id: row.provider_asset_id,
                    provider_model_id: row.provider_model_id,
                    weight: u32::try_from(row.weight)
                        .map_err(|_| AssetApplicationError::StoreUnavailable)?,
                });
            }
            Ok(AssetDefinition::Route(RouteDefinition {
                model_id: route.model_asset_id,
                candidates,
            }))
        }
    }
}

async fn fetch_asset(
    transaction: &mut PgTransaction,
    kind: AssetKind,
    id: Uuid,
    for_update: bool,
) -> AssetResult<Option<Asset>> {
    let mut query = QueryBuilder::<Postgres>::new(
        "SELECT a.id, t.slug AS tenant, a.kind, a.name, a.disabled_at,
                a.current_version, a.created_at, a.updated_at
         FROM assets a
         JOIN tenants t ON t.id = a.tenant_id
         WHERE a.id = ",
    );
    query.push_bind(id);
    query.push(" AND a.kind = ");
    query.push_bind(kind.as_str());
    if for_update {
        query.push(" FOR UPDATE OF a");
    }
    let Some(row) = query
        .build_query_as::<AssetRow>()
        .fetch_optional(&mut **transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?
    else {
        return Ok(None);
    };
    let stored_kind =
        AssetKind::from_str(&row.kind).ok_or(AssetApplicationError::StoreUnavailable)?;
    if stored_kind != kind {
        return unavailable();
    }
    validate_asset_name(kind, &row.name).map_err(|_| AssetApplicationError::StoreUnavailable)?;
    if row.tenant.trim().is_empty() {
        return unavailable();
    }

    let version_rows = sqlx::query_as::<_, AssetVersionRow>(
        "SELECT version, state, submitted_by, submitted_at,
                reviewed_by, reviewed_at, published_by, published_at
         FROM asset_versions
         WHERE asset_id = $1
         ORDER BY version",
    )
    .bind(id)
    .fetch_all(&mut **transaction)
    .await
    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    let mut versions = BTreeMap::new();
    for version_row in version_rows {
        let version = domain_version(version_row.version)?;
        let state = ReviewState::from_str(&version_row.state)
            .ok_or(AssetApplicationError::StoreUnavailable)?;
        let definition = load_definition(transaction, kind, id, version_row.version).await?;
        let asset_version = AssetVersion {
            version,
            state,
            definition,
            submitted_by: version_row.submitted_by,
            submitted_at: version_row.submitted_at,
            reviewed_by: version_row.reviewed_by,
            reviewed_at: version_row.reviewed_at,
            published_by: version_row.published_by,
            published_at: version_row.published_at,
        };
        asset_version
            .validate()
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        if versions.insert(version, asset_version).is_some() {
            return unavailable();
        }
    }
    let current_version = row.current_version.map(domain_version).transpose()?;
    if current_version == Some(0)
        || current_version.is_some_and(|version| {
            versions.get(&version).is_none_or(|current| {
                current.state != ReviewState::Published || current.version != version
            })
        })
    {
        return unavailable();
    }

    Ok(Some(Asset {
        id: row.id,
        tenant: row.tenant,
        kind,
        name: row.name,
        disabled_at: row.disabled_at,
        current_version,
        versions,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }))
}

async fn insert_definition(
    transaction: &mut PgTransaction,
    asset_id: Uuid,
    version: i64,
    definition: &AssetDefinition,
) -> AssetResult<()> {
    match definition {
        AssetDefinition::Model(model) => {
            require_one_row(
                sqlx::query(
                    "INSERT INTO model_asset_versions (
                        asset_id, version, text_chat, max_context_tokens, max_request_bytes
                     ) VALUES ($1, $2, $3, $4, $5)",
                )
                .bind(asset_id)
                .bind(version)
                .bind(model.capabilities.contains(&ModelCapability::TextChat))
                .bind(i64::from(model.max_context_tokens))
                .bind(i64::from(model.max_request_bytes))
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
        }
        AssetDefinition::Provider(provider) => {
            require_one_row(
                sqlx::query(
                    "INSERT INTO provider_asset_versions (
                        asset_id, version, protocol, base_url, credential_ref, display_name
                     ) VALUES ($1, $2, $3, $4, $5, $6)",
                )
                .bind(asset_id)
                .bind(version)
                .bind(provider.protocol.as_str())
                .bind(provider.base_url.as_str())
                .bind(&provider.credential_ref)
                .bind(&provider.display_name)
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
            insert_provider_models(transaction, asset_id, version, provider).await?;
        }
        AssetDefinition::Route(route) => {
            require_one_row(
                sqlx::query(
                    "INSERT INTO route_asset_versions (asset_id, version, model_asset_id)
                     VALUES ($1, $2, $3)",
                )
                .bind(asset_id)
                .bind(version)
                .bind(route.model_id)
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
            insert_route_candidates(transaction, asset_id, version, route).await?;
        }
    }
    Ok(())
}

async fn ensure_provider_model(
    transaction: &mut PgTransaction,
    provider_asset_id: Uuid,
    model: &ProviderModelDefinition,
) -> AssetResult<Uuid> {
    let existing = sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM provider_models
         WHERE provider_asset_id = $1 AND upstream_model = $2",
    )
    .bind(provider_asset_id)
    .bind(&model.upstream_model)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    if let Some(existing) = existing {
        if existing != model.provider_model_id {
            return Err(AssetError::ProviderModelIdentityConflict {
                provider_model_id: model.provider_model_id,
            }
            .into());
        }
        return Ok(existing);
    }

    sqlx::query(
        "INSERT INTO provider_models (id, provider_asset_id, upstream_model)
         VALUES ($1, $2, $3)",
    )
    .bind(model.provider_model_id)
    .bind(provider_asset_id)
    .bind(&model.upstream_model)
    .execute(&mut **transaction)
    .await
    .map_err(|error| {
        if error
            .as_database_error()
            .is_some_and(|database| database.code().as_deref() == Some("23505"))
        {
            AssetError::ProviderModelIdentityConflict {
                provider_model_id: model.provider_model_id,
            }
            .into()
        } else {
            AssetApplicationError::StoreUnavailable
        }
    })?;
    Ok(model.provider_model_id)
}

async fn insert_provider_models(
    transaction: &mut PgTransaction,
    asset_id: Uuid,
    version: i64,
    provider: &ProviderDefinition,
) -> AssetResult<()> {
    for (index, model) in provider.models.iter().enumerate() {
        let provider_model_id = ensure_provider_model(transaction, asset_id, model).await?;
        let position = i32::try_from(index).map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let input_modalities = model
            .input_modalities
            .iter()
            .map(|modality| modality.as_str().to_owned())
            .collect::<Vec<_>>();
        require_one_row(
            sqlx::query(
                "INSERT INTO provider_model_versions (
                    asset_id, version, provider_model_id, display_name,
                    max_context_tokens, max_output_tokens, input_modalities,
                    reasoning_enabled, position
                 ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            )
            .bind(asset_id)
            .bind(version)
            .bind(provider_model_id)
            .bind(&model.display_name)
            .bind(i64::from(model.max_context_tokens))
            .bind(i64::from(model.max_output_tokens))
            .bind(input_modalities)
            .bind(model.reasoning.is_some())
            .bind(position)
            .execute(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        if let Some(reasoning) = &model.reasoning {
            for (level_index, level) in reasoning.levels.iter().enumerate() {
                let level_position = i32::try_from(level_index)
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
                require_one_row(
                    sqlx::query(
                        "INSERT INTO provider_model_reasoning_levels (
                            asset_id, version, provider_model_id, level, api_value, position
                         ) VALUES ($1, $2, $3, $4, $5, $6)",
                    )
                    .bind(asset_id)
                    .bind(version)
                    .bind(provider_model_id)
                    .bind(level.level.as_str())
                    .bind(&level.api_value)
                    .bind(level_position)
                    .execute(&mut **transaction)
                    .await
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?
                    .rows_affected(),
                )?;
            }
        }
    }
    Ok(())
}

async fn insert_route_candidates(
    transaction: &mut PgTransaction,
    asset_id: Uuid,
    version: i64,
    route: &RouteDefinition,
) -> AssetResult<()> {
    for (index, candidate) in route.candidates.iter().enumerate() {
        let position = i32::try_from(index).map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let weight =
            i32::try_from(candidate.weight).map_err(|_| AssetApplicationError::StoreUnavailable)?;
        require_one_row(
            sqlx::query(
                "INSERT INTO route_asset_candidates (
                    asset_id, version, provider_asset_id, provider_model_id, position, weight
                 ) SELECT $1, $2, $3, $4, $5, $6
                 WHERE EXISTS (
                    SELECT 1 FROM asset_versions
                    WHERE asset_id = $1 AND version = $2
                      AND state = 'draft'
                 )",
            )
            .bind(asset_id)
            .bind(version)
            .bind(candidate.provider_id)
            .bind(candidate.provider_model_id)
            .bind(position)
            .bind(weight)
            .execute(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
    }
    Ok(())
}

async fn update_definition(
    transaction: &mut PgTransaction,
    asset_id: Uuid,
    version: i64,
    definition: &AssetDefinition,
) -> AssetResult<()> {
    match definition {
        AssetDefinition::Model(model) => {
            require_one_row(
                sqlx::query(
                    "UPDATE model_asset_versions
                     SET text_chat = $3, max_context_tokens = $4, max_request_bytes = $5
                     WHERE asset_id = $1 AND version = $2
                       AND EXISTS (
                           SELECT 1 FROM asset_versions
                           WHERE asset_id = $1 AND version = $2 AND state = 'draft'
                       )",
                )
                .bind(asset_id)
                .bind(version)
                .bind(model.capabilities.contains(&ModelCapability::TextChat))
                .bind(i64::from(model.max_context_tokens))
                .bind(i64::from(model.max_request_bytes))
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
        }
        AssetDefinition::Provider(provider) => {
            require_one_row(
                sqlx::query(
                    "UPDATE provider_asset_versions
                     SET protocol = $3, base_url = $4, credential_ref = $5,
                         display_name = $6
                     WHERE asset_id = $1 AND version = $2
                       AND EXISTS (
                           SELECT 1 FROM asset_versions
                           WHERE asset_id = $1 AND version = $2 AND state = 'draft'
                       )",
                )
                .bind(asset_id)
                .bind(version)
                .bind(provider.protocol.as_str())
                .bind(provider.base_url.as_str())
                .bind(&provider.credential_ref)
                .bind(&provider.display_name)
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
            sqlx::query(
                "DELETE FROM provider_model_versions
                 WHERE asset_id = $1 AND version = $2
                   AND EXISTS (
                       SELECT 1 FROM asset_versions
                       WHERE asset_id = $1 AND version = $2 AND state = 'draft'
                   )",
            )
            .bind(asset_id)
            .bind(version)
            .execute(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            insert_provider_models(transaction, asset_id, version, provider).await?;
        }
        AssetDefinition::Route(route) => {
            require_one_row(
                sqlx::query(
                    "UPDATE route_asset_versions
                     SET model_asset_id = $3
                     WHERE asset_id = $1 AND version = $2
                       AND EXISTS (
                           SELECT 1 FROM asset_versions
                           WHERE asset_id = $1 AND version = $2 AND state = 'draft'
                       )",
                )
                .bind(asset_id)
                .bind(version)
                .bind(route.model_id)
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
            sqlx::query(
                "DELETE FROM route_asset_candidates
                 WHERE asset_id = $1 AND version = $2
                   AND EXISTS (
                       SELECT 1 FROM asset_versions
                       WHERE asset_id = $1 AND version = $2
                         AND state = 'draft'
                   )",
            )
            .bind(asset_id)
            .bind(version)
            .execute(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            insert_route_candidates(transaction, asset_id, version, route).await?;
        }
    }
    Ok(())
}

fn diff_json(diff: &AssetDiff) -> Value {
    serde_json::json!({
        "from_version": diff.from_version,
        "to_version": diff.to_version,
        "changes": diff.changes.iter().map(|change| serde_json::json!({
            "field": change.field.as_str(),
            "before": change.before.as_deref(),
            "after": change.after.as_deref(),
        })).collect::<Vec<_>>(),
    })
}

fn disabled_diff_json(plan: &DisablePlan) -> Value {
    serde_json::json!({
        "from_version": plan.version,
        "to_version": plan.version,
        "changes": [{
            "field": "disabled_at",
            "before": Value::Null,
            "after": plan.disabled_at.to_string(),
        }],
    })
}

fn audit_details(
    context: &AuditContext,
    asset_id: Uuid,
    asset_version: u64,
    diff: Value,
    release_version: Option<u64>,
) -> BTreeMap<String, Value> {
    let mut details = BTreeMap::from([
        (
            "actor_user_id".to_owned(),
            context.actor_user_id.to_string().into(),
        ),
        ("request_id".to_owned(), context.request_id.clone().into()),
        ("asset_id".to_owned(), asset_id.to_string().into()),
        ("asset_version".to_owned(), asset_version.into()),
        ("diff".to_owned(), diff),
    ]);
    if let Some(release_version) = release_version {
        details.insert("release_version".to_owned(), release_version.into());
    }
    details
}

async fn record_audit(
    transaction: &mut PgTransaction,
    event_type: &'static str,
    context: &AuditContext,
    occurred_at: OffsetDateTime,
    details: BTreeMap<String, Value>,
) -> AssetResult<()> {
    insert_audit_event(
        &mut **transaction,
        NewAuditEvent {
            event_type,
            actor_user_id: Some(context.actor_user_id),
            subject_user_id: None,
            result: "success",
            request_id: context.request_id.clone(),
            occurred_at,
            details,
        },
    )
    .await
    .map_err(|_| AssetApplicationError::StoreUnavailable)
}

struct NewReleaseHistory<'a> {
    release_version: u64,
    asset_id: Uuid,
    asset_version: u64,
    event_type: &'static str,
    context: &'a AuditContext,
    diff: Value,
    created_at: OffsetDateTime,
}

async fn insert_release_history(
    transaction: &mut PgTransaction,
    history: NewReleaseHistory<'_>,
) -> AssetResult<()> {
    let diff = serde_json::to_string(&history.diff)
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    require_one_row(
        sqlx::query(
            "INSERT INTO asset_release_history (
                release_version, asset_id, asset_version, event_type,
                actor_user_id, request_id, diff, created_at
             ) VALUES ($1, $2, $3, $4, $5, $6, $7::jsonb, $8)",
        )
        .bind(database_version(history.release_version)?)
        .bind(history.asset_id)
        .bind(database_version(history.asset_version)?)
        .bind(history.event_type)
        .bind(history.context.actor_user_id)
        .bind(&history.context.request_id)
        .bind(diff)
        .bind(history.created_at)
        .execute(&mut **transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?
        .rows_affected(),
    )
}

impl PostgresAssetWriteTransaction {
    fn target_matches(&self, definition: &AssetDefinition) -> AssetResult<()> {
        if definition.kind() == self.kind {
            Ok(())
        } else {
            unavailable()
        }
    }

    fn locked_release_version(&self) -> AssetResult<u64> {
        self.locked_release_version
            .ok_or(AssetApplicationError::StoreUnavailable)
    }

    async fn advance_release(&mut self) -> AssetResult<u64> {
        let previous = self.locked_release_version()?;
        let next = previous
            .checked_add(1)
            .ok_or(AssetApplicationError::StoreUnavailable)?;
        require_one_row(
            sqlx::query(
                "UPDATE asset_release_state
                 SET version = $1
                 WHERE singleton = true AND version = $2",
            )
            .bind(database_version(next)?)
            .bind(database_version(previous)?)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        self.locked_release_version = Some(next);
        Ok(next)
    }

    async fn touch_asset(&mut self, updated_at: OffsetDateTime) -> AssetResult<()> {
        require_one_row(
            sqlx::query(
                "UPDATE assets SET updated_at = $3
                 WHERE id = $1 AND kind = $2",
            )
            .bind(self.asset_id)
            .bind(self.kind.as_str())
            .bind(updated_at)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )
    }

    async fn current_asset(&mut self) -> AssetResult<Asset> {
        fetch_asset(&mut self.transaction, self.kind, self.asset_id, false)
            .await?
            .ok_or(AssetApplicationError::NotFound)
    }
}

#[async_trait]
impl AssetStore for PostgresStore {
    async fn list_assets(&self, kind: AssetKind, query: AssetListQuery) -> AssetResult<AssetPage> {
        let mut count = QueryBuilder::<Postgres>::new("SELECT count(*)::bigint ");
        count.push(ASSET_LIST_FROM);
        push_list_filters(&mut count, kind, &query);
        let total = count
            .build_query_scalar::<i64>()
            .fetch_one(&self.pool)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let total = domain_version(total)?;
        let (limit, offset) = pagination(query.page, query.page_size)
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;

        let mut items = QueryBuilder::<Postgres>::new(
            "SELECT a.id, a.kind, a.name, provider_meta.display_name, a.disabled_at,
                    a.current_version, open_asset.version AS open_version,
                    open_asset.state AS open_state, a.created_at, a.updated_at ",
        );
        items.push(ASSET_LIST_FROM);
        push_list_filters(&mut items, kind, &query);
        items.push(" ORDER BY a.updated_at DESC, a.id DESC LIMIT ");
        items.push_bind(limit);
        items.push(" OFFSET ");
        items.push_bind(offset);
        let items = items
            .build_query_as::<AssetListRow>()
            .fetch_all(&self.pool)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .into_iter()
            .map(AssetSummary::try_from)
            .collect::<AssetResult<Vec<_>>>()?;
        Ok(AssetPage {
            items,
            page: query.page,
            page_size: query.page_size,
            total,
        })
    }

    async fn asset_detail(&self, kind: AssetKind, id: Uuid) -> AssetResult<Option<Asset>> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let asset = fetch_asset(&mut transaction, kind, id, false).await?;
        transaction
            .commit()
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        Ok(asset)
    }

    async fn begin_asset_create(
        &self,
        kind: AssetKind,
    ) -> AssetResult<Box<dyn AssetWriteTransaction>> {
        let transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        Ok(Box::new(PostgresAssetWriteTransaction {
            transaction,
            kind,
            asset_id: Uuid::nil(),
            locked_release_version: None,
        }))
    }

    async fn begin_asset_write(
        &self,
        kind: AssetKind,
        id: Uuid,
    ) -> AssetResult<Box<dyn AssetWriteTransaction>> {
        let transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        Ok(Box::new(PostgresAssetWriteTransaction {
            transaction,
            kind,
            asset_id: id,
            locked_release_version: None,
        }))
    }
}

#[async_trait]
impl AssetWriteTransaction for PostgresAssetWriteTransaction {
    async fn create_draft(
        &mut self,
        context: AuditContext,
        name: String,
        definition: AssetDefinition,
    ) -> AssetResult<Asset> {
        self.target_matches(&definition)?;
        self.locked_release_version()?;
        if !self.asset_id.is_nil() {
            return unavailable();
        }
        let now = OffsetDateTime::now_utc();
        let asset_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO assets (tenant_id, kind, name, created_at, updated_at)
             SELECT id, $1, $2, $3, $3 FROM tenants WHERE slug = 'default'
             RETURNING id",
        )
        .bind(self.kind.as_str())
        .bind(&name)
        .bind(now)
        .fetch_optional(&mut *self.transaction)
        .await
        .map_err(|error| {
            if is_constraint_violation(&error, "assets_tenant_kind_name_key") {
                AssetApplicationError::NameConflict
            } else {
                AssetApplicationError::StoreUnavailable
            }
        })?
        .ok_or(AssetApplicationError::StoreUnavailable)?;
        self.asset_id = asset_id;
        let (_, plan) = Asset::create(
            asset_id,
            "default".to_owned(),
            self.kind,
            name,
            definition,
            now,
        )?;
        let version = database_version(plan.version)?;
        require_one_row(
            sqlx::query(
                "INSERT INTO asset_versions (
                    asset_id, version, state, created_at, updated_at
                 ) VALUES ($1, $2, 'draft', $3, $3)",
            )
            .bind(asset_id)
            .bind(version)
            .bind(now)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        insert_definition(&mut self.transaction, asset_id, version, &plan.definition).await?;
        record_audit(
            &mut self.transaction,
            "asset.create",
            &context,
            now,
            audit_details(
                &context,
                asset_id,
                plan.version,
                diff_json(&plan.diff),
                None,
            ),
        )
        .await?;
        self.current_asset().await
    }

    async fn lock_release(&mut self) -> AssetResult<()> {
        let version = sqlx::query_scalar::<_, i64>(
            "SELECT version FROM asset_release_state WHERE singleton = true FOR UPDATE",
        )
        .fetch_one(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        self.locked_release_version = Some(domain_version(version)?);
        Ok(())
    }

    async fn asset(&mut self) -> AssetResult<Option<Asset>> {
        fetch_asset(&mut self.transaction, self.kind, self.asset_id, true).await
    }

    async fn apply_draft(&mut self, context: AuditContext, plan: DraftPlan) -> AssetResult<Asset> {
        self.target_matches(&plan.definition)?;
        if !plan.changed {
            return self.current_asset().await;
        }
        let version = database_version(plan.version)?;
        let now = OffsetDateTime::now_utc();
        if plan.new_version {
            require_one_row(
                sqlx::query(
                    "INSERT INTO asset_versions (
                        asset_id, version, state, created_at, updated_at
                     ) VALUES ($1, $2, 'draft', $3, $3)",
                )
                .bind(self.asset_id)
                .bind(version)
                .bind(now)
                .execute(&mut *self.transaction)
                .await
                .map_err(|error| {
                    if error
                        .as_database_error()
                        .is_some_and(|database| database.code().as_deref() == Some("23505"))
                    {
                        AssetApplicationError::VersionConflict
                    } else {
                        AssetApplicationError::StoreUnavailable
                    }
                })?
                .rows_affected(),
            )?;
            insert_definition(
                &mut self.transaction,
                self.asset_id,
                version,
                &plan.definition,
            )
            .await?;
        } else {
            require_one_row(
                sqlx::query(
                    "UPDATE asset_versions
                     SET updated_at = $3, reviewed_by = NULL, reviewed_at = NULL
                     WHERE asset_id = $1 AND version = $2 AND state = 'draft'",
                )
                .bind(self.asset_id)
                .bind(version)
                .bind(now)
                .execute(&mut *self.transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
            update_definition(
                &mut self.transaction,
                self.asset_id,
                version,
                &plan.definition,
            )
            .await?;
        }
        self.touch_asset(now).await?;
        record_audit(
            &mut self.transaction,
            "asset.draft",
            &context,
            now,
            audit_details(
                &context,
                self.asset_id,
                plan.version,
                diff_json(&plan.diff),
                None,
            ),
        )
        .await?;
        self.current_asset().await
    }

    async fn publication_asset(&mut self, kind: AssetKind, id: Uuid) -> AssetResult<Option<Asset>> {
        fetch_asset(&mut self.transaction, kind, id, false).await
    }

    async fn another_enabled_route_exists(
        &mut self,
        model_id: Uuid,
        excluded_route_id: Uuid,
    ) -> AssetResult<bool> {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1
                FROM assets route
                JOIN asset_versions current_version
                  ON current_version.asset_id = route.id
                 AND current_version.version = route.current_version
                 AND current_version.state = 'published'
                JOIN route_asset_versions definition
                  ON definition.asset_id = route.id
                 AND definition.version = current_version.version
                WHERE route.kind = 'route'
                  AND route.id <> $2
                  AND route.disabled_at IS NULL
                  AND definition.model_asset_id = $1
            )",
        )
        .bind(model_id)
        .bind(excluded_route_id)
        .fetch_one(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)
    }

    async fn provider_models_in_use(&mut self, provider_id: Uuid) -> AssetResult<Vec<Uuid>> {
        sqlx::query_scalar::<_, Uuid>(
            "SELECT DISTINCT candidate.provider_model_id
             FROM route_asset_candidates candidate
             JOIN assets route
               ON route.id = candidate.asset_id
              AND route.kind = 'route'
              AND route.disabled_at IS NULL
             JOIN asset_versions current_version
               ON current_version.asset_id = route.id
              AND current_version.version = route.current_version
              AND current_version.version = candidate.version
              AND current_version.state = 'published'
             WHERE candidate.provider_asset_id = $1
               AND candidate.provider_model_id IS NOT NULL",
        )
        .bind(provider_id)
        .fetch_all(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)
    }

    async fn apply_publish(
        &mut self,
        context: AuditContext,
        plan: PublishPlan,
    ) -> AssetResult<(Asset, u64)> {
        self.target_matches(&plan.definition)?;
        if plan.published_by != context.actor_user_id {
            return unavailable();
        }
        if !plan.changed {
            let release_version = self.locked_release_version()?;
            return Ok((self.current_asset().await?, release_version));
        }
        let version = database_version(plan.version)?;
        require_one_row(
            sqlx::query(
                "UPDATE asset_versions
                 SET state = 'published', published_by = $3, published_at = $4, updated_at = $4
                 WHERE asset_id = $1 AND version = $2 AND state = 'draft'",
            )
            .bind(self.asset_id)
            .bind(version)
            .bind(plan.published_by)
            .bind(plan.published_at)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        require_one_row(
            sqlx::query(
                "UPDATE assets
                 SET current_version = $2, disabled_at = NULL, updated_at = $3
                 WHERE id = $1 AND kind = $4",
            )
            .bind(self.asset_id)
            .bind(version)
            .bind(plan.published_at)
            .bind(self.kind.as_str())
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        let release_version = self.advance_release().await?;
        let diff = diff_json(&plan.diff);
        insert_release_history(
            &mut self.transaction,
            NewReleaseHistory {
                release_version,
                asset_id: self.asset_id,
                asset_version: plan.version,
                event_type: "asset.publish",
                context: &context,
                diff: diff.clone(),
                created_at: plan.published_at,
            },
        )
        .await?;
        record_audit(
            &mut self.transaction,
            "asset.publish",
            &context,
            plan.published_at,
            audit_details(
                &context,
                self.asset_id,
                plan.version,
                diff,
                Some(release_version),
            ),
        )
        .await?;
        Ok((self.current_asset().await?, release_version))
    }

    async fn apply_disable(
        &mut self,
        context: AuditContext,
        plan: DisablePlan,
    ) -> AssetResult<(Asset, u64)> {
        if !plan.changed {
            let release_version = self.locked_release_version()?;
            return Ok((self.current_asset().await?, release_version));
        }
        let version = database_version(plan.version)?;
        require_one_row(
            sqlx::query(
                "UPDATE assets
                 SET disabled_at = $3, updated_at = $3
                 WHERE id = $1 AND kind = $2 AND current_version = $4",
            )
            .bind(self.asset_id)
            .bind(self.kind.as_str())
            .bind(plan.disabled_at)
            .bind(version)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        let release_version = self.advance_release().await?;
        let diff = disabled_diff_json(&plan);
        insert_release_history(
            &mut self.transaction,
            NewReleaseHistory {
                release_version,
                asset_id: self.asset_id,
                asset_version: plan.version,
                event_type: "asset.disable",
                context: &context,
                diff: diff.clone(),
                created_at: plan.disabled_at,
            },
        )
        .await?;
        record_audit(
            &mut self.transaction,
            "asset.disable",
            &context,
            plan.disabled_at,
            audit_details(
                &context,
                self.asset_id,
                plan.version,
                diff,
                Some(release_version),
            ),
        )
        .await?;
        Ok((self.current_asset().await?, release_version))
    }

    async fn commit(self: Box<Self>) -> AssetResult<()> {
        self.transaction
            .commit()
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)
    }
}

#[async_trait]
impl AssetSnapshotStore for PostgresStore {
    async fn load_snapshot(&self) -> AssetResult<SnapshotData> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let release_version = sqlx::query_scalar::<_, i64>(
            "SELECT version FROM asset_release_state WHERE singleton = true",
        )
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let release_version = domain_version(release_version)?;
        let rows = sqlx::query_as::<_, SnapshotAssetRow>(
            "SELECT a.id, t.slug AS tenant, a.kind, a.name,
                    av.version, av.state, a.disabled_at
             FROM assets a
             JOIN tenants t ON t.id = a.tenant_id
             JOIN asset_versions av
               ON av.asset_id = a.id AND av.version = a.current_version
             ORDER BY a.kind, a.id",
        )
        .fetch_all(&mut *transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let mut assets = Vec::with_capacity(rows.len());
        for row in rows {
            let kind =
                AssetKind::from_str(&row.kind).ok_or(AssetApplicationError::StoreUnavailable)?;
            let state =
                ReviewState::from_str(&row.state).ok_or(AssetApplicationError::StoreUnavailable)?;
            if state != ReviewState::Published {
                return unavailable();
            }
            validate_asset_name(kind, &row.name)
                .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let version = domain_version(row.version)?;
            let definition = load_definition(&mut transaction, kind, row.id, row.version).await?;
            definition
                .validate()
                .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            if definition.kind() != kind || row.tenant.trim().is_empty() {
                return unavailable();
            }
            assets.push(SnapshotAsset {
                id: row.id,
                tenant: row.tenant,
                kind,
                name: row.name,
                version,
                disabled: row.disabled_at.is_some(),
                definition,
            });
        }
        transaction
            .commit()
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        Ok(SnapshotData {
            release_version,
            assets,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use sqlx::PgPool;
    use sqlx::postgres::PgPoolOptions;
    use tokio::sync::Barrier;

    use super::*;
    use crate::{
        application::asset::{
            AssetChangeNotifier, AssetService, NotificationError, ProviderTargetError,
            ProviderTargetValidator,
        },
        domain::{
            identity::{ManagementRole, Principal},
            snapshot::{AssetSnapshot, SnapshotResolveError},
        },
    };

    struct TestDatabase {
        store: Arc<PostgresStore>,
        admin: PgPool,
        schema: String,
    }

    impl TestDatabase {
        async fn new() -> Self {
            let url = std::env::var("TIANQU_TEST_DATABASE_URL").expect(
                "TIANQU_TEST_DATABASE_URL must point to an isolated PostgreSQL 18 database",
            );
            let admin = PgPool::connect(&url).await.expect("connect test database");
            let schema = format!("asset_test_{}", Uuid::new_v4().simple());
            // Schema names are generated exclusively from UUID hex digits above.
            sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
                .execute(&admin)
                .await
                .expect("create isolated schema");
            let connection_schema = schema.clone();
            let pool = PgPoolOptions::new()
                .max_connections(6)
                .after_connect(move |connection, _| {
                    let schema = connection_schema.clone();
                    Box::pin(async move {
                        // The schema is the UUID-generated identifier captured above.
                        sqlx::query(sqlx::AssertSqlSafe(format!(
                            "SET search_path TO {schema}, public"
                        )))
                        .execute(connection)
                        .await?;
                        Ok(())
                    })
                })
                .connect(&url)
                .await
                .expect("connect schema pool");
            let store = Arc::new(PostgresStore::new(pool));
            store.migrate().await.expect("run all migrations");
            Self {
                store,
                admin,
                schema,
            }
        }

        async fn actor(&self) -> Principal {
            let user_id = sqlx::query_scalar::<_, Uuid>(
                "INSERT INTO users (
                    tenant_id, issuer, subject, display_name, source, status, created_at, updated_at
                 ) SELECT id, 'test', $1, 'Test Admin', 'test', 'active', NOW(), NOW()
                 FROM tenants WHERE slug = 'default'
                 RETURNING id",
            )
            .bind(format!("actor-{}", Uuid::new_v4()))
            .fetch_one(&self.store.pool)
            .await
            .expect("insert actor");
            Principal {
                user_id,
                subject: "test-admin".to_owned(),
                tenant: "default".to_owned(),
                roles: BTreeSet::from([ManagementRole::PlatformAdmin, ManagementRole::Auditor]),
            }
        }

        async fn cleanup(self) {
            // The schema was generated from UUID hex digits in TestDatabase::new.
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP SCHEMA {} CASCADE",
                self.schema
            )))
            .execute(&self.admin)
            .await
            .expect("drop isolated schema");
        }
    }

    struct AllowTargets;

    #[async_trait]
    impl ProviderTargetValidator for AllowTargets {
        async fn validate(&self, _: &ProviderBaseUrl) -> Result<(), ProviderTargetError> {
            Ok(())
        }
    }

    #[derive(Default)]
    struct RecordingNotifier {
        versions: Mutex<Vec<u64>>,
    }

    impl AssetChangeNotifier for RecordingNotifier {
        fn notify(&self, release_version: u64) -> Result<(), NotificationError> {
            self.versions
                .lock()
                .map_err(|_| NotificationError)?
                .push(release_version);
            Ok(())
        }
    }

    fn service(store: Arc<PostgresStore>, notifier: Arc<RecordingNotifier>) -> AssetService {
        AssetService::new(store, notifier, Arc::new(AllowTargets))
    }

    fn model_definition() -> AssetDefinition {
        AssetDefinition::Model(ModelDefinition {
            capabilities: BTreeSet::from([ModelCapability::TextChat]),
            max_context_tokens: 32_000,
            max_request_bytes: 1024 * 1024,
        })
    }

    fn provider_definition() -> (AssetDefinition, Uuid) {
        let provider_model_id = Uuid::new_v4();
        (
            AssetDefinition::Provider(ProviderDefinition {
                protocol: crate::domain::asset::ProviderProtocol::AnthropicMessages,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid URL"),
                credential_ref: "providers/primary".to_owned(),
                display_name: Some("Primary Provider".to_owned()),
                models: vec![ProviderModelDefinition {
                    provider_model_id,
                    upstream_model: "upstream-chat".to_owned(),
                    display_name: None,
                    max_context_tokens: 32_000,
                    max_output_tokens: 8_000,
                    input_modalities: BTreeSet::from([InputModality::Text]),
                    reasoning: None,
                    position: 0,
                }],
            }),
            provider_model_id,
        )
    }

    async fn create_published(
        service: &AssetService,
        principal: &Principal,
        kind: AssetKind,
        name: &str,
        definition: AssetDefinition,
    ) -> Asset {
        let created = service
            .create_asset(
                principal,
                kind,
                name.to_owned(),
                definition,
                "req-create".to_owned(),
            )
            .await
            .expect("create and publish asset");
        assert!(created.release_version.is_some());
        assert_eq!(created.asset.current_version, Some(1));
        created.asset
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQU_TEST_DATABASE_URL"]
    async fn postgres_release_workflow_is_transactional_and_immutable() {
        let database = TestDatabase::new().await;
        let principal = database.actor().await;
        let notifier = Arc::new(RecordingNotifier::default());
        let service = service(database.store.clone(), notifier.clone());
        let model = create_published(
            &service,
            &principal,
            AssetKind::Model,
            "chat-default",
            model_definition(),
        )
        .await;
        let (provider_definition_value, provider_model_id) = provider_definition();
        let provider = create_published(
            &service,
            &principal,
            AssetKind::Provider,
            "primary",
            provider_definition_value,
        )
        .await;
        create_published(
            &service,
            &principal,
            AssetKind::Route,
            "chat-route",
            AssetDefinition::Route(RouteDefinition {
                model_id: model.id,
                candidates: vec![RouteCandidate {
                    provider_id: provider.id,
                    provider_model_id: Some(provider_model_id),
                    weight: 1,
                }],
            }),
        )
        .await;

        let data = database.store.load_snapshot().await.expect("load release");
        assert_eq!(data.release_version, 3);
        let snapshot = AssetSnapshot::build(data).expect("valid snapshot");
        assert_eq!(
            snapshot
                .select_route("chat-default", 0)
                .expect("route")
                .provider_id,
            provider.id
        );
        let publish_audits = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM audit_events WHERE event_type = 'asset.publish'",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("count publish audits");
        assert_eq!(publish_audits, 3);
        let audit_details_text = sqlx::query_scalar::<_, String>(
            "SELECT details::text FROM audit_events
             WHERE event_type = 'asset.publish' AND request_id = 'req-create'
             ORDER BY occurred_at LIMIT 1",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("read structured audit");
        let audit_details: Value =
            serde_json::from_str(&audit_details_text).expect("structured audit JSON");
        assert_eq!(
            audit_details["actor_user_id"],
            principal.user_id.to_string()
        );
        assert_eq!(audit_details["asset_version"], 1);
        assert!(audit_details["release_version"].is_number());
        assert!(audit_details["diff"]["changes"].is_array());
        let immutable = sqlx::query(
            "UPDATE provider_asset_versions SET credential_ref = 'tampered'
             WHERE asset_id = $1 AND version = 1",
        )
        .bind(provider.id)
        .execute(&database.store.pool)
        .await;
        assert!(immutable.is_err(), "published details must be immutable");

        service
            .disable(
                &principal,
                AssetKind::Provider,
                provider.id,
                1,
                "req-disable".to_owned(),
            )
            .await
            .expect("disable provider");
        let disabled_data = database
            .store
            .load_snapshot()
            .await
            .expect("load disabled release");
        assert_eq!(disabled_data.release_version, 4);
        let disabled_snapshot =
            AssetSnapshot::build(disabled_data).expect("valid disabled snapshot");
        assert_eq!(
            disabled_snapshot.select_route("chat-default", 0).err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
        service
            .update_draft(
                &principal,
                AssetKind::Provider,
                provider.id,
                provider_definition().0,
                crate::application::asset::DraftUpdateOptions {
                    expected_open_version: Some(1),
                    expected_source_state: ReviewState::Published,
                    preserve_provider_catalog: true,
                },
                "req-disabled-republish".to_owned(),
            )
            .await
            .expect("editing a disabled asset publishes and re-enables its recovery version");
        let draft_page = service
            .list_assets(
                &principal,
                AssetKind::Provider,
                AssetListQuery {
                    page: 1,
                    page_size: 20,
                    query: None,
                    status: Some(AssetStatusFilter::Draft),
                },
            )
            .await
            .expect("draft filter");
        assert_eq!(
            draft_page.total, 0,
            "disabled assets must not leak into open-state filters"
        );
        let disabled_page = service
            .list_assets(
                &principal,
                AssetKind::Provider,
                AssetListQuery {
                    page: 1,
                    page_size: 20,
                    query: None,
                    status: Some(AssetStatusFilter::Disabled),
                },
            )
            .await
            .expect("disabled filter");
        assert_eq!(disabled_page.total, 0);
        let data = database
            .store
            .load_snapshot()
            .await
            .expect("load republished release");
        assert_eq!(data.release_version, 5);
        let snapshot = AssetSnapshot::build(data).expect("valid republished snapshot");
        assert_eq!(
            snapshot
                .select_route("chat-default", 0)
                .expect("restored route")
                .provider_id,
            provider.id
        );
        assert_eq!(
            notifier.versions.lock().expect("notifications").as_slice(),
            &[1, 2, 3, 4, 5]
        );
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQU_TEST_DATABASE_URL"]
    async fn provider_update_ignores_models_referenced_only_by_historical_routes() {
        let database = TestDatabase::new().await;
        let principal = database.actor().await;
        let notifier = Arc::new(RecordingNotifier::default());
        let service = service(database.store.clone(), notifier.clone());
        let model = create_published(
            &service,
            &principal,
            AssetKind::Model,
            "chat-default",
            model_definition(),
        )
        .await;
        let (provider_a_definition, provider_a_model_id) = provider_definition();
        let provider_a = create_published(
            &service,
            &principal,
            AssetKind::Provider,
            "provider-a",
            provider_a_definition,
        )
        .await;
        let (provider_b_definition, provider_b_model_id) = provider_definition();
        let provider_b = create_published(
            &service,
            &principal,
            AssetKind::Provider,
            "provider-b",
            provider_b_definition,
        )
        .await;
        let route = create_published(
            &service,
            &principal,
            AssetKind::Route,
            "chat-route",
            AssetDefinition::Route(RouteDefinition {
                model_id: model.id,
                candidates: vec![RouteCandidate {
                    provider_id: provider_a.id,
                    provider_model_id: Some(provider_a_model_id),
                    weight: 1,
                }],
            }),
        )
        .await;

        let route_update = service
            .update_draft(
                &principal,
                AssetKind::Route,
                route.id,
                AssetDefinition::Route(RouteDefinition {
                    model_id: model.id,
                    candidates: vec![RouteCandidate {
                        provider_id: provider_b.id,
                        provider_model_id: Some(provider_b_model_id),
                        weight: 1,
                    }],
                }),
                crate::application::asset::DraftUpdateOptions {
                    expected_open_version: Some(1),
                    expected_source_state: ReviewState::Published,
                    preserve_provider_catalog: false,
                },
                "req-route-v2".to_owned(),
            )
            .await
            .expect("publish route v2 with provider B");
        assert_eq!(route_update.asset.current_version, Some(2));
        assert_eq!(route_update.release_version, Some(5));
        let historical_route = route_update
            .asset
            .version(1)
            .expect("route v1 remains stored");
        let AssetDefinition::Route(historical_route) = &historical_route.definition else {
            panic!("route v1 must retain a route definition");
        };
        assert_eq!(historical_route.candidates.len(), 1);
        assert_eq!(
            historical_route.candidates[0].provider_id, provider_a.id,
            "the regression setup requires route v1 to keep its historical provider A reference"
        );
        assert_eq!(
            historical_route.candidates[0].provider_model_id,
            Some(provider_a_model_id)
        );

        let mut empty_provider_a = provider_a
            .current_definition()
            .expect("provider A v1 definition")
            .clone();
        let AssetDefinition::Provider(provider_a_definition) = &mut empty_provider_a else {
            panic!("provider A must retain a provider definition");
        };
        provider_a_definition.models.clear();
        let provider_a_update = service
            .update_draft(
                &principal,
                AssetKind::Provider,
                provider_a.id,
                empty_provider_a,
                crate::application::asset::DraftUpdateOptions {
                    expected_open_version: Some(1),
                    expected_source_state: ReviewState::Published,
                    preserve_provider_catalog: false,
                },
                "req-provider-a-v2".to_owned(),
            )
            .await
            .expect("historical route v1 references must not block provider A v2");
        assert_eq!(provider_a_update.asset.current_version, Some(2));
        assert_eq!(provider_a_update.release_version, Some(6));
        assert!(provider_a_update.asset.open_version().is_none());
        let AssetDefinition::Provider(current_provider_a) = provider_a_update
            .asset
            .current_definition()
            .expect("provider A v2 definition")
        else {
            panic!("provider A v2 must contain a provider definition");
        };
        assert!(current_provider_a.models.is_empty());

        let data = database
            .store
            .load_snapshot()
            .await
            .expect("load release 6");
        assert_eq!(data.release_version, 6);
        let snapshot = AssetSnapshot::build(data).expect("valid release 6 snapshot");
        assert_eq!(snapshot.release_version(), 6);
        let selection = snapshot
            .select_route("chat-default", 0)
            .expect("route v2 selects provider B");
        assert_eq!(selection.route_id, route.id);
        assert_eq!(selection.route_version, 2);
        assert_eq!(selection.provider_id, provider_b.id);
        assert_eq!(selection.provider_version, 1);
        assert!(selection.provider.model(provider_b_model_id).is_some());

        let releases = sqlx::query_scalar::<_, i64>(
            "SELECT release_version FROM asset_release_history ORDER BY release_version",
        )
        .fetch_all(&database.store.pool)
        .await
        .expect("list release history");
        assert_eq!(releases, vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(
            notifier.versions.lock().expect("notifications").as_slice(),
            &[1, 2, 3, 4, 5, 6]
        );
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQU_TEST_DATABASE_URL"]
    async fn concurrent_publish_of_one_version_creates_one_release_and_audit() {
        let database = TestDatabase::new().await;
        let principal = database.actor().await;
        let notifier = Arc::new(RecordingNotifier::default());
        let service = service(database.store.clone(), notifier.clone());
        let mut create = database
            .store
            .begin_asset_create(AssetKind::Model)
            .await
            .expect("begin create");
        create.lock_release().await.expect("lock release");
        let created = create
            .create_draft(
                AuditContext {
                    actor_user_id: principal.user_id,
                    request_id: "req-create".to_owned(),
                },
                "chat-default".to_owned(),
                model_definition(),
            )
            .await
            .expect("create legacy draft");
        create.commit().await.expect("commit legacy draft");

        let barrier = Arc::new(Barrier::new(2));
        let first = {
            let service = service.clone();
            let principal = principal.clone();
            let barrier = barrier.clone();
            async move {
                barrier.wait().await;
                service
                    .publish(
                        &principal,
                        AssetKind::Model,
                        created.id,
                        1,
                        "req-first".to_owned(),
                    )
                    .await
            }
        };
        let second = {
            let service = service.clone();
            let principal = principal.clone();
            let barrier = barrier.clone();
            async move {
                barrier.wait().await;
                service
                    .publish(
                        &principal,
                        AssetKind::Model,
                        created.id,
                        1,
                        "req-second".to_owned(),
                    )
                    .await
            }
        };
        let (first, second) = tokio::join!(first, second);
        let changed = [
            first.expect("first publish").changed,
            second.expect("second publish").changed,
        ];
        assert_eq!(changed.iter().filter(|changed| **changed).count(), 1);
        let release = sqlx::query_scalar::<_, i64>(
            "SELECT version FROM asset_release_state WHERE singleton = true",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("release version");
        assert_eq!(release, 1);
        let audits = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM audit_events WHERE event_type = 'asset.publish'",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("audit count");
        assert_eq!(audits, 1);
        assert_eq!(
            notifier.versions.lock().expect("notifications").as_slice(),
            &[1]
        );
        database.cleanup().await;
    }
}
