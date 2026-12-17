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
        AssetStore, AssetSummary, AssetWriteTransaction, AuditContext, EncryptedProviderCredential,
        StoredProviderCredential,
    },
    domain::{
        asset::{
            Asset, AssetDefinition, AssetError, AssetKind, DisablePlan, InputModality,
            ModelCapability, ModelDefinition, ProviderBaseUrl, ProviderDefinition,
            ProviderModelDefinition, ProviderReasoning, ReasoningLevel, ReasoningLevelKey,
            RouteCandidate, RouteDefinition, UpdatePlan, validate_asset_name,
        },
        snapshot::{SnapshotAsset, SnapshotData},
    },
};

type AssetResult<T> = Result<T, AssetApplicationError>;

const ASSET_LIST_FROM: &str = r#"
FROM assets a
JOIN tenants t ON t.id = a.tenant_id
LEFT JOIN provider_assets provider ON provider.asset_id = a.id
"#;

#[derive(FromRow)]
struct AssetListRow {
    id: Uuid,
    kind: String,
    name: String,
    display_name: Option<String>,
    disabled_at: Option<OffsetDateTime>,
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
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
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
    display_name: Option<String>,
}

#[derive(FromRow)]
struct ProviderCredentialRow {
    origin: String,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
    updated_at: OffsetDateTime,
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

struct PostgresAssetWriteTransaction {
    transaction: PgTransaction,
    kind: AssetKind,
    asset_id: Uuid,
    locked_revision: Option<u64>,
}

fn unavailable<T>() -> AssetResult<T> {
    Err(AssetApplicationError::StoreUnavailable)
}

fn database_u64(value: u64) -> AssetResult<i64> {
    i64::try_from(value).map_err(|_| AssetApplicationError::StoreUnavailable)
}

fn domain_u64(value: i64) -> AssetResult<u64> {
    u64::try_from(value).map_err(|_| AssetApplicationError::StoreUnavailable)
}

fn require_one_row(rows_affected: u64) -> AssetResult<()> {
    if rows_affected == 1 {
        Ok(())
    } else {
        Err(AssetApplicationError::Conflict)
    }
}

fn is_constraint_violation(error: &sqlx::Error, constraint: &str) -> bool {
    error
        .as_database_error()
        .is_some_and(|database| database.constraint() == Some(constraint))
}

fn is_unique_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .is_some_and(|database| database.code().as_deref() == Some("23505"))
}

fn is_foreign_key_violation(error: &sqlx::Error) -> bool {
    error
        .as_database_error()
        .is_some_and(|database| database.code().as_deref() == Some("23503"))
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
        Some(AssetStatusFilter::Enabled) => query.push(" AND a.disabled_at IS NULL"),
        Some(AssetStatusFilter::Disabled) => query.push(" AND a.disabled_at IS NOT NULL"),
        None => query.push(""),
    };
}

impl TryFrom<AssetListRow> for AssetSummary {
    type Error = AssetApplicationError;

