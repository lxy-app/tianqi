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
        AssetStore, AssetSummary, AssetWriteTransaction, AuditContext, CHANNEL_LABEL_AAD_VERSION,
        EncryptedChannelCredential, StoredChannelCredential,
    },
    domain::{
        asset::{
            Asset, AssetDefinition, AssetError, AssetKind, ChannelDefinition,
            ChannelModelDefinition, DisablePlan, InputModality, ModelDefinition, ProviderBaseUrl,
            ProviderDefinition, ProviderModelDefinition, ProviderReasoning, ReasoningLevel,
            ReasoningLevelKey, RouteCandidate, RouteDefinition, UpdatePlan, validate_asset_name,
        },
        pricing::{Currency, ModelPricing},
        snapshot::{SnapshotAsset, SnapshotData},
    },
};

type AssetResult<T> = Result<T, AssetApplicationError>;

const ASSET_LIST_FROM: &str = r#"
FROM assets a
JOIN tenants t ON t.id = a.tenant_id
LEFT JOIN model_assets model ON model.asset_id = a.id
LEFT JOIN provider_assets provider ON provider.asset_id = a.id
LEFT JOIN channel_assets channel ON channel.asset_id = a.id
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
    display_name: Option<String>,
    max_context_tokens: i64,
    max_request_bytes: i64,
    pricing_currency: String,
    price_input_micros: i64,
    price_output_micros: i64,
    price_cache_creation_input_micros: i64,
    price_cache_read_input_micros: i64,
}

#[derive(FromRow)]
struct ProviderDefinitionRow {
    protocol: String,
    base_url: String,
    display_name: Option<String>,
}

#[derive(FromRow)]
struct ChannelDefinitionRow {
    provider_asset_id: Uuid,
    account_label: Option<String>,
    plan_label: Option<String>,
}

#[derive(FromRow)]
struct ChannelModelRow {
    channel_model_id: Uuid,
    provider_asset_id: Uuid,
    provider_model_id: Uuid,
    upstream_model: String,
    disabled: bool,
    position: i32,
}