    fn try_from(row: AssetListRow) -> AssetResult<Self> {
        let kind = AssetKind::from_str(&row.kind).ok_or(AssetApplicationError::StoreUnavailable)?;
        Ok(Self {
            id: row.id,
            kind,
            name: row.name,
            display_name: row.display_name,
            disabled_at: row.disabled_at,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }
}

async fn load_definition(
    transaction: &mut PgTransaction,
    kind: AssetKind,
    asset_id: Uuid,
) -> AssetResult<AssetDefinition> {
    match kind {
        AssetKind::Model => {
            let row = sqlx::query_as::<_, ModelDefinitionRow>(
                "SELECT text_chat, max_context_tokens, max_request_bytes
                 FROM model_assets
                 WHERE asset_id = $1",
            )
            .bind(asset_id)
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
                "SELECT protocol, base_url, display_name
                 FROM provider_assets
                 WHERE asset_id = $1",
            )
            .bind(asset_id)
            .fetch_one(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let protocol = crate::domain::asset::ProviderProtocol::from_str(&row.protocol)
                .ok_or(AssetApplicationError::StoreUnavailable)?;
            let base_url = ProviderBaseUrl::parse(&row.base_url)
                .map_err(|_| AssetApplicationError::StoreUnavailable)?;

            let model_rows = sqlx::query_as::<_, ProviderModelRow>(
                "SELECT catalog.provider_model_id, model.upstream_model,
                        catalog.display_name, catalog.max_context_tokens,
                        catalog.max_output_tokens, catalog.input_modalities,
                        catalog.reasoning_enabled, catalog.position
                 FROM provider_catalog catalog
                 JOIN provider_models model
                   ON model.id = catalog.provider_model_id
                  AND model.provider_asset_id = catalog.provider_asset_id
                 WHERE catalog.provider_asset_id = $1
                 ORDER BY catalog.position",
            )
            .bind(asset_id)
            .fetch_all(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let mut reasoning_rows = sqlx::query_as::<_, ProviderReasoningLevelRow>(
                "SELECT level.provider_model_id, level.level, level.api_value, level.position
                 FROM provider_catalog_reasoning_levels level
                 JOIN provider_catalog catalog
                   ON catalog.provider_model_id = level.provider_model_id
                 WHERE catalog.provider_asset_id = $1
                 ORDER BY level.provider_model_id, level.position",
            )
            .bind(asset_id)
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
                models.push(ProviderModelDefinition {
                    provider_model_id: model_row.provider_model_id,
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
                display_name: row.display_name,
                models,
            }))
        }
        AssetKind::Route => {
            let route = sqlx::query_as::<_, RouteDefinitionRow>(
                "SELECT model_asset_id
                 FROM route_assets
                 WHERE asset_id = $1",
            )
            .bind(asset_id)
            .fetch_one(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let rows = sqlx::query_as::<_, RouteCandidateRow>(
                "SELECT provider_asset_id, provider_model_id, position, weight
                 FROM route_candidates
                 WHERE asset_id = $1
                 ORDER BY position",
            )
            .bind(asset_id)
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
        "SELECT a.id, t.slug AS tenant, a.kind, a.name, a.disabled_at, a.created_at, a.updated_at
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
    let definition = load_definition(transaction, kind, id).await?;
    definition
        .validate()
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    Ok(Some(Asset {
        id: row.id,
        tenant: row.tenant,
        kind,
        name: row.name,
        disabled_at: row.disabled_at,
        definition,
        created_at: row.created_at,
        updated_at: row.updated_at,
    }))
}

async fn insert_definition(
    transaction: &mut PgTransaction,
    asset_id: Uuid,
    definition: &AssetDefinition,
) -> AssetResult<()> {
    match definition {
        AssetDefinition::Model(model) => {
            require_one_row(
                sqlx::query(
                    "INSERT INTO model_assets (
                        asset_id, text_chat, max_context_tokens, max_request_bytes
                     ) VALUES ($1, $2, $3, $4)",
                )
                .bind(asset_id)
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
                    "INSERT INTO provider_assets (asset_id, protocol, base_url, display_name)
                     VALUES ($1, $2, $3, $4)",
                )
                .bind(asset_id)
                .bind(provider.protocol.as_str())
                .bind(provider.base_url.as_str())
                .bind(&provider.display_name)
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
            insert_provider_catalog(transaction, asset_id, provider).await?;
        }
        AssetDefinition::Route(route) => {
            require_one_row(
                sqlx::query(
                    "INSERT INTO route_assets (asset_id, model_asset_id)
                     VALUES ($1, $2)",
                )
                .bind(asset_id)
                .bind(route.model_id)
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
            insert_route_candidates(transaction, asset_id, route).await?;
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
        if is_unique_violation(&error) {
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

async fn insert_provider_catalog(
    transaction: &mut PgTransaction,
    asset_id: Uuid,
    provider: &ProviderDefinition,
) -> AssetResult<()> {
    for (index, model) in provider.models.iter().enumerate() {
        let provider_model_id = ensure_provider_model(transaction, asset_id, model).await?;
        if provider_model_id != model.provider_model_id {
            return unavailable();
        }
        let position = i32::try_from(index).map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let input_modalities = model
            .input_modalities
            .iter()
            .map(|modality| modality.as_str().to_owned())
            .collect::<Vec<_>>();
        require_one_row(
            sqlx::query(
                "INSERT INTO provider_catalog (
                    provider_asset_id, provider_model_id, display_name,
                    max_context_tokens, max_output_tokens, input_modalities,
                    reasoning_enabled, position
                 ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            )
            .bind(asset_id)
            .bind(provider_model_id)
            .bind(&model.display_name)
            .bind(i64::from(model.max_context_tokens))
            .bind(i64::from(model.max_output_tokens))
            .bind(input_modalities)
            .bind(model.reasoning.is_some())
            .bind(position)
            .execute(&mut **transaction)
            .await
            .map_err(|error| {
                if is_foreign_key_violation(&error) {
                    AssetApplicationError::Conflict
                } else {
                    AssetApplicationError::StoreUnavailable
                }
            })?
            .rows_affected(),
        )?;
        if let Some(reasoning) = &model.reasoning {
            for (level_index, level) in reasoning.levels.iter().enumerate() {
                let level_position = i32::try_from(level_index)
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
                require_one_row(
                    sqlx::query(
                        "INSERT INTO provider_catalog_reasoning_levels (
                            provider_model_id, level, api_value, position
                         ) VALUES ($1, $2, $3, $4)",
                    )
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
    route: &RouteDefinition,
) -> AssetResult<()> {
    for (index, candidate) in route.candidates.iter().enumerate() {
        let position = i32::try_from(index).map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let weight =
            i32::try_from(candidate.weight).map_err(|_| AssetApplicationError::StoreUnavailable)?;
        require_one_row(
            sqlx::query(
                "INSERT INTO route_candidates (
                    asset_id, provider_asset_id, provider_model_id, position, weight
                 ) VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(asset_id)
            .bind(candidate.provider_id)
            .bind(candidate.provider_model_id)
            .bind(position)
            .bind(weight)
            .execute(&mut **transaction)
            .await
            .map_err(|error| {
                if is_foreign_key_violation(&error) {
                    AssetApplicationError::Conflict
                } else {
                    AssetApplicationError::StoreUnavailable
                }
            })?
            .rows_affected(),
        )?;
    }
    Ok(())
}

async fn update_definition(
    transaction: &mut PgTransaction,
    asset_id: Uuid,
    definition: &AssetDefinition,
) -> AssetResult<()> {
    match definition {
        AssetDefinition::Model(model) => {
            require_one_row(
                sqlx::query(
                    "UPDATE model_assets
                     SET text_chat = $2, max_context_tokens = $3, max_request_bytes = $4
                     WHERE asset_id = $1",
                )
                .bind(asset_id)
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
                    "UPDATE provider_assets
                     SET protocol = $2, base_url = $3, display_name = $4
                     WHERE asset_id = $1",
                )
                .bind(asset_id)
                .bind(provider.protocol.as_str())
                .bind(provider.base_url.as_str())
                .bind(&provider.display_name)
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
            sqlx::query("DELETE FROM provider_catalog WHERE provider_asset_id = $1")
                .bind(asset_id)
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            insert_provider_catalog(transaction, asset_id, provider).await?;
        }
        AssetDefinition::Route(route) => {
            require_one_row(
                sqlx::query(
                    "UPDATE route_assets
                     SET model_asset_id = $2
                     WHERE asset_id = $1",
                )
                .bind(asset_id)
                .bind(route.model_id)
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?
                .rows_affected(),
            )?;
            sqlx::query("DELETE FROM route_candidates WHERE asset_id = $1")
                .bind(asset_id)
                .execute(&mut **transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            insert_route_candidates(transaction, asset_id, route).await?;
        }
    }
    Ok(())
}

fn audit_details(context: &AuditContext, asset: &Asset, changed: bool) -> BTreeMap<String, Value> {
    BTreeMap::from([
        (
            "actor_user_id".to_owned(),
            context.actor_user_id.to_string().into(),
        ),
        ("request_id".to_owned(), context.request_id.clone().into()),
        ("asset_id".to_owned(), asset.id.to_string().into()),
        ("kind".to_owned(), asset.kind.as_str().to_owned().into()),
        ("name".to_owned(), asset.name.clone().into()),
        ("changed".to_owned(), changed.into()),
    ])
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

impl PostgresAssetWriteTransaction {
    fn target_matches(&self, definition: &AssetDefinition) -> AssetResult<()> {
        if definition.kind() == self.kind {
            Ok(())
        } else {
            unavailable()
        }
    }

    fn locked_revision(&self) -> AssetResult<u64> {
        self.locked_revision
            .ok_or(AssetApplicationError::StoreUnavailable)
    }

    async fn advance_change(&mut self) -> AssetResult<()> {
        let previous = self.locked_revision()?;
        let next = previous
            .checked_add(1)
            .ok_or(AssetApplicationError::StoreUnavailable)?;
        require_one_row(
            sqlx::query(
                "UPDATE asset_change_state
                 SET revision = $1
                 WHERE singleton = true AND revision = $2",
            )
            .bind(database_u64(next)?)
            .bind(database_u64(previous)?)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        self.locked_revision = Some(next);
        Ok(())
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
        let total = domain_u64(total)?;
        let (limit, offset) = pagination(query.page, query.page_size)
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;

        let mut items = QueryBuilder::<Postgres>::new(
            "SELECT a.id, a.kind, a.name, provider.display_name, a.disabled_at,
                    a.created_at, a.updated_at ",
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
            locked_revision: None,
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
            locked_revision: None,
        }))
    }

    async fn provider_credential(
        &self,
        provider_id: Uuid,
    ) -> AssetResult<Option<StoredProviderCredential>> {
        let row = sqlx::query_as::<_, ProviderCredentialRow>(
            "SELECT origin, nonce, ciphertext, updated_at
             FROM provider_credentials
             WHERE provider_id = $1",
        )
        .bind(provider_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        Ok(row.map(stored_credential))
    }
}

fn stored_credential(row: ProviderCredentialRow) -> StoredProviderCredential {
    StoredProviderCredential {
        credential: EncryptedProviderCredential::new(row.ciphertext, row.nonce, row.origin),
        updated_at: row.updated_at,
    }
}

#[async_trait]
impl AssetWriteTransaction for PostgresAssetWriteTransaction {
    async fn lock_change(&mut self) -> AssetResult<()> {
        let revision = sqlx::query_scalar::<_, i64>(
            "SELECT revision FROM asset_change_state WHERE singleton = true FOR UPDATE",
        )
        .fetch_one(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        self.locked_revision = Some(domain_u64(revision)?);
        Ok(())
    }

    async fn asset(&mut self) -> AssetResult<Option<Asset>> {
        fetch_asset(&mut self.transaction, self.kind, self.asset_id, true).await
    }

    async fn create_asset(
        &mut self,
        context: AuditContext,
        name: String,
        definition: AssetDefinition,
    ) -> AssetResult<Asset> {
        self.target_matches(&definition)?;
        self.locked_revision()?;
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
        let asset = Asset::create(
            asset_id,
            "default".to_owned(),
            self.kind,
            name,
            definition,
            now,
        )?;
        insert_definition(&mut self.transaction, asset_id, &asset.definition).await?;
        self.advance_change().await?;
        let asset = self.current_asset().await?;
        record_audit(
            &mut self.transaction,
            "asset.create",
            &context,
            now,
            audit_details(&context, &asset, true),
        )
        .await?;
        Ok(asset)
    }

    async fn apply_update(
        &mut self,
        context: AuditContext,
        plan: UpdatePlan,
    ) -> AssetResult<Asset> {
        self.target_matches(&plan.definition)?;
        if !plan.changed {
            return self.current_asset().await;
        }
        let now = OffsetDateTime::now_utc();
        update_definition(&mut self.transaction, self.asset_id, &plan.definition).await?;
        require_one_row(
            sqlx::query(
                "UPDATE assets
                 SET disabled_at = NULL, updated_at = $3
                 WHERE id = $1 AND kind = $2",
            )
            .bind(self.asset_id)
            .bind(self.kind.as_str())
            .bind(now)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        self.advance_change().await?;
        let asset = self.current_asset().await?;
        record_audit(
            &mut self.transaction,
            "asset.update",
            &context,
            now,
            audit_details(&context, &asset, true),
        )
        .await?;
        Ok(asset)
    }

    async fn asset_by_id(&mut self, kind: AssetKind, id: Uuid) -> AssetResult<Option<Asset>> {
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
                JOIN route_assets definition ON definition.asset_id = route.id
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
             FROM route_candidates candidate
             JOIN assets route
               ON route.id = candidate.asset_id
              AND route.kind = 'route'
              AND route.disabled_at IS NULL
             WHERE candidate.provider_asset_id = $1
               AND candidate.provider_model_id IS NOT NULL",
        )
        .bind(provider_id)
        .fetch_all(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)
    }

    async fn provider_credential(
        &mut self,
        provider_id: Uuid,
    ) -> AssetResult<Option<StoredProviderCredential>> {
        let row = sqlx::query_as::<_, ProviderCredentialRow>(
            "SELECT origin, nonce, ciphertext, updated_at
             FROM provider_credentials
             WHERE provider_id = $1",
        )
        .bind(provider_id)
        .fetch_optional(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        Ok(row.map(stored_credential))
    }

    async fn set_provider_credential(
        &mut self,
        context: AuditContext,
        provider_id: Uuid,
        credential: EncryptedProviderCredential,
    ) -> AssetResult<()> {
        if self.kind != AssetKind::Provider || provider_id != self.asset_id {
            return unavailable();
        }
        let now = OffsetDateTime::now_utc();
        let exists = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1 FROM assets WHERE id = $1 AND kind = 'provider'
             )",
        )
        .bind(provider_id)
        .fetch_one(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        if !exists {
            return Err(AssetApplicationError::NotFound);
        }
        sqlx::query(
            "INSERT INTO provider_credentials (
                provider_id, origin, nonce, ciphertext, updated_by, updated_at
             ) VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (provider_id) DO UPDATE
             SET origin = EXCLUDED.origin,
                 nonce = EXCLUDED.nonce,
                 ciphertext = EXCLUDED.ciphertext,
                 updated_by = EXCLUDED.updated_by,
                 updated_at = EXCLUDED.updated_at",
        )
        .bind(provider_id)
        .bind(credential.origin())
        .bind(credential.nonce())
        .bind(credential.ciphertext())
        .bind(context.actor_user_id)
        .bind(now)
        .execute(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let details = BTreeMap::from([
            (
                "actor_user_id".to_owned(),
                context.actor_user_id.to_string().into(),
            ),
            ("request_id".to_owned(), context.request_id.clone().into()),
            ("provider_id".to_owned(), provider_id.to_string().into()),
            ("origin".to_owned(), credential.origin().to_owned().into()),
            ("configured".to_owned(), true.into()),
        ]);
        record_audit(
            &mut self.transaction,
            "provider.credential.update",
            &context,
            now,
            details,
        )
        .await
    }

    async fn apply_disable(
        &mut self,
        context: AuditContext,
        plan: DisablePlan,
    ) -> AssetResult<Asset> {
        if !plan.changed {
            return self.current_asset().await;
        }
        require_one_row(
            sqlx::query(
                "UPDATE assets
                 SET disabled_at = $3, updated_at = $3
                 WHERE id = $1 AND kind = $2 AND disabled_at IS NULL",
            )
            .bind(self.asset_id)
            .bind(self.kind.as_str())
            .bind(plan.disabled_at)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        self.advance_change().await?;
        let asset = self.current_asset().await?;
        record_audit(
            &mut self.transaction,
            "asset.disable",
            &context,
            plan.disabled_at,
            audit_details(&context, &asset, true),
        )
        .await?;
        Ok(asset)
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
        let revision = sqlx::query_scalar::<_, i64>(
            "SELECT revision FROM asset_change_state WHERE singleton = true",
        )
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let revision = domain_u64(revision)?;
        let rows = sqlx::query_as::<_, AssetRow>(
            "SELECT a.id, t.slug AS tenant, a.kind, a.name, a.disabled_at,
                    a.created_at, a.updated_at
             FROM assets a
             JOIN tenants t ON t.id = a.tenant_id
             ORDER BY a.kind, a.id",
        )
        .fetch_all(&mut *transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let mut assets = Vec::with_capacity(rows.len());
        for row in rows {
            let kind =
                AssetKind::from_str(&row.kind).ok_or(AssetApplicationError::StoreUnavailable)?;
            validate_asset_name(kind, &row.name)
                .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let definition = load_definition(&mut transaction, kind, row.id).await?;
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
                disabled: row.disabled_at.is_some(),
                definition,
            });
        }
        transaction
            .commit()
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        Ok(SnapshotData { revision, assets })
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
            AssetChangeNotifier, AssetService, CredentialCipherError, EncryptedProviderCredential,
            NotificationError, ProviderCredentialCipher, ProviderTargetError,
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
        calls: Mutex<u64>,
    }

    impl AssetChangeNotifier for RecordingNotifier {
        fn notify(&self) -> Result<(), NotificationError> {
            let mut calls = self.calls.lock().map_err(|_| NotificationError)?;
            *calls += 1;
            Ok(())
        }
    }

    fn service(store: Arc<PostgresStore>, notifier: Arc<RecordingNotifier>) -> AssetService {
        AssetService::new(
            store,
            notifier,
            Arc::new(AllowTargets),
            Arc::new(TestCipher),
        )
    }

    struct TestCipher;

    impl ProviderCredentialCipher for TestCipher {
        fn seal(
            &self,
            _: &str,
            origin: &str,
            api_key: &str,
        ) -> Result<EncryptedProviderCredential, CredentialCipherError> {
            Ok(EncryptedProviderCredential::new(
                api_key.as_bytes().to_vec(),
                vec![0; 12],
                origin.to_owned(),
            ))
        }

        fn open(
            &self,
            _: &str,
            _: &str,
            credential: &EncryptedProviderCredential,
        ) -> Result<String, CredentialCipherError> {
            Ok(String::from_utf8_lossy(credential.ciphertext()).into_owned())
        }
    }

    fn model_definition(max_context_tokens: u32) -> AssetDefinition {
        AssetDefinition::Model(ModelDefinition {
            capabilities: BTreeSet::from([ModelCapability::TextChat]),
            max_context_tokens,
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

    async fn create(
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
                None,
                "req-create".to_owned(),
            )
            .await
            .expect("create asset");
        assert!(created.changed);
        created.asset
    }

    async fn audit_count(database: &TestDatabase, event_type: &str) -> i64 {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM audit_events WHERE event_type = $1")
            .bind(event_type)
            .fetch_one(&database.store.pool)
            .await
            .expect("audit count")
    }

    async fn revision(database: &TestDatabase) -> i64 {
        sqlx::query_scalar::<_, i64>(
            "SELECT revision FROM asset_change_state WHERE singleton = true",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("revision")
    }

    fn route_definition(
        model_id: Uuid,
        provider_id: Uuid,
        provider_model_id: Uuid,
    ) -> AssetDefinition {
        AssetDefinition::Route(RouteDefinition {
            model_id,
            candidates: vec![RouteCandidate {
                provider_id,
                provider_model_id: Some(provider_model_id),
                weight: 1,
            }],
        })
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQU_TEST_DATABASE_URL"]
    async fn postgres_asset_lifecycle_updates_snapshot_and_audit() {
        let database = TestDatabase::new().await;
        let principal = database.actor().await;
        let notifier = Arc::new(RecordingNotifier::default());
        let service = service(database.store.clone(), notifier.clone());
        let model = create(
            &service,
            &principal,
            AssetKind::Model,
            "chat-default",
            model_definition(32_000),
        )
        .await;
        let (provider_definition_value, provider_model_id) = provider_definition();
        let provider = create(
            &service,
            &principal,
            AssetKind::Provider,
            "primary",
            provider_definition_value,
        )
        .await;
        let route = create(
            &service,
            &principal,
            AssetKind::Route,
            "chat-route",
            route_definition(model.id, provider.id, provider_model_id),
        )
        .await;

        let data = database.store.load_snapshot().await.expect("load snapshot");
        assert_eq!(data.revision, 3);
        let snapshot = AssetSnapshot::build(data).expect("valid snapshot");
        assert_eq!(
            snapshot
                .select_route("chat-default", 0)
                .expect("route")
                .provider_id,
            provider.id
        );
        assert_eq!(audit_count(&database, "asset.create").await, 3);
        let audit_details_text = sqlx::query_scalar::<_, String>(
            "SELECT details::text FROM audit_events
             WHERE event_type = 'asset.create' AND request_id = 'req-create'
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
        assert_eq!(audit_details["changed"], true);
        assert!(audit_details["asset_id"].is_string());
        assert!(audit_details["kind"].is_string());
        assert!(audit_details["name"].is_string());

        let updated_model = service
            .update_asset(
                &principal,
                AssetKind::Model,
                model.id,
                model_definition(64_000),
                None,
                "req-update".to_owned(),
            )
            .await
            .expect("update model");
        assert!(updated_model.changed);
        let AssetDefinition::Model(definition) = &updated_model.asset.definition else {
            panic!("model definition");
        };
        assert_eq!(definition.max_context_tokens, 64_000);
        assert_eq!(audit_count(&database, "asset.update").await, 1);
        assert_eq!(revision(&database).await, 4);

        service
            .disable(
                &principal,
                AssetKind::Provider,
                provider.id,
                "req-disable".to_owned(),
            )
            .await
            .expect("disable provider");
        let disabled_data = database
            .store
            .load_snapshot()
            .await
            .expect("load disabled snapshot");
        assert_eq!(disabled_data.revision, 5);
        let disabled_snapshot =
            AssetSnapshot::build(disabled_data).expect("valid disabled snapshot");
        assert_eq!(
            disabled_snapshot.select_route("chat-default", 0).err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
        assert_eq!(audit_count(&database, "asset.disable").await, 1);

        service
            .update_asset(
                &principal,
                AssetKind::Provider,
                provider.id,
                provider.definition.clone(),
                None,
                "req-reenable".to_owned(),
            )
            .await
            .expect("saving a disabled asset re-enables it");
        let enabled_data = database
            .store
            .load_snapshot()
            .await
            .expect("load re-enabled snapshot");
        assert_eq!(enabled_data.revision, 6);
        let enabled_snapshot = AssetSnapshot::build(enabled_data).expect("valid snapshot");
        assert_eq!(
            enabled_snapshot
                .select_route("chat-default", 0)
                .expect("restored route")
                .provider_id,
            provider.id
        );
        assert_eq!(audit_count(&database, "asset.update").await, 2);
        assert_eq!(*notifier.calls.lock().expect("notifications"), 6);
        assert_eq!(
            route.id,
            enabled_snapshot
                .select_route("chat-default", 0)
                .expect("route")
                .route_id
        );
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQU_TEST_DATABASE_URL"]
    async fn provider_model_removal_ignores_disabled_routes() {
        let database = TestDatabase::new().await;
        let principal = database.actor().await;
        let notifier = Arc::new(RecordingNotifier::default());
        let service = service(database.store.clone(), notifier);
        let model = create(
            &service,
            &principal,
            AssetKind::Model,
            "chat-default",
            model_definition(32_000),
        )
        .await;
        let (provider_definition_value, provider_model_id) = provider_definition();
        let provider = create(
            &service,
            &principal,
            AssetKind::Provider,
            "provider-a",
            provider_definition_value,
        )
        .await;
        let route = create(
            &service,
            &principal,
            AssetKind::Route,
            "chat-route",
            route_definition(model.id, provider.id, provider_model_id),
        )
        .await;
        service
            .disable(
                &principal,
                AssetKind::Route,
                route.id,
                "req-disable-route".to_owned(),
            )
            .await
            .expect("disable route");

        let AssetDefinition::Provider(mut provider_def) = provider.definition.clone() else {
            panic!("provider definition");
        };
        provider_def.models.clear();
        service
            .update_asset(
                &principal,
                AssetKind::Provider,
                provider.id,
                AssetDefinition::Provider(provider_def),
                None,
                "req-empty-provider".to_owned(),
            )
            .await
            .expect("disabled routes do not block catalog changes");

        let data = database.store.load_snapshot().await.expect("load snapshot");
        let snapshot = AssetSnapshot::build(data).expect("valid snapshot");
        assert_eq!(
            snapshot.select_route("chat-default", 0).err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQU_TEST_DATABASE_URL"]
    async fn concurrent_identical_updates_write_one_audit_and_revision() {
        let database = TestDatabase::new().await;
        let principal = database.actor().await;
        let notifier = Arc::new(RecordingNotifier::default());
        let service = service(database.store.clone(), notifier.clone());
        let model = create(
            &service,
            &principal,
            AssetKind::Model,
            "chat-default",
            model_definition(32_000),
        )
        .await;
        assert_eq!(revision(&database).await, 1);

        let barrier = Arc::new(Barrier::new(2));
        let first = {
            let service = service.clone();
            let principal = principal.clone();
            let barrier = barrier.clone();
            async move {
                barrier.wait().await;
                service
                    .update_asset(
                        &principal,
                        AssetKind::Model,
                        model.id,
                        model_definition(64_000),
                        None,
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
                    .update_asset(
                        &principal,
                        AssetKind::Model,
                        model.id,
                        model_definition(64_000),
                        None,
                        "req-second".to_owned(),
                    )
                    .await
            }
        };
        let (first, second) = tokio::join!(first, second);
        let changed = [
            first.expect("first update").changed,
            second.expect("second update").changed,
        ];
        assert_eq!(changed.iter().filter(|changed| **changed).count(), 1);
        assert_eq!(revision(&database).await, 2);
        assert_eq!(audit_count(&database, "asset.update").await, 1);
        assert_eq!(*notifier.calls.lock().expect("notifications"), 2);
        database.cleanup().await;
    }
}