#[derive(FromRow)]
struct ChannelCredentialRow {
    id: Uuid,
    channel_asset_id: Uuid,
    label: String,
    origin: String,
    nonce: Vec<u8>,
    ciphertext: Vec<u8>,
    aad_version: i16,
    disabled_at: Option<OffsetDateTime>,
    created_at: OffsetDateTime,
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
    channel_asset_id: Uuid,
    channel_model_id: Option<Uuid>,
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

fn model_pricing_from_columns(
    currency: &str,
    input: i64,
    output: i64,
    cache_creation_input: i64,
    cache_read_input: i64,
) -> AssetResult<ModelPricing> {
    let pricing = ModelPricing {
        currency: Currency::from_str(currency).ok_or(AssetApplicationError::StoreUnavailable)?,
        input,
        output,
        cache_creation_input,
        cache_read_input,
    };
    pricing
        .validate()
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    Ok(pricing)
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
                "SELECT display_name, max_context_tokens, max_request_bytes,
                        pricing_currency, price_input_micros, price_output_micros,
                        price_cache_creation_input_micros, price_cache_read_input_micros
                 FROM model_assets
                 WHERE asset_id = $1",
            )
            .bind(asset_id)
            .fetch_one(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            Ok(AssetDefinition::Model(ModelDefinition {
                display_name: row.display_name,
                max_context_tokens: u32::try_from(row.max_context_tokens)
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?,
                max_request_bytes: u32::try_from(row.max_request_bytes)
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?,
                pricing: model_pricing_from_columns(
                    &row.pricing_currency,
                    row.price_input_micros,
                    row.price_output_micros,
                    row.price_cache_creation_input_micros,
                    row.price_cache_read_input_micros,
                )?,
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
                display_name: row.display_name,
                protocol,
                base_url,
                models,
            }))
        }
        AssetKind::Channel => {
            let row = sqlx::query_as::<_, ChannelDefinitionRow>(
                "SELECT provider_asset_id, account_label, plan_label
                 FROM channel_assets
                 WHERE asset_id = $1",
            )
            .bind(asset_id)
            .fetch_one(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let provider_asset_id = row.provider_asset_id;
            let rows = sqlx::query_as::<_, ChannelModelRow>(
                "SELECT channel_model_id, provider_asset_id, provider_model_id,
                        upstream_model, disabled, position
                 FROM channel_models
                 WHERE channel_asset_id = $1
                 ORDER BY position",
            )
            .bind(asset_id)
            .fetch_all(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            let mut models = Vec::with_capacity(rows.len());
            for (index, row) in rows.into_iter().enumerate() {
                let position = usize::try_from(row.position)
                    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
                if position != index || row.provider_asset_id != provider_asset_id {
                    return unavailable();
                }
                models.push(ChannelModelDefinition {
                    channel_model_id: row.channel_model_id,
                    provider_model_id: row.provider_model_id,
                    upstream_model: row.upstream_model,
                    disabled: row.disabled,
                    position: u32::try_from(index)
                        .map_err(|_| AssetApplicationError::StoreUnavailable)?,
                });
            }
            Ok(AssetDefinition::Channel(ChannelDefinition {
                provider_id: provider_asset_id,
                account_label: row.account_label,
                plan_label: row.plan_label,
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
                "SELECT channel_asset_id, channel_model_id, position, weight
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
                    channel_id: row.channel_asset_id,
                    channel_model_id: row.channel_model_id,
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
                        asset_id, display_name, max_context_tokens, max_request_bytes,
                        pricing_currency, price_input_micros, price_output_micros,
                        price_cache_creation_input_micros, price_cache_read_input_micros
                     ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
                )
                .bind(asset_id)
                .bind(&model.display_name)
                .bind(i64::from(model.max_context_tokens))
                .bind(i64::from(model.max_request_bytes))
                .bind(model.pricing.currency.as_str())
                .bind(model.pricing.input)
                .bind(model.pricing.output)
                .bind(model.pricing.cache_creation_input)
                .bind(model.pricing.cache_read_input)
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
        AssetDefinition::Channel(channel) => {
            require_one_row(
                sqlx::query(
                    "INSERT INTO channel_assets (
                        asset_id, provider_asset_id, account_label, plan_label
                     ) VALUES ($1, $2, $3, $4)",
                )
                .bind(asset_id)
                .bind(channel.provider_id)
                .bind(&channel.account_label)
                .bind(&channel.plan_label)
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
            insert_channel_models(transaction, asset_id, channel).await?;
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

async fn insert_channel_models(
    transaction: &mut PgTransaction,
    asset_id: Uuid,
    channel: &ChannelDefinition,
) -> AssetResult<()> {
    for (index, model) in channel.models.iter().enumerate() {
        let position = i32::try_from(index).map_err(|_| AssetApplicationError::StoreUnavailable)?;
        upsert_channel_model(transaction, asset_id, channel.provider_id, model, position).await?;
    }
    Ok(())
}

async fn upsert_channel_model(
    transaction: &mut PgTransaction,
    asset_id: Uuid,
    provider_id: Uuid,
    model: &ChannelModelDefinition,
    position: i32,
) -> AssetResult<()> {
    let rows_affected = sqlx::query(
        "INSERT INTO channel_models (
            channel_model_id, channel_asset_id, provider_asset_id,
            provider_model_id, upstream_model, disabled, position
         ) VALUES ($1, $2, $3, $4, $5, $6, $7)
         ON CONFLICT (channel_model_id) DO UPDATE
         SET provider_asset_id = EXCLUDED.provider_asset_id,
             provider_model_id = EXCLUDED.provider_model_id,
             upstream_model = EXCLUDED.upstream_model,
             disabled = EXCLUDED.disabled,
             position = EXCLUDED.position
         WHERE channel_models.channel_asset_id = EXCLUDED.channel_asset_id",
    )
    .bind(model.channel_model_id)
    .bind(asset_id)
    .bind(provider_id)
    .bind(model.provider_model_id)
    .bind(&model.upstream_model)
    .bind(model.disabled)
    .bind(position)
    .execute(&mut **transaction)
    .await
    .map_err(|error| {
        if is_unique_violation(&error) || is_foreign_key_violation(&error) {
            AssetApplicationError::Conflict
        } else {
            AssetApplicationError::StoreUnavailable
        }
    })?
    .rows_affected();
    require_one_row(rows_affected)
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
                    asset_id, channel_asset_id, channel_model_id, position, weight
                 ) VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(asset_id)
            .bind(candidate.channel_id)
            .bind(candidate.channel_model_id)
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
                     SET display_name = $2, max_context_tokens = $3, max_request_bytes = $4,
                         pricing_currency = $5, price_input_micros = $6,
                         price_output_micros = $7,
                         price_cache_creation_input_micros = $8,
                         price_cache_read_input_micros = $9
                     WHERE asset_id = $1",
                )
                .bind(asset_id)
                .bind(&model.display_name)
                .bind(i64::from(model.max_context_tokens))
                .bind(i64::from(model.max_request_bytes))
                .bind(model.pricing.currency.as_str())
                .bind(model.pricing.input)
                .bind(model.pricing.output)
                .bind(model.pricing.cache_creation_input)
                .bind(model.pricing.cache_read_input)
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
        AssetDefinition::Channel(channel) => {
            require_one_row(
                sqlx::query(
                    "UPDATE channel_assets
                     SET provider_asset_id = $2, account_label = $3, plan_label = $4
                     WHERE asset_id = $1",
                )
                .bind(asset_id)
                .bind(channel.provider_id)
                .bind(&channel.account_label)
                .bind(&channel.plan_label)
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
            sqlx::query(
                "UPDATE channel_models
                 SET position = position + 100000,
                     upstream_model = '__tianqi_tmp__' || channel_model_id::text
                 WHERE channel_asset_id = $1",
            )
            .bind(asset_id)
            .execute(&mut **transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
            for (index, model) in channel.models.iter().enumerate() {
                let position =
                    i32::try_from(index).map_err(|_| AssetApplicationError::StoreUnavailable)?;
                upsert_channel_model(transaction, asset_id, channel.provider_id, model, position)
                    .await?;
            }
            if channel.models.is_empty() {
                sqlx::query("DELETE FROM channel_models WHERE channel_asset_id = $1")
                    .bind(asset_id)
                    .execute(&mut **transaction)
                    .await
                    .map_err(|error| {
                        if is_foreign_key_violation(&error) {
                            AssetApplicationError::Conflict
                        } else {
                            AssetApplicationError::StoreUnavailable
                        }
                    })?;
            } else {
                let keep = channel
                    .models
                    .iter()
                    .map(|model| model.channel_model_id)
                    .collect::<Vec<_>>();
                sqlx::query(
                    "DELETE FROM channel_models
                     WHERE channel_asset_id = $1
                       AND NOT (channel_model_id = ANY($2))",
                )
                .bind(asset_id)
                .bind(keep)
                .execute(&mut **transaction)
                .await
                .map_err(|error| {
                    if is_foreign_key_violation(&error) {
                        AssetApplicationError::Conflict
                    } else {
                        AssetApplicationError::StoreUnavailable
                    }
                })?;
            }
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

fn pricing_value(pricing: ModelPricing) -> Value {
    serde_json::json!({
        "currency": pricing.currency.as_str(),
        "input_micros_per_million_tokens": pricing.input,
        "output_micros_per_million_tokens": pricing.output,
        "cache_creation_input_micros_per_million_tokens": pricing.cache_creation_input,
        "cache_read_input_micros_per_million_tokens": pricing.cache_read_input,
    })
}

fn audit_details(context: &AuditContext, asset: &Asset, changed: bool) -> BTreeMap<String, Value> {
    let mut details = BTreeMap::from([
        (
            "actor_user_id".to_owned(),
            context.actor_user_id.to_string().into(),
        ),
        ("request_id".to_owned(), context.request_id.clone().into()),
        ("asset_id".to_owned(), asset.id.to_string().into()),
        ("kind".to_owned(), asset.kind.as_str().to_owned().into()),
        ("name".to_owned(), asset.name.clone().into()),
        ("changed".to_owned(), changed.into()),
    ]);
    if let AssetDefinition::Model(model) = &asset.definition {
        details.insert("pricing".to_owned(), pricing_value(model.pricing));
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

async fn load_channel_credential(
    transaction: &mut PgTransaction,
    channel_id: Uuid,
    credential_id: Uuid,
) -> AssetResult<Option<StoredChannelCredential>> {
    let row = sqlx::query_as::<_, ChannelCredentialRow>(
        "SELECT id, channel_asset_id, label, origin, nonce, ciphertext,
                aad_version, disabled_at, created_at, updated_at
         FROM channel_credentials
         WHERE channel_asset_id = $1 AND id = $2",
    )
    .bind(channel_id)
    .bind(credential_id)
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| AssetApplicationError::StoreUnavailable)?;
    row.map(stored_channel_credential).transpose()
}

#[allow(clippy::too_many_arguments)]
async fn record_credential_audit(
    transaction: &mut PgTransaction,
    event_type: &'static str,
    context: &AuditContext,
    occurred_at: OffsetDateTime,
    channel_id: Uuid,
    credential_id: Uuid,
    label: &str,
    origin: &str,
    action: &str,
) -> AssetResult<()> {
    let details = BTreeMap::from([
        (
            "actor_user_id".to_owned(),
            context.actor_user_id.to_string().into(),
        ),
        ("request_id".to_owned(), context.request_id.clone().into()),
        ("channel_id".to_owned(), channel_id.to_string().into()),
        ("credential_id".to_owned(), credential_id.to_string().into()),
        ("label".to_owned(), label.to_owned().into()),
        ("origin".to_owned(), origin.to_owned().into()),
        ("action".to_owned(), action.to_owned().into()),
    ]);
    record_audit(transaction, event_type, context, occurred_at, details).await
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
        self.asset_now(self.kind, self.asset_id).await
    }

    async fn asset_now(&mut self, kind: AssetKind, asset_id: Uuid) -> AssetResult<Asset> {
        fetch_asset(&mut self.transaction, kind, asset_id, false)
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
            "SELECT a.id, a.kind, a.name,
                    COALESCE(provider.display_name, channel.account_label, model.display_name)
                        AS display_name,
                    a.disabled_at,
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

    async fn channel_credentials(
        &self,
        channel_id: Uuid,
    ) -> AssetResult<Vec<StoredChannelCredential>> {
        let rows = sqlx::query_as::<_, ChannelCredentialRow>(
            "SELECT id, channel_asset_id, label, origin, nonce, ciphertext,
                    aad_version, disabled_at, created_at, updated_at
             FROM channel_credentials
             WHERE channel_asset_id = $1
             ORDER BY created_at, id",
        )
        .bind(channel_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        rows.into_iter().map(stored_channel_credential).collect()
    }

    async fn channel_credential(
        &self,
        channel_id: Uuid,
        credential_id: Uuid,
    ) -> AssetResult<Option<StoredChannelCredential>> {
        let row = sqlx::query_as::<_, ChannelCredentialRow>(
            "SELECT id, channel_asset_id, label, origin, nonce, ciphertext,
                    aad_version, disabled_at, created_at, updated_at
             FROM channel_credentials
             WHERE channel_asset_id = $1 AND id = $2",
        )
        .bind(channel_id)
        .bind(credential_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        row.map(stored_channel_credential).transpose()
    }
}

fn stored_channel_credential(row: ChannelCredentialRow) -> AssetResult<StoredChannelCredential> {
    Ok(StoredChannelCredential {
        id: row.id,
        channel_id: row.channel_asset_id,
        label: row.label,
        disabled_at: row.disabled_at,
        aad_version: u16::try_from(row.aad_version)
            .map_err(|_| AssetApplicationError::StoreUnavailable)?,
        credential: EncryptedChannelCredential::new(row.ciphertext, row.nonce, row.origin),
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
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
        asset_id: Uuid,
        context: AuditContext,
        plan: UpdatePlan,
    ) -> AssetResult<Asset> {
        let kind = plan.definition.kind();
        if !plan.changed {
            return self.asset_now(kind, asset_id).await;
        }
        let now = OffsetDateTime::now_utc();
        let previous_name = match &plan.name {
            Some(_) => Some(
                sqlx::query_scalar::<_, String>(
                    "SELECT name FROM assets WHERE id = $1 AND kind = $2",
                )
                .bind(asset_id)
                .bind(kind.as_str())
                .fetch_one(&mut *self.transaction)
                .await
                .map_err(|_| AssetApplicationError::StoreUnavailable)?,
            ),
            None => None,
        };
        let previous_pricing = if kind == AssetKind::Model {
            sqlx::query_as::<_, (String, i64, i64, i64, i64)>(
                "SELECT pricing_currency, price_input_micros, price_output_micros,
                        price_cache_creation_input_micros, price_cache_read_input_micros
                 FROM model_assets
                 WHERE asset_id = $1",
            )
            .bind(asset_id)
            .fetch_optional(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .map(
                |(currency, input, output, cache_creation_input, cache_read_input)| {
                    model_pricing_from_columns(
                        &currency,
                        input,
                        output,
                        cache_creation_input,
                        cache_read_input,
                    )
                    .map(pricing_value)
                },
            )
            .transpose()?
        } else {
            None
        };
        require_one_row(
            sqlx::query(
                "UPDATE assets
                 SET name = COALESCE($3, name), disabled_at = NULL, updated_at = $4
                 WHERE id = $1 AND kind = $2",
            )
            .bind(asset_id)
            .bind(kind.as_str())
            .bind(plan.name.as_deref())
            .bind(now)
            .execute(&mut *self.transaction)
            .await
            .map_err(|error| {
                if is_constraint_violation(&error, "assets_tenant_kind_name_key") {
                    AssetApplicationError::NameConflict
                } else {
                    AssetApplicationError::StoreUnavailable
                }
            })?
            .rows_affected(),
        )?;
        update_definition(&mut self.transaction, asset_id, &plan.definition).await?;
        self.advance_change().await?;
        let asset = self.asset_now(kind, asset_id).await?;
        let mut details = audit_details(&context, &asset, true);
        if let Some(previous_name) = previous_name {
            details.insert("previous_name".to_owned(), previous_name.into());
        }
        if let Some(previous_pricing) = previous_pricing {
            details.insert("previous_pricing".to_owned(), previous_pricing);
        }
        record_audit(
            &mut self.transaction,
            "asset.update",
            &context,
            now,
            details,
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
            "SELECT DISTINCT provider_model_id
             FROM channel_models
             WHERE provider_asset_id = $1",
        )
        .bind(provider_id)
        .fetch_all(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)
    }

    async fn channel_models_in_use(&mut self, channel_id: Uuid) -> AssetResult<Vec<Uuid>> {
        sqlx::query_scalar::<_, Uuid>(
            "SELECT DISTINCT candidate.channel_model_id
             FROM route_candidates candidate
             JOIN assets route
               ON route.id = candidate.asset_id
              AND route.kind = 'route'
              AND route.disabled_at IS NULL
             WHERE candidate.channel_asset_id = $1
               AND candidate.channel_model_id IS NOT NULL",
        )
        .bind(channel_id)
        .fetch_all(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)
    }

    async fn channel_has_enabled_credentials(&mut self, channel_id: Uuid) -> AssetResult<bool> {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1 FROM channel_credentials
                WHERE channel_asset_id = $1 AND disabled_at IS NULL
             )",
        )
        .bind(channel_id)
        .fetch_one(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)
    }

    async fn provider_has_enabled_credentials(&mut self, provider_id: Uuid) -> AssetResult<bool> {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1
                FROM channel_credentials credential
                JOIN channel_assets channel
                  ON channel.asset_id = credential.channel_asset_id
                WHERE channel.provider_asset_id = $1
                  AND credential.disabled_at IS NULL
             )",
        )
        .bind(provider_id)
        .fetch_one(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)
    }

    async fn channel_credential(
        &mut self,
        channel_id: Uuid,
        credential_id: Uuid,
    ) -> AssetResult<Option<StoredChannelCredential>> {
        load_channel_credential(&mut self.transaction, channel_id, credential_id).await
    }

    async fn insert_channel_credential(
        &mut self,
        context: AuditContext,
        channel_id: Uuid,
        label: String,
        credential: EncryptedChannelCredential,
    ) -> AssetResult<StoredChannelCredential> {
        if self.kind != AssetKind::Channel || channel_id != self.asset_id {
            return unavailable();
        }
        let now = OffsetDateTime::now_utc();
        let aad_version = i16::try_from(CHANNEL_LABEL_AAD_VERSION)
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        let credential_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO channel_credentials (
                channel_asset_id, label, origin, nonce, ciphertext, aad_version,
                updated_by, updated_at
             ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             RETURNING id",
        )
        .bind(channel_id)
        .bind(&label)
        .bind(credential.origin())
        .bind(credential.nonce())
        .bind(credential.ciphertext())
        .bind(aad_version)
        .bind(context.actor_user_id)
        .bind(now)
        .fetch_one(&mut *self.transaction)
        .await
        .map_err(|error| {
            if is_unique_violation(&error) {
                AssetApplicationError::CredentialLabelConflict
            } else {
                AssetApplicationError::StoreUnavailable
            }
        })?;
        self.advance_change().await?;
        record_credential_audit(
            &mut self.transaction,
            "channel.credential.create",
            &context,
            now,
            channel_id,
            credential_id,
            &label,
            credential.origin(),
            "create",
        )
        .await?;
        load_channel_credential(&mut self.transaction, channel_id, credential_id)
            .await?
            .ok_or(AssetApplicationError::StoreUnavailable)
    }

    async fn rotate_channel_credential(
        &mut self,
        context: AuditContext,
        channel_id: Uuid,
        credential_id: Uuid,
        label: String,
        credential: EncryptedChannelCredential,
    ) -> AssetResult<StoredChannelCredential> {
        if self.kind != AssetKind::Channel || channel_id != self.asset_id {
            return unavailable();
        }
        let now = OffsetDateTime::now_utc();
        let aad_version = i16::try_from(CHANNEL_LABEL_AAD_VERSION)
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        require_one_row(
            sqlx::query(
                "UPDATE channel_credentials
                 SET origin = $3, nonce = $4, ciphertext = $5,
                     aad_version = $6, updated_by = $7, updated_at = $8
                 WHERE channel_asset_id = $1 AND id = $2",
            )
            .bind(channel_id)
            .bind(credential_id)
            .bind(credential.origin())
            .bind(credential.nonce())
            .bind(credential.ciphertext())
            .bind(aad_version)
            .bind(context.actor_user_id)
            .bind(now)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        self.advance_change().await?;
        record_credential_audit(
            &mut self.transaction,
            "channel.credential.rotate",
            &context,
            now,
            channel_id,
            credential_id,
            &label,
            credential.origin(),
            "rotate",
        )
        .await?;
        load_channel_credential(&mut self.transaction, channel_id, credential_id)
            .await?
            .ok_or(AssetApplicationError::StoreUnavailable)
    }

    async fn disable_channel_credential(
        &mut self,
        context: AuditContext,
        channel_id: Uuid,
        credential_id: Uuid,
    ) -> AssetResult<StoredChannelCredential> {
        if self.kind != AssetKind::Channel || channel_id != self.asset_id {
            return unavailable();
        }
        let now = OffsetDateTime::now_utc();
        require_one_row(
            sqlx::query(
                "UPDATE channel_credentials
                 SET disabled_at = $3, updated_by = $4, updated_at = $3
                 WHERE channel_asset_id = $1 AND id = $2
                   AND disabled_at IS NULL",
            )
            .bind(channel_id)
            .bind(credential_id)
            .bind(now)
            .bind(context.actor_user_id)
            .execute(&mut *self.transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?
            .rows_affected(),
        )?;
        self.advance_change().await?;
        let stored = load_channel_credential(&mut self.transaction, channel_id, credential_id)
            .await?
            .ok_or(AssetApplicationError::StoreUnavailable)?;
        record_credential_audit(
            &mut self.transaction,
            "channel.credential.disable",
            &context,
            now,
            channel_id,
            credential_id,
            &stored.label,
            stored.credential.origin(),
            "disable",
        )
        .await?;
        Ok(stored)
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
        let mcp = super::mcp::load_mcp_snapshot(&mut transaction).await?;
        transaction
            .commit()
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
        Ok(SnapshotData {
            revision,
            assets,
            mcp,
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
            AssetChangeNotifier, AssetService, ChannelCredentialCipher, ChannelTargetError,
            ChannelTargetValidator, CredentialCipherError, EncryptedChannelCredential,
            NotificationError,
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
            let url = std::env::var("TIANQI_TEST_DATABASE_URL").expect(
                "TIANQI_TEST_DATABASE_URL must point to an isolated PostgreSQL 18 database",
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
    impl ChannelTargetValidator for AllowTargets {
        async fn validate(&self, _: &ProviderBaseUrl) -> Result<(), ChannelTargetError> {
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

    impl ChannelCredentialCipher for TestCipher {
        fn seal(
            &self,
            _: &str,
            _: &str,
            origin: &str,
            api_key: &str,
        ) -> Result<EncryptedChannelCredential, CredentialCipherError> {
            let mut ciphertext = b"tianqi-test-key:".to_vec();
            ciphertext.extend_from_slice(api_key.as_bytes());
            Ok(EncryptedChannelCredential::new(
                ciphertext,
                vec![0; 12],
                origin.to_owned(),
            ))
        }

        fn open(
            &self,
            _: &str,
            _: Option<&str>,
            _: &str,
            credential: &EncryptedChannelCredential,
        ) -> Result<String, CredentialCipherError> {
            Ok(String::from_utf8_lossy(
                credential
                    .ciphertext()
                    .strip_prefix(b"tianqi-test-key:")
                    .unwrap_or_default(),
            )
            .into_owned())
        }
    }

    fn model_definition(max_context_tokens: u32) -> AssetDefinition {
        AssetDefinition::Model(ModelDefinition {
            display_name: None,
            max_context_tokens,
            max_request_bytes: 1024 * 1024,
            pricing: model_pricing(),
        })
    }

    fn model_pricing() -> ModelPricing {
        ModelPricing {
            currency: Currency::Cny,
            input: 1_000_000,
            output: 1_000_000,
            cache_creation_input: 0,
            cache_read_input: 0,
        }
    }

    fn provider_definition() -> (AssetDefinition, Uuid) {
        let provider_model_id = Uuid::new_v4();
        (
            AssetDefinition::Provider(ProviderDefinition {
                display_name: Some("Primary Provider".to_owned()),
                protocol: crate::domain::asset::ProviderProtocol::AnthropicMessages,
                base_url: ProviderBaseUrl::parse("https://provider.example.com")
                    .expect("valid URL"),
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

    fn channel_definition(provider_id: Uuid, provider_model_id: Uuid) -> AssetDefinition {
        AssetDefinition::Channel(ChannelDefinition {
            provider_id,
            account_label: Some("default".to_owned()),
            plan_label: None,
            models: vec![ChannelModelDefinition {
                channel_model_id: Uuid::nil(),
                provider_model_id,
                upstream_model: "upstream-chat".to_owned(),
                disabled: false,
                position: 0,
            }],
        })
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
        channel_id: Uuid,
        channel_model_id: Uuid,
    ) -> AssetDefinition {
        AssetDefinition::Route(RouteDefinition {
            model_id,
            candidates: vec![RouteCandidate {
                channel_id,
                channel_model_id: Some(channel_model_id),
                weight: 1,
            }],
        })
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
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
        let channel = create(
            &service,
            &principal,
            AssetKind::Channel,
            "primary-channel",
            channel_definition(provider.id, provider_model_id),
        )
        .await;
        let channel_model_id = match &channel.definition {
            AssetDefinition::Channel(definition) => definition.models[0].channel_model_id,
            _ => panic!("channel definition"),
        };
        let route = create(
            &service,
            &principal,
            AssetKind::Route,
            "chat-route",
            route_definition(model.id, channel.id, channel_model_id),
        )
        .await;

        let data = database.store.load_snapshot().await.expect("load snapshot");
        assert_eq!(data.revision, 4);
        let snapshot = AssetSnapshot::build(data).expect("valid snapshot");
        let selection = snapshot.select_route("chat-default", 0).expect("route");
        assert_eq!(selection.provider_id, provider.id);
        assert_eq!(selection.channel_id, channel.id);
        assert_eq!(selection.channel_model_id, channel_model_id);
        assert_eq!(selection.upstream_model, "upstream-chat");
        assert_eq!(audit_count(&database, "asset.create").await, 4);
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
                None,
                model_definition(64_000),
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
        assert_eq!(revision(&database).await, 5);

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
        assert_eq!(disabled_data.revision, 6);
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
                None,
                provider.definition.clone(),
                "req-reenable".to_owned(),
            )
            .await
            .expect("saving a disabled asset re-enables it");
        let enabled_data = database
            .store
            .load_snapshot()
            .await
            .expect("load re-enabled snapshot");
        assert_eq!(enabled_data.revision, 7);
        let enabled_snapshot = AssetSnapshot::build(enabled_data).expect("valid snapshot");
        assert_eq!(
            enabled_snapshot
                .select_route("chat-default", 0)
                .expect("restored route")
                .provider_id,
            provider.id
        );
        assert_eq!(audit_count(&database, "asset.update").await, 2);
        assert_eq!(*notifier.calls.lock().expect("notifications"), 7);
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
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn channel_model_removal_ignores_disabled_routes() {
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
        let channel = create(
            &service,
            &principal,
            AssetKind::Channel,
            "provider-a-channel",
            channel_definition(provider.id, provider_model_id),
        )
        .await;
        let channel_model_id = match &channel.definition {
            AssetDefinition::Channel(definition) => definition.models[0].channel_model_id,
            _ => panic!("channel definition"),
        };
        let route = create(
            &service,
            &principal,
            AssetKind::Route,
            "chat-route",
            route_definition(model.id, channel.id, channel_model_id),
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

        let AssetDefinition::Channel(mut channel_def) = channel.definition.clone() else {
            panic!("channel definition");
        };
        channel_def.models.clear();
        service
            .update_asset(
                &principal,
                AssetKind::Channel,
                channel.id,
                None,
                AssetDefinition::Channel(channel_def),
                "req-empty-channel".to_owned(),
            )
            .await
            .expect("disabled routes do not block channel catalog changes");

        let data = database.store.load_snapshot().await.expect("load snapshot");
        let snapshot = AssetSnapshot::build(data).expect("valid snapshot");
        assert_eq!(
            snapshot.select_route("chat-default", 0).err(),
            Some(SnapshotResolveError::RouteUnavailable)
        );
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn model_rename_is_unique_audited_and_visible_in_the_snapshot() {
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
        let other = create(
            &service,
            &principal,
            AssetKind::Model,
            "chat-other",
            model_definition(32_000),
        )
        .await;

        let conflict = service
            .update_asset(
                &principal,
                AssetKind::Model,
                model.id,
                Some("chat-other".to_owned()),
                model_definition(32_000),
                "req-conflict".to_owned(),
            )
            .await
            .expect_err("duplicate model name");
        assert_eq!(conflict, AssetApplicationError::NameConflict);
        assert_eq!(revision(&database).await, 2);
        assert_eq!(audit_count(&database, "asset.update").await, 0);

        let renamed_definition = AssetDefinition::Model(ModelDefinition {
            display_name: Some("默认对话".to_owned()),
            max_context_tokens: 32_000,
            max_request_bytes: 1024 * 1024,
            pricing: model_pricing(),
        });
        let renamed = service
            .update_asset(
                &principal,
                AssetKind::Model,
                model.id,
                Some("chat-renamed".to_owned()),
                renamed_definition,
                "req-rename".to_owned(),
            )
            .await
            .expect("rename model");
        assert!(renamed.changed);
        assert_eq!(renamed.asset.name, "chat-renamed");
        let AssetDefinition::Model(definition) = &renamed.asset.definition else {
            panic!("model definition");
        };
        assert_eq!(definition.display_name.as_deref(), Some("默认对话"));

        let details_text = sqlx::query_scalar::<_, String>(
            "SELECT details::text FROM audit_events
             WHERE event_type = 'asset.update' AND request_id = 'req-rename'",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("read rename audit");
        let details: Value = serde_json::from_str(&details_text).expect("structured audit JSON");
        assert_eq!(details["name"], "chat-renamed");
        assert_eq!(details["previous_name"], "chat-default");

        let data = database.store.load_snapshot().await.expect("load snapshot");
        assert_eq!(data.revision, 3);
        let names = data
            .assets
            .iter()
            .map(|asset| asset.name.as_str())
            .collect::<Vec<_>>();
        assert!(names.contains(&"chat-renamed"));
        assert!(!names.contains(&"chat-default"));

        let invalid = service
            .update_asset(
                &principal,
                AssetKind::Model,
                other.id,
                Some("Chat Invalid".to_owned()),
                model_definition(32_000),
                "req-invalid".to_owned(),
            )
            .await
            .expect_err("invalid model name");
        assert!(matches!(
            invalid,
            AssetApplicationError::InvalidDefinition(AssetError::InvalidModelName)
        ));

        let provider = create(
            &service,
            &principal,
            AssetKind::Provider,
            "primary",
            provider_definition().0,
        )
        .await;
        let provider_rename = service
            .update_asset(
                &principal,
                AssetKind::Provider,
                provider.id,
                Some("other".to_owned()),
                provider.definition.clone(),
                "req-provider-rename".to_owned(),
            )
            .await
            .expect_err("only models can be renamed");
        assert!(matches!(
            provider_rename,
            AssetApplicationError::InvalidDefinition(AssetError::RenameNotSupported {
                kind: AssetKind::Provider
            })
        ));
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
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
                        None,
                        model_definition(64_000),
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
                        None,
                        model_definition(64_000),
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

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn channel_provider_switch_checks_origin_and_rebinds_retained_route_model() {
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
        let (first_definition, first_provider_model_id) = provider_definition();
        let first_provider = create(
            &service,
            &principal,
            AssetKind::Provider,
            "provider-a",
            first_definition,
        )
        .await;
        let (mut second_definition, second_provider_model_id) = provider_definition();
        let AssetDefinition::Provider(second_provider_definition) = &mut second_definition else {
            panic!("provider definition");
        };
        second_provider_definition.protocol =
            crate::domain::asset::ProviderProtocol::OpenAiCompatible;
        second_provider_definition.base_url =
            ProviderBaseUrl::parse("https://secondary.example.com").expect("valid URL");
        let second_provider = create(
            &service,
            &principal,
            AssetKind::Provider,
            "provider-b",
            second_definition,
        )
        .await;
        let channel = create(
            &service,
            &principal,
            AssetKind::Channel,
            "shared-channel",
            channel_definition(first_provider.id, first_provider_model_id),
        )
        .await;
        let AssetDefinition::Channel(channel_definition) = &channel.definition else {
            panic!("channel definition");
        };
        let channel_model_id = channel_definition.models[0].channel_model_id;
        create(
            &service,
            &principal,
            AssetKind::Route,
            "chat-route",
            route_definition(model.id, channel.id, channel_model_id),
        )
        .await;

        let AssetDefinition::Channel(mut changed) = channel.definition.clone() else {
            panic!("channel definition");
        };
        changed.provider_id = second_provider.id;
        changed.models[0].provider_model_id = second_provider_model_id;
        let credential = service
            .create_channel_credential(
                &principal,
                channel.id,
                "switch-key".to_owned(),
                "sk-switch-origin".to_owned(),
                "req-switch-credential".to_owned(),
            )
            .await
            .expect("create origin-bound credential");
        assert_eq!(
            service
                .update_asset(
                    &principal,
                    AssetKind::Channel,
                    channel.id,
                    None,
                    AssetDefinition::Channel(changed.clone()),
                    "req-switch-origin-blocked".to_owned()
                )
                .await
                .err(),
            Some(AssetApplicationError::CredentialRequiredForOriginChange)
        );
        service
            .disable_channel_credential(
                &principal,
                channel.id,
                credential.credential.id,
                "req-switch-credential-disable".to_owned(),
            )
            .await
            .expect("allow the provider switch only after disabling the old-origin credential");
        let updated = service
            .update_asset(
                &principal,
                AssetKind::Channel,
                channel.id,
                None,
                AssetDefinition::Channel(changed),
                "req-switch-provider".to_owned(),
            )
            .await
            .expect("switch provider while retaining the channel model identity");
        let AssetDefinition::Channel(updated_definition) = &updated.asset.definition else {
            panic!("channel definition");
        };
        assert_eq!(updated_definition.provider_id, second_provider.id);
        assert_eq!(
            updated_definition.models[0].channel_model_id,
            channel_model_id
        );
        assert_eq!(
            updated_definition.models[0].provider_model_id,
            second_provider_model_id
        );

        let stored = sqlx::query_as::<_, (Uuid, Uuid)>(
            "SELECT provider_asset_id, provider_model_id
             FROM channel_models WHERE channel_model_id = $1",
        )
        .bind(channel_model_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("load rebound channel model");
        assert_eq!(stored, (second_provider.id, second_provider_model_id));
        let routed_channel_model = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT channel_model_id FROM route_candidates
             WHERE channel_asset_id = $1",
        )
        .bind(channel.id)
        .fetch_one(&database.store.pool)
        .await
        .expect("load retained route binding");
        assert_eq!(routed_channel_model, Some(channel_model_id));

        let snapshot =
            AssetSnapshot::build(database.store.load_snapshot().await.expect("load snapshot"))
                .expect("valid snapshot after provider switch");
        let selection = snapshot.select_route("chat-default", 0).expect("route");
        assert_eq!(selection.provider_id, second_provider.id);
        assert_eq!(selection.channel_id, channel.id);
        assert_eq!(selection.channel_model_id, channel_model_id);
        assert_eq!(
            selection.protocol,
            crate::domain::asset::ProviderProtocol::OpenAiCompatible
        );
        assert_eq!(
            selection.base_url.as_str(),
            "https://secondary.example.com/"
        );
        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn channel_credentials_are_rotated_and_provider_origin_bound_across_channels() {
        let database = TestDatabase::new().await;
        let principal = database.actor().await;
        let notifier = Arc::new(RecordingNotifier::default());
        let service = service(database.store.clone(), notifier);
        let (provider_definition_value, provider_model_id) = provider_definition();
        let provider = create(
            &service,
            &principal,
            AssetKind::Provider,
            "primary",
            provider_definition_value,
        )
        .await;
        let channel = create(
            &service,
            &principal,
            AssetKind::Channel,
            "primary-channel",
            channel_definition(provider.id, provider_model_id),
        )
        .await;
        let secondary_channel = create(
            &service,
            &principal,
            AssetKind::Channel,
            "secondary-channel",
            channel_definition(provider.id, provider_model_id),
        )
        .await;

        let created = service
            .create_channel_credential(
                &principal,
                channel.id,
                "seat-01".to_owned(),
                "sk-test-123".to_owned(),
                "req-credential-create".to_owned(),
            )
            .await
            .expect("create credential");
        assert!(created.changed);
        assert!(created.credential.disabled_at.is_none());
        assert_eq!(created.credential.origin, "https://provider.example.com");
        let credential_id = created.credential.id;
        let secondary = service
            .create_channel_credential(
                &principal,
                secondary_channel.id,
                "seat-01".to_owned(),
                "sk-secondary-789".to_owned(),
                "req-secondary-credential-create".to_owned(),
            )
            .await
            .expect("create credential on a sibling channel");
        let secondary_credential_id = secondary.credential.id;

        let duplicate = service
            .create_channel_credential(
                &principal,
                channel.id,
                "seat-01".to_owned(),
                "sk-test-123".to_owned(),
                "req-credential-duplicate".to_owned(),
            )
            .await;
        assert_eq!(
            duplicate.err(),
            Some(AssetApplicationError::CredentialLabelConflict)
        );

        let rotated = service
            .rotate_channel_credential(
                &principal,
                channel.id,
                credential_id,
                "sk-rotated-456".to_owned(),
                "req-credential-rotate".to_owned(),
            )
            .await
            .expect("rotate credential");
        assert!(rotated.changed);
        assert_eq!(rotated.credential.label, "seat-01");
        let stored = database
            .store
            .channel_credentials(channel.id)
            .await
            .expect("load credentials");
        assert_eq!(stored.len(), 1);
        assert_eq!(
            stored[0].aad_version,
            crate::application::asset::CHANNEL_LABEL_AAD_VERSION
        );

        let AssetDefinition::Provider(mut changed) = provider.definition.clone() else {
            panic!("provider definition");
        };
        changed.base_url = ProviderBaseUrl::parse("https://other.example.com")
            .expect("valid changed provider URL");
        assert_eq!(
            service
                .update_asset(
                    &principal,
                    AssetKind::Provider,
                    provider.id,
                    None,
                    AssetDefinition::Provider(changed.clone()),
                    "req-origin-blocked".to_owned()
                )
                .await
                .err(),
            Some(AssetApplicationError::CredentialRequiredForOriginChange)
        );

        let disabled = service
            .disable_channel_credential(
                &principal,
                channel.id,
                credential_id,
                "req-credential-disable".to_owned(),
            )
            .await
            .expect("disable credential");
        assert!(disabled.changed);
        let disabled_again = service
            .disable_channel_credential(
                &principal,
                channel.id,
                credential_id,
                "req-credential-disable-again".to_owned(),
            )
            .await
            .expect("idempotent credential disable");
        assert!(!disabled_again.changed);

        assert_eq!(
            service
                .update_asset(
                    &principal,
                    AssetKind::Provider,
                    provider.id,
                    None,
                    AssetDefinition::Provider(changed.clone()),
                    "req-origin-still-blocked".to_owned()
                )
                .await
                .err(),
            Some(AssetApplicationError::CredentialRequiredForOriginChange),
            "an enabled credential on any sibling channel must block the origin change"
        );
        service
            .disable_channel_credential(
                &principal,
                secondary_channel.id,
                secondary_credential_id,
                "req-secondary-credential-disable".to_owned(),
            )
            .await
            .expect("disable the final enabled sibling credential");

        service
            .update_asset(
                &principal,
                AssetKind::Provider,
                provider.id,
                None,
                AssetDefinition::Provider(changed),
                "req-origin-change".to_owned(),
            )
            .await
            .expect("origin change is allowed after all credentials are disabled");
        let replacement = service
            .create_channel_credential(
                &principal,
                channel.id,
                "seat-02".to_owned(),
                "sk-new-origin".to_owned(),
                "req-credential-replacement".to_owned(),
            )
            .await
            .expect("create credential for new origin");
        assert_eq!(replacement.credential.origin, "https://other.example.com");
        assert_eq!(audit_count(&database, "channel.credential.create").await, 3);
        assert_eq!(audit_count(&database, "channel.credential.rotate").await, 1);
        assert_eq!(
            audit_count(&database, "channel.credential.disable").await,
            2
        );
        let leaked_secrets = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM audit_events
             WHERE details::text LIKE '%sk-test-123%'
                OR details::text LIKE '%sk-rotated-456%'
                OR details::text LIKE '%sk-secondary-789%'
                OR details::text LIKE '%sk-new-origin%'",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("credential audit leak check");
        assert_eq!(leaked_secrets, 0);
        database.cleanup().await;
    }
}
