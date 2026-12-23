use std::collections::{BTreeMap, BTreeSet};

use async_trait::async_trait;
use serde_json::Value;
use sqlx::{FromRow, Postgres, QueryBuilder};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    NewAuditEvent, PgTransaction, PostgresStore, escape_like_pattern,
    insert_audit_event_for_tenant, pagination,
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
LEFT JOIN route_assets route ON route.asset_id = a.id
LEFT JOIN "groups" route_group ON route_group.id = route.user_group_id
"#;

#[derive(FromRow)]
struct AssetListRow {
    id: Uuid,
    tenant: String,
    kind: String,
    name: String,
    display_name: Option<String>,
    model_id: Option<Uuid>,
    group_id: Option<Uuid>,
    route_group_name: Option<String>,
    route_priority: Option<i32>,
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
    user_group_id: Option<Uuid>,
    priority: Option<i32>,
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

fn database_priority(value: Option<u32>) -> AssetResult<Option<i32>> {
    value
        .map(i32::try_from)
        .transpose()
        .map_err(|_| AssetApplicationError::StoreUnavailable)
}

fn domain_priority(value: Option<i32>) -> AssetResult<Option<u32>> {
    value
        .map(u32::try_from)
        .transpose()
        .map_err(|_| AssetApplicationError::StoreUnavailable)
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
    match filters.tenant_id {
        Some(tenant_id) => {
            query.push(" AND a.tenant_id = ");
            query.push_bind(tenant_id);
        }
        None => {
            query.push(" AND t.slug = 'default'");
        }
    }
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
    if let Some(model_id) = filters.model_id {
        query.push(" AND route.model_asset_id = ");
        query.push_bind(model_id);
    }
    if let Some(group_id) = filters.group_id {
        query.push(" AND route.user_group_id IS NOT DISTINCT FROM ");
        query.push_bind(group_id);
    }
}

impl TryFrom<AssetListRow> for AssetSummary {
    type Error = AssetApplicationError;

    fn try_from(row: AssetListRow) -> AssetResult<Self> {
        let kind = AssetKind::from_str(&row.kind).ok_or(AssetApplicationError::StoreUnavailable)?;
        let route_priority = domain_priority(row.route_priority)?;
        Ok(Self {
            id: row.id,
            tenant: row.tenant,
            kind,
            name: row.name,
            display_name: row.display_name,
            model_id: row.model_id,
            group_id: row.group_id,
            route_group_name: row.route_group_name,
            route_priority,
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
                "SELECT model_asset_id, user_group_id, priority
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
                group_id: route.user_group_id,
                priority: domain_priority(route.priority)?,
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
                    "INSERT INTO route_assets (asset_id, model_asset_id, user_group_id, priority)
                     VALUES ($1, $2, $3, $4)",
                )
                .bind(asset_id)
                .bind(route.model_id)
                .bind(route.group_id)
                .bind(database_priority(route.priority)?)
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
                     SET model_asset_id = $2, user_group_id = $3, priority = $4
                     WHERE asset_id = $1",
                )
                .bind(asset_id)
                .bind(route.model_id)
                .bind(route.group_id)
                .bind(database_priority(route.priority)?)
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

fn route_audit_details(route: &RouteDefinition) -> BTreeMap<String, Value> {
    let candidates = route
        .candidates
        .iter()
        .map(|candidate| {
            serde_json::json!({
                "channel_id": candidate.channel_id.to_string(),
                "channel_model_id": candidate.channel_model_id.map(|id| id.to_string()),
                "weight": candidate.weight,
            })
        })
        .collect::<Vec<_>>();
    BTreeMap::from([
        ("model_id".to_owned(), route.model_id.to_string().into()),
        (
            "group_id".to_owned(),
            route
                .group_id
                .map_or(Value::Null, |group_id| group_id.to_string().into()),
        ),
        (
            "priority".to_owned(),
            route
                .priority
                .map_or(Value::Null, |priority| Value::from(u64::from(priority))),
        ),
        ("candidates".to_owned(), candidates.into()),
    ])
}

fn audit_details(context: &AuditContext, asset: &Asset, changed: bool) -> BTreeMap<String, Value> {
    let mut details = BTreeMap::from([
        (
            "actor_user_id".to_owned(),
            context.actor_user_id.to_string().into(),
        ),
        ("tenant".to_owned(), asset.tenant.clone().into()),
        ("request_id".to_owned(), context.request_id.clone().into()),
        ("asset_id".to_owned(), asset.id.to_string().into()),
        ("kind".to_owned(), asset.kind.as_str().to_owned().into()),
        ("name".to_owned(), asset.name.clone().into()),
        ("changed".to_owned(), changed.into()),
    ]);
    if let AssetDefinition::Model(model) = &asset.definition {
        details.insert("pricing".to_owned(), pricing_value(model.pricing));
    }
    if let AssetDefinition::Route(route) = &asset.definition {
        details.extend(route_audit_details(route));
    }
    details
}

async fn record_audit(
    transaction: &mut PgTransaction,
    event_type: &'static str,
    context: &AuditContext,
    occurred_at: OffsetDateTime,
    asset_id: Uuid,
    details: BTreeMap<String, Value>,
) -> AssetResult<()> {
    let tenant_id = sqlx::query_scalar::<_, Uuid>("SELECT tenant_id FROM assets WHERE id = $1")
        .bind(asset_id)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?
        .ok_or(AssetApplicationError::StoreUnavailable)?;
    insert_audit_event_for_tenant(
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
        tenant_id,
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
    record_audit(
        transaction,
        event_type,
        context,
        occurred_at,
        channel_id,
        details,
    )
    .await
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
            "SELECT a.id, t.slug AS tenant, a.kind, a.name,
                    COALESCE(provider.display_name, channel.account_label, model.display_name)
                        AS display_name,
                    route.model_asset_id AS model_id,
                    route.user_group_id AS group_id,
                    route_group.name AS route_group_name,
                    route.priority AS route_priority,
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

    async fn route_group_name(&self, group_id: Uuid) -> AssetResult<Option<String>> {
        sqlx::query_scalar::<_, String>("SELECT name FROM \"groups\" WHERE id = $1")
            .bind(group_id)
            .fetch_optional(&self.pool)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)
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
        tenant_id: Option<Uuid>,
        name: String,
        definition: AssetDefinition,
    ) -> AssetResult<Asset> {
        self.target_matches(&definition)?;
        self.locked_revision()?;
        if !self.asset_id.is_nil() {
            return unavailable();
        }
        let (resolved_tenant_id, tenant_slug) = sqlx::query_as::<_, (Uuid, String)>(
            "SELECT id, slug FROM tenants
             WHERE status = 'active'
               AND (($1::uuid IS NULL AND slug = 'default') OR id = $1)",
        )
        .bind(tenant_id)
        .fetch_optional(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)?
        .ok_or(AssetApplicationError::NotFound)?;
        let now = OffsetDateTime::now_utc();
        let asset_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO assets (tenant_id, kind, name, created_at, updated_at)
             VALUES ($1, $2, $3, $4, $4)
             RETURNING id",
        )
        .bind(resolved_tenant_id)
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
        let asset = Asset::create(asset_id, tenant_slug, self.kind, name, definition, now)?;
        insert_definition(&mut self.transaction, asset_id, &asset.definition).await?;
        self.advance_change().await?;
        let asset = self.current_asset().await?;
        record_audit(
            &mut self.transaction,
            "asset.create",
            &context,
            now,
            asset.id,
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
        let previous_route = if kind == AssetKind::Route {
            match load_definition(&mut self.transaction, kind, asset_id).await? {
                AssetDefinition::Route(route) => Some(route_audit_details(&route)),
                _ => return unavailable(),
            }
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
        if let Some(previous_route) = previous_route {
            details.insert(
                "previous_route".to_owned(),
                Value::Object(previous_route.into_iter().collect()),
            );
        }
        record_audit(
            &mut self.transaction,
            "asset.update",
            &context,
            now,
            asset.id,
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
        group_id: Option<Uuid>,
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
                  AND definition.user_group_id IS NOT DISTINCT FROM $3
            )",
        )
        .bind(model_id)
        .bind(excluded_route_id)
        .bind(group_id)
        .fetch_one(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)
    }

    async fn another_enabled_route_priority_exists(
        &mut self,
        model_id: Uuid,
        priority: u32,
        excluded_route_id: Uuid,
    ) -> AssetResult<bool> {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1
                FROM assets route
                JOIN route_assets definition ON definition.asset_id = route.id
                WHERE route.kind = 'route'
                  AND route.id <> $3
                  AND route.disabled_at IS NULL
                  AND definition.model_asset_id = $1
                  AND definition.user_group_id IS NOT NULL
                  AND definition.priority = $2
            )",
        )
        .bind(model_id)
        .bind(i32::try_from(priority).map_err(|_| AssetApplicationError::StoreUnavailable)?)
        .bind(excluded_route_id)
        .fetch_one(&mut *self.transaction)
        .await
        .map_err(|_| AssetApplicationError::StoreUnavailable)
    }

    async fn user_group_exists(&mut self, group_id: Uuid, tenant: &str) -> AssetResult<bool> {
        sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1
                FROM \"groups\" g
                JOIN tenants t ON t.id = g.tenant_id
                WHERE g.id = $1 AND t.slug = $2
            )",
        )
        .bind(group_id)
        .bind(tenant)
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
            asset.id,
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
        let tenants = sqlx::query_scalar::<_, String>("SELECT slug FROM tenants ORDER BY slug")
            .fetch_all(&mut *transaction)
            .await
            .map_err(|_| AssetApplicationError::StoreUnavailable)?;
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
            tenants,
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
        create_in_tenant(service, principal, kind, name, definition, None).await
    }

    async fn create_in_tenant(
        service: &AssetService,
        principal: &Principal,
        kind: AssetKind,
        name: &str,
        definition: AssetDefinition,
        tenant_id: Option<Uuid>,
    ) -> Asset {
        let created = service
            .create_asset(
                principal,
                kind,
                name.to_owned(),
                definition,
                tenant_id,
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
            group_id: None,
            priority: None,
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

    fn scoped_route_definition(
        model_id: Uuid,
        group_id: Option<Uuid>,
        priority: Option<u32>,
        channel_id: Uuid,
        channel_model_id: Uuid,
        weight: u32,
    ) -> AssetDefinition {
        AssetDefinition::Route(RouteDefinition {
            model_id,
            group_id,
            priority,
            candidates: vec![RouteCandidate {
                channel_id,
                channel_model_id: Some(channel_model_id),
                weight,
            }],
        })
    }

    async fn create_group(database: &TestDatabase, tenant_id: Uuid, name: &str) -> Uuid {
        sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO \"groups\" (id, tenant_id, name, created_at)
             VALUES ($1, $2, $3, NOW())
             RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(tenant_id)
        .bind(name)
        .fetch_one(&database.store.pool)
        .await
        .expect("insert group")
    }

    async fn default_tenant_id(database: &TestDatabase) -> Uuid {
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM tenants WHERE slug = 'default'")
            .fetch_one(&database.store.pool)
            .await
            .expect("default tenant id")
    }

    fn audit_context_for(principal: &Principal, request_id: &str) -> AuditContext {
        AuditContext {
            actor_user_id: principal.user_id,
            request_id: request_id.to_owned(),
        }
    }

    async fn route_audit_by_request(database: &TestDatabase, request_id: &str) -> Value {
        let text = sqlx::query_scalar::<_, String>(
            "SELECT details::text FROM audit_events
             WHERE event_type LIKE 'asset.%' AND request_id = $1",
        )
        .bind(request_id)
        .fetch_one(&database.store.pool)
        .await
        .expect("read route audit details");
        serde_json::from_str(&text).expect("parse audit JSON")
    }

    fn is_check_violation(error: &sqlx::Error) -> bool {
        error
            .as_database_error()
            .is_some_and(|database| database.code().as_deref() == Some("23514"))
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn group_route_storage_dedup_list_and_audit() {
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
        let other_model = create(
            &service,
            &principal,
            AssetKind::Model,
            "chat-other",
            model_definition(32_000),
        )
        .await;
        let (provider_def, provider_model_id) = provider_definition();
        let provider = create(
            &service,
            &principal,
            AssetKind::Provider,
            "primary",
            provider_def,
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
        let AssetDefinition::Channel(channel_def) = &channel.definition else {
            panic!("channel definition");
        };
        let channel_model_id = channel_def.models[0].channel_model_id;
        let secret_marker = "sk-group-route-audit-secret";
        service
            .create_channel_credential(
                &principal,
                channel.id,
                "route-secret".to_owned(),
                secret_marker.to_owned(),
                "req-group-secret".to_owned(),
            )
            .await
            .expect("create channel credential");

        let tenant_id = default_tenant_id(&database).await;
        let group_a_name = "group-alpha";
        let group_a = create_group(&database, tenant_id, group_a_name).await;
        let group_b = create_group(&database, tenant_id, "group-beta").await;
        let other_tenant_id = Uuid::new_v4();
        let other_tenant_slug = format!("other-{}", Uuid::new_v4().simple());
        sqlx::query("INSERT INTO tenants (id, slug, name, created_at) VALUES ($1, $2, $2, NOW())")
            .bind(other_tenant_id)
            .bind(&other_tenant_slug)
            .execute(&database.store.pool)
            .await
            .expect("insert other tenant");
        let other_tenant_group =
            create_group(&database, other_tenant_id, "group-other-tenant").await;

        let create_route = |name: &str, request_id: &str, definition: AssetDefinition| {
            let store = database.store.clone();
            let principal = principal.clone();
            let name = name.to_owned();
            let request_id = request_id.to_owned();
            async move {
                let mut transaction = store
                    .begin_asset_create(AssetKind::Route)
                    .await
                    .expect("begin create");
                transaction.lock_change().await.expect("lock change");
                let asset = transaction
                    .create_asset(
                        audit_context_for(&principal, &request_id),
                        None,
                        name,
                        definition,
                    )
                    .await
                    .expect("create route");
                transaction.commit().await.expect("commit create");
                asset
            }
        };

        let default_route = create_route(
            "route-default",
            "req-group-default-create",
            scoped_route_definition(model.id, None, None, channel.id, channel_model_id, 2),
        )
        .await;
        let group_a_route = create_route(
            "route-group-a",
            "req-group-a-create",
            scoped_route_definition(
                model.id,
                Some(group_a),
                Some(10),
                channel.id,
                channel_model_id,
                3,
            ),
        )
        .await;
        let group_b_route = create_route(
            "route-group-b",
            "req-group-b-create",
            scoped_route_definition(
                model.id,
                Some(group_b),
                Some(20),
                channel.id,
                channel_model_id,
                4,
            ),
        )
        .await;
        let other_model_group_a_route = create_route(
            "route-other-model-group-a",
            "req-other-model-group-a-create",
            scoped_route_definition(
                other_model.id,
                Some(group_a),
                Some(10),
                channel.id,
                channel_model_id,
                5,
            ),
        )
        .await;

        let stored_scope = sqlx::query_as::<_, (Option<Uuid>, Option<i32>)>(
            "SELECT user_group_id, priority FROM route_assets WHERE asset_id = $1",
        )
        .bind(default_route.id)
        .fetch_one(&database.store.pool)
        .await
        .expect("read default route scope columns");
        assert_eq!(stored_scope, (None, None));

        let loaded_a = database
            .store
            .asset_detail(AssetKind::Route, group_a_route.id)
            .await
            .expect("load group route detail")
            .expect("group route exists");
        let AssetDefinition::Route(loaded_a_def) = &loaded_a.definition else {
            panic!("route definition");
        };
        assert_eq!(loaded_a_def.group_id, Some(group_a));
        assert_eq!(loaded_a_def.priority, Some(10));

        let snapshot = database.store.load_snapshot().await.expect("load snapshot");
        let snapshot_scope = snapshot
            .assets
            .iter()
            .find(|asset| asset.id == group_a_route.id)
            .and_then(|asset| match &asset.definition {
                AssetDefinition::Route(route) => Some((route.group_id, route.priority)),
                _ => None,
            });
        assert_eq!(snapshot_scope, Some((Some(group_a), Some(10))));

        let mut disable_b = database
            .store
            .begin_asset_write(AssetKind::Route, group_b_route.id)
            .await
            .expect("begin disable group b");
        disable_b.lock_change().await.expect("lock change");
        disable_b
            .apply_disable(
                audit_context_for(&principal, "req-group-b-disable"),
                DisablePlan {
                    disabled_at: OffsetDateTime::now_utc(),
                    changed: true,
                },
            )
            .await
            .expect("disable group b route");
        disable_b.commit().await.expect("commit disable");

        let mut check_tx = database
            .store
            .begin_asset_write(AssetKind::Route, default_route.id)
            .await
            .expect("begin dedup tx");
        check_tx.lock_change().await.expect("lock change");
        assert!(
            check_tx
                .another_enabled_route_exists(model.id, None, Uuid::nil())
                .await
                .expect("check default scope")
        );
        assert!(
            !check_tx
                .another_enabled_route_exists(model.id, None, default_route.id)
                .await
                .expect("check default scope excluding self")
        );
        assert!(
            check_tx
                .another_enabled_route_exists(model.id, Some(group_a), Uuid::nil())
                .await
                .expect("check group a scope")
        );
        assert!(
            !check_tx
                .another_enabled_route_exists(model.id, Some(group_a), group_a_route.id)
                .await
                .expect("group scope excludes self and default route")
        );
        assert!(
            !check_tx
                .another_enabled_route_exists(model.id, Some(group_b), Uuid::nil())
                .await
                .expect("disabled group b scope not counted")
        );
        assert!(
            check_tx
                .another_enabled_route_priority_exists(model.id, 10, Uuid::nil())
                .await
                .expect("priority 10 in model exists")
        );
        assert!(
            !check_tx
                .another_enabled_route_priority_exists(model.id, 10, group_a_route.id)
                .await
                .expect("priority excludes self")
        );
        assert!(
            check_tx
                .another_enabled_route_priority_exists(other_model.id, 10, group_a_route.id)
                .await
                .expect("priority scoped to model")
        );
        assert!(
            !check_tx
                .another_enabled_route_priority_exists(model.id, 20, Uuid::nil())
                .await
                .expect("disabled group b priority not counted")
        );
        assert!(
            check_tx
                .user_group_exists(group_a, "default")
                .await
                .expect("group exists")
        );
        assert!(
            !check_tx
                .user_group_exists(other_tenant_group, "default")
                .await
                .expect("other tenant group invisible to default tenant check")
        );
        assert!(
            check_tx
                .user_group_exists(other_tenant_group, &other_tenant_slug)
                .await
                .expect("other tenant group visible to its own tenant check")
        );
        assert!(
            !check_tx
                .user_group_exists(Uuid::new_v4(), "default")
                .await
                .expect("missing group absent")
        );
        check_tx.commit().await.expect("commit read-only tx");
        assert_eq!(
            database
                .store
                .route_group_name(group_a)
                .await
                .expect("read route group name")
                .as_deref(),
            Some(group_a_name)
        );

        let mut update_a = database
            .store
            .begin_asset_write(AssetKind::Route, group_a_route.id)
            .await
            .expect("begin update group a");
        update_a.lock_change().await.expect("lock change");
        let updated_a = update_a
            .apply_update(
                group_a_route.id,
                audit_context_for(&principal, "req-group-a-update"),
                UpdatePlan {
                    name: None,
                    definition: scoped_route_definition(
                        model.id,
                        Some(group_a),
                        Some(50),
                        channel.id,
                        channel_model_id,
                        7,
                    ),
                    changed: true,
                },
            )
            .await
            .expect("update group a route");
        update_a.commit().await.expect("commit update");
        let AssetDefinition::Route(updated_a_def) = &updated_a.definition else {
            panic!("updated route definition");
        };
        assert_eq!(updated_a_def.priority, Some(50));
        assert_eq!(updated_a_def.candidates[0].weight, 7);

        let model_routes = database
            .store
            .list_assets(
                AssetKind::Route,
                AssetListQuery {
                    page: 1,
                    page_size: 50,
                    query: None,
                    status: None,
                    model_id: Some(model.id),
                    group_id: None,
                    tenant_id: None,
                },
            )
            .await
            .expect("list model routes");
        assert_eq!(model_routes.total, 3);
        assert!(
            model_routes
                .items
                .iter()
                .all(|item| item.model_id == Some(model.id))
        );
        let listed_default = model_routes
            .items
            .iter()
            .find(|item| item.id == default_route.id)
            .expect("default route listed");
        assert_eq!(listed_default.group_id, None);
        assert_eq!(listed_default.route_group_name, None);
        assert_eq!(listed_default.route_priority, None);
        let listed_a = model_routes
            .items
            .iter()
            .find(|item| item.id == group_a_route.id)
            .expect("group a route listed");
        assert_eq!(listed_a.group_id, Some(group_a));
        assert_eq!(listed_a.route_group_name.as_deref(), Some(group_a_name));
        assert_eq!(listed_a.route_priority, Some(50));

        let group_a_routes = database
            .store
            .list_assets(
                AssetKind::Route,
                AssetListQuery {
                    page: 1,
                    page_size: 50,
                    query: None,
                    status: None,
                    model_id: None,
                    group_id: Some(group_a),
                    tenant_id: None,
                },
            )
            .await
            .expect("list group a routes");
        let listed_ids = group_a_routes
            .items
            .iter()
            .map(|item| item.id)
            .collect::<BTreeSet<_>>();
        assert_eq!(
            listed_ids,
            BTreeSet::from([group_a_route.id, other_model_group_a_route.id])
        );
        let non_route_page = database
            .store
            .list_assets(
                AssetKind::Model,
                AssetListQuery {
                    page: 1,
                    page_size: 50,
                    query: None,
                    status: None,
                    model_id: None,
                    group_id: None,
                    tenant_id: None,
                },
            )
            .await
            .expect("list models");
        assert!(non_route_page.items.iter().all(|item| {
            item.model_id.is_none()
                && item.group_id.is_none()
                && item.route_group_name.is_none()
                && item.route_priority.is_none()
        }));

        let create_audit = route_audit_by_request(&database, "req-group-a-create").await;
        assert_eq!(create_audit["model_id"], model.id.to_string());
        assert_eq!(create_audit["group_id"], group_a.to_string());
        assert_eq!(create_audit["priority"], 10);
        assert_eq!(
            create_audit["candidates"][0]["channel_id"],
            channel.id.to_string()
        );
        assert_eq!(
            create_audit["candidates"][0]["channel_model_id"],
            channel_model_id.to_string()
        );
        assert_eq!(create_audit["candidates"][0]["weight"], 3);

        let default_create_audit =
            route_audit_by_request(&database, "req-group-default-create").await;
        assert!(default_create_audit["group_id"].is_null());
        assert!(default_create_audit["priority"].is_null());

        let update_audit = route_audit_by_request(&database, "req-group-a-update").await;
        assert_eq!(update_audit["priority"], 50);
        assert_eq!(update_audit["candidates"][0]["weight"], 7);
        assert_eq!(
            update_audit["previous_route"]["model_id"],
            model.id.to_string()
        );
        assert_eq!(
            update_audit["previous_route"]["group_id"],
            group_a.to_string()
        );
        assert_eq!(update_audit["previous_route"]["priority"], 10);
        assert_eq!(update_audit["previous_route"]["candidates"][0]["weight"], 3);

        let disable_audit = route_audit_by_request(&database, "req-group-b-disable").await;
        assert_eq!(disable_audit["group_id"], group_b.to_string());
        assert_eq!(disable_audit["priority"], 20);
        assert_eq!(disable_audit["candidates"][0]["weight"], 4);

        let leaked = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM audit_events WHERE details::text LIKE $1",
        )
        .bind(format!("%{secret_marker}%"))
        .fetch_one(&database.store.pool)
        .await
        .expect("route audit leak check");
        assert_eq!(leaked, 0);

        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn group_routing_migration_constraints_and_fk_guards() {
        let database = TestDatabase::new().await;
        let pool = &database.store.pool;
        let tenant_id = default_tenant_id(&database).await;

        let model_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO assets (tenant_id, kind, name, created_at, updated_at)
             VALUES ($1, 'model', 'migration-model', NOW(), NOW()) RETURNING id",
        )
        .bind(tenant_id)
        .fetch_one(pool)
        .await
        .expect("insert model asset");

        let legacy_route_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO assets (tenant_id, kind, name, created_at, updated_at)
             VALUES ($1, 'route', 'legacy-shape-route', NOW(), NOW()) RETURNING id",
        )
        .bind(tenant_id)
        .fetch_one(pool)
        .await
        .expect("insert legacy route shell");
        sqlx::query("INSERT INTO route_assets (asset_id, model_asset_id) VALUES ($1, $2)")
            .bind(legacy_route_id)
            .bind(model_id)
            .execute(pool)
            .await
            .expect("legacy route_assets insert");

        let insert_route_row = |user_group_id: Option<Uuid>, priority: Option<i32>| {
            let pool = pool.clone();
            async move {
                let asset_id = sqlx::query_scalar::<_, Uuid>(
                    "INSERT INTO assets (tenant_id, kind, name, created_at, updated_at)
                     VALUES ($1, 'route', $2, NOW(), NOW()) RETURNING id",
                )
                .bind(tenant_id)
                .bind(format!("migration-route-{}", Uuid::new_v4().simple()))
                .fetch_one(&pool)
                .await
                .expect("insert route asset shell");
                sqlx::query(
                    "INSERT INTO route_assets (asset_id, model_asset_id, user_group_id, priority)
                     VALUES ($1, $2, $3, $4)",
                )
                .bind(asset_id)
                .bind(model_id)
                .bind(user_group_id)
                .bind(priority)
                .execute(&pool)
                .await
            }
        };

        let scope_error = insert_route_row(Some(Uuid::new_v4()), None)
            .await
            .expect_err("group without priority rejected");
        assert!(is_constraint_violation(
            &scope_error,
            "route_assets_scope_check"
        ));
        let scope_error = insert_route_row(None, Some(10))
            .await
            .expect_err("priority without group rejected");
        assert!(is_constraint_violation(
            &scope_error,
            "route_assets_scope_check"
        ));

        let group_route_group = create_group(&database, tenant_id, "route-fk-group").await;
        for invalid_priority in [0, 10_001] {
            let error = insert_route_row(Some(group_route_group), Some(invalid_priority))
                .await
                .expect_err("out-of-range priority rejected");
            assert!(is_constraint_violation(&error, "route_assets_scope_check"));
        }
        let missing_group_error = insert_route_row(Some(Uuid::new_v4()), Some(10))
            .await
            .expect_err("unknown group rejected");
        assert!(is_foreign_key_violation(&missing_group_error));
        insert_route_row(Some(group_route_group), Some(1))
            .await
            .expect("priority lower bound 1 allowed");
        insert_route_row(Some(group_route_group), Some(10_000))
            .await
            .expect("priority upper bound 10000 allowed");

        let route_delete_error = sqlx::query("DELETE FROM \"groups\" WHERE id = $1")
            .bind(group_route_group)
            .execute(pool)
            .await
            .expect_err("route-referenced group delete blocked");
        assert!(is_foreign_key_violation(&route_delete_error));

        let user_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO users (
                tenant_id, issuer, subject, display_name, source, status, created_at, updated_at
             ) VALUES ($1, 'test', $2, 'Key Owner', 'test', 'active', NOW(), NOW()) RETURNING id",
        )
        .bind(tenant_id)
        .bind(format!("key-owner-{}", Uuid::new_v4()))
        .fetch_one(pool)
        .await
        .expect("insert key owner");
        let legacy_key_id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO user_api_keys (user_id, label, prefix, token_hash, created_at)
             VALUES ($1, 'legacy-key', 'tq-legacy', $2, NOW()) RETURNING id",
        )
        .bind(user_id)
        .bind(vec![7_u8; 32])
        .fetch_one(pool)
        .await
        .expect("insert legacy api key");
        assert_eq!(
            sqlx::query_scalar::<_, Option<Uuid>>(
                "SELECT route_group_id FROM user_api_keys WHERE id = $1",
            )
            .bind(legacy_key_id)
            .fetch_one(pool)
            .await
            .expect("legacy key group"),
            None
        );

        let key_group = create_group(&database, tenant_id, "key-bound-group").await;
        sqlx::query(
            "INSERT INTO user_api_keys (
                user_id, label, prefix, token_hash, created_at, route_group_id
             ) VALUES ($1, 'bound-key', 'tq-bound', $2, NOW(), $3)",
        )
        .bind(user_id)
        .bind(vec![8_u8; 32])
        .bind(key_group)
        .execute(pool)
        .await
        .expect("insert bound api key");
        let key_delete_error = sqlx::query("DELETE FROM \"groups\" WHERE id = $1")
            .bind(key_group)
            .execute(pool)
            .await
            .expect_err("key-referenced group delete blocked");
        assert!(is_foreign_key_violation(&key_delete_error));
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM user_api_keys WHERE route_group_id = $1",
            )
            .bind(key_group)
            .fetch_one(pool)
            .await
            .expect("count bound keys"),
            1
        );

        let call_group = create_group(&database, tenant_id, "call-matched-group").await;
        let insert_call =
            |matched_group_id: Option<Uuid>, selection: Option<&str>, priority: Option<i32>| {
                let pool = pool.clone();
                let selection = selection.map(str::to_owned);
                async move {
                    sqlx::query(
                        "INSERT INTO message_calls (
                            request_id, user_id, auth_method, logical_model_id, logical_model,
                            status, max_tokens, usage_source, created_at,
                            currency, price_input_micros, price_output_micros,
                            price_cache_creation_input_micros, price_cache_read_input_micros,
                            reserved_micros, matched_group_id, route_selection, route_priority,
                            tenant_id
                         ) VALUES (
                            $1, $2, 'oidc', $3, 'migration-model',
                            'pending', 100, 'missing', NOW(),
                            'CNY', 100, 200, 0, 0,
                            10, $4, $5, $6, $7
                         )",
                    )
                    .bind(format!("req-{}", Uuid::new_v4()))
                    .bind(user_id)
                    .bind(model_id)
                    .bind(matched_group_id)
                    .bind(selection)
                    .bind(priority)
                    .bind(tenant_id)
                    .execute(&pool)
                    .await
                }
            };
        insert_call(None, None, None)
            .await
            .expect("historical NULL attribution allowed");
        for selection in ["api_key_group", "group_priority", "default"] {
            insert_call(Some(call_group), Some(selection), Some(100))
                .await
                .expect("valid route_selection allowed");
        }
        let invalid_selection = insert_call(None, Some("fallback"), None)
            .await
            .expect_err("invalid route_selection rejected");
        assert!(is_check_violation(&invalid_selection));
        for invalid_priority in [0, 10_001] {
            let invalid = insert_call(None, None, Some(invalid_priority))
                .await
                .expect_err("invalid route_priority rejected");
            assert!(is_check_violation(&invalid));
        }
        let call_delete_error = sqlx::query("DELETE FROM \"groups\" WHERE id = $1")
            .bind(call_group)
            .execute(pool)
            .await
            .expect_err("call-referenced group delete blocked");
        assert!(is_foreign_key_violation(&call_delete_error));

        database.cleanup().await;
    }

    async fn insert_test_tenant(database: &TestDatabase, slug: &str, status: &str) -> Uuid {
        sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO tenants (id, slug, name, status, disabled_at, created_at, updated_at)
             VALUES ($1, $2, $2, $3, CASE WHEN $3 = 'disabled' THEN NOW() ELSE NULL END, NOW(), NOW())
             RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(slug)
        .bind(status)
        .fetch_one(&database.store.pool)
        .await
        .expect("insert test tenant")
    }

    fn asset_list_query(tenant_id: Option<Uuid>) -> AssetListQuery {
        AssetListQuery {
            page: 1,
            page_size: 50,
            query: None,
            status: None,
            model_id: None,
            group_id: None,
            tenant_id,
        }
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn tenant_isolated_create_list_group_and_references() {
        let database = TestDatabase::new().await;
        let principal = database.actor().await;
        let service = service(
            database.store.clone(),
            Arc::new(RecordingNotifier::default()),
        );
        let default_tid = default_tenant_id(&database).await;
        let tenant_a = insert_test_tenant(&database, "tenant-a-assets", "active").await;
        let tenant_b = insert_test_tenant(&database, "tenant-b-assets", "active").await;
        let tenant_off = insert_test_tenant(&database, "tenant-off-assets", "disabled").await;
        let group_a = create_group(&database, tenant_a, "group-alpha-a").await;
        let group_b = create_group(&database, tenant_b, "group-beta-b").await;

        let default_model = create(
            &service,
            &principal,
            AssetKind::Model,
            "chat-shared",
            model_definition(32_000),
        )
        .await;
        let model_a = create_in_tenant(
            &service,
            &principal,
            AssetKind::Model,
            "chat-shared",
            model_definition(32_000),
            Some(tenant_a),
        )
        .await;
        let model_b = create_in_tenant(
            &service,
            &principal,
            AssetKind::Model,
            "chat-shared",
            model_definition(32_000),
            Some(tenant_b),
        )
        .await;
        assert_eq!(default_model.tenant, "default");
        assert_eq!(model_a.tenant, "tenant-a-assets");
        assert_eq!(model_b.tenant, "tenant-b-assets");
        let stored_tenant_a =
            sqlx::query_scalar::<_, Uuid>("SELECT tenant_id FROM assets WHERE id = $1")
                .bind(model_a.id)
                .fetch_one(&database.store.pool)
                .await
                .expect("read model tenant_id");
        assert_eq!(stored_tenant_a, tenant_a);

        // Same tenant cannot reuse the same name, including default.
        for target in [None, Some(tenant_a)] {
            let duplicate = service
                .create_asset(
                    &principal,
                    AssetKind::Model,
                    "chat-shared".to_owned(),
                    model_definition(32_000),
                    target,
                    "req-dup-same-tenant".to_owned(),
                )
                .await;
            assert_eq!(duplicate.err(), Some(AssetApplicationError::NameConflict));
        }

        // Missing or disabled tenant_id on create is rejected with NotFound.
        for target in [Some(Uuid::new_v4()), Some(tenant_off)] {
            let missing = service
                .create_asset(
                    &principal,
                    AssetKind::Model,
                    "chat-inactive".to_owned(),
                    model_definition(32_000),
                    target,
                    "req-inactive-tenant".to_owned(),
                )
                .await;
            assert_eq!(missing.err(), Some(AssetApplicationError::NotFound));
        }

        let default_list = database
            .store
            .list_assets(AssetKind::Model, asset_list_query(None))
            .await
            .expect("default model list");
        assert_eq!(default_list.total, 1);
        assert_eq!(default_list.items[0].id, default_model.id);
        assert_eq!(default_list.items[0].tenant, "default");

        let explicit_default_list = database
            .store
            .list_assets(AssetKind::Model, asset_list_query(Some(default_tid)))
            .await
            .expect("explicit default model list");
        assert_eq!(explicit_default_list.total, 1);

        let tenant_a_list = database
            .store
            .list_assets(AssetKind::Model, asset_list_query(Some(tenant_a)))
            .await
            .expect("tenant-a model list");
        assert_eq!(tenant_a_list.total, 1);
        assert_eq!(tenant_a_list.items[0].id, model_a.id);
        assert_eq!(tenant_a_list.items[0].tenant, "tenant-a-assets");

        let unknown_list = database
            .store
            .list_assets(AssetKind::Model, asset_list_query(Some(Uuid::new_v4())))
            .await
            .expect("unknown tenant model list");
        assert_eq!(unknown_list.total, 0);

        let (provider_def_a, provider_model_a) = provider_definition();
        let provider_a = create_in_tenant(
            &service,
            &principal,
            AssetKind::Provider,
            "shared-provider",
            provider_def_a,
            Some(tenant_a),
        )
        .await;
        let (provider_def_b, provider_model_b) = provider_definition();
        let provider_b = create_in_tenant(
            &service,
            &principal,
            AssetKind::Provider,
            "shared-provider",
            provider_def_b,
            Some(tenant_b),
        )
        .await;
        let channel_a = create_in_tenant(
            &service,
            &principal,
            AssetKind::Channel,
            "shared-channel",
            channel_definition(provider_a.id, provider_model_a),
            Some(tenant_a),
        )
        .await;
        let channel_b = create_in_tenant(
            &service,
            &principal,
            AssetKind::Channel,
            "shared-channel",
            channel_definition(provider_b.id, provider_model_b),
            Some(tenant_b),
        )
        .await;
        let cm_a = match &channel_a.definition {
            AssetDefinition::Channel(channel) => channel.models[0].channel_model_id,
            _ => panic!("channel a"),
        };
        let cm_b = match &channel_b.definition {
            AssetDefinition::Channel(channel) => channel.models[0].channel_model_id,
            _ => panic!("channel b"),
        };

        let create_audit_before = audit_count(&database, "asset.create").await;

        // Cross-tenant Route -> Group.
        let cross_group = service
            .create_asset(
                &principal,
                AssetKind::Route,
                "cross-group-route".to_owned(),
                scoped_route_definition(model_a.id, Some(group_b), Some(10), channel_a.id, cm_a, 1),
                Some(tenant_a),
                "req-cross-group".to_owned(),
            )
            .await;
        assert!(matches!(
            cross_group.err(),
            Some(AssetApplicationError::InvalidDefinition(
                AssetError::MissingRouteGroup { group_id }
            )) if group_id == group_b
        ));

        // Cross-tenant Route -> Channel (and its Provider).
        let cross_channel = service
            .create_asset(
                &principal,
                AssetKind::Route,
                "cross-channel-route".to_owned(),
                scoped_route_definition(model_a.id, None, None, channel_b.id, cm_b, 1),
                Some(tenant_a),
                "req-cross-channel".to_owned(),
            )
            .await;
        assert!(matches!(
            cross_channel.err(),
            Some(AssetApplicationError::InvalidDefinition(
                AssetError::AssetTenantMismatch { asset_id }
            )) if asset_id == channel_b.id
        ));

        // Cross-tenant Route -> Model.
        let cross_model = service
            .create_asset(
                &principal,
                AssetKind::Route,
                "cross-model-route".to_owned(),
                scoped_route_definition(model_b.id, None, None, channel_a.id, cm_a, 1),
                Some(tenant_a),
                "req-cross-model".to_owned(),
            )
            .await;
        assert!(matches!(
            cross_model.err(),
            Some(AssetApplicationError::InvalidDefinition(
                AssetError::AssetTenantMismatch { asset_id }
            )) if asset_id == model_b.id
        ));

        // Cross-tenant Channel -> Provider.
        let cross_channel_provider = service
            .create_asset(
                &principal,
                AssetKind::Channel,
                "cross-provider-channel".to_owned(),
                channel_definition(provider_b.id, provider_model_b),
                Some(tenant_a),
                "req-cross-provider".to_owned(),
            )
            .await;
        assert!(matches!(
            cross_channel_provider.err(),
            Some(AssetApplicationError::InvalidDefinition(
                AssetError::AssetTenantMismatch { asset_id }
            )) if asset_id == provider_b.id
        ));

        // All failed cross-tenant transactions rolled back rows, audits and revision.
        assert_eq!(
            audit_count(&database, "asset.create").await,
            create_audit_before
        );
        let leftover = sqlx::query_scalar::<_, i64>(
            "SELECT count(*)::bigint FROM assets WHERE name IN (
                'cross-group-route', 'cross-channel-route',
                'cross-model-route', 'cross-provider-channel'
             )",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("count rolled-back assets");
        assert_eq!(leftover, 0);

        // Same-tenant group route in tenant A succeeds and binds tenant A's group.
        let route_a = create_in_tenant(
            &service,
            &principal,
            AssetKind::Route,
            "tenant-a-route",
            scoped_route_definition(model_a.id, Some(group_a), Some(10), channel_a.id, cm_a, 1),
            Some(tenant_a),
        )
        .await;
        assert_eq!(route_a.tenant, "tenant-a-assets");
        let routes_a = database
            .store
            .list_assets(AssetKind::Route, asset_list_query(Some(tenant_a)))
            .await
            .expect("tenant-a route list");
        assert_eq!(routes_a.total, 1);
        assert_eq!(routes_a.items[0].tenant, "tenant-a-assets");
        assert_eq!(
            routes_a.items[0].route_group_name.as_deref(),
            Some("group-alpha-a")
        );
        let default_routes = database
            .store
            .list_assets(AssetKind::Route, asset_list_query(None))
            .await
            .expect("default route list");
        assert_eq!(default_routes.total, 0);

        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn tenant_asset_and_credential_audits_use_target_tenant() {
        let database = TestDatabase::new().await;
        let principal = database.actor().await;
        let service = service(
            database.store.clone(),
            Arc::new(RecordingNotifier::default()),
        );
        let default_tid = default_tenant_id(&database).await;
        let tenant_a = insert_test_tenant(&database, "tenant-a-audit", "active").await;

        let model = service
            .create_asset(
                &principal,
                AssetKind::Model,
                "audit-model-2".to_owned(),
                model_definition(32_000),
                Some(tenant_a),
                "req-tenant-a-model-create".to_owned(),
            )
            .await
            .expect("create tenant-a model")
            .asset;
        let default_model = service
            .create_asset(
                &principal,
                AssetKind::Model,
                "audit-model-default".to_owned(),
                model_definition(32_000),
                None,
                "req-default-model-create".to_owned(),
            )
            .await
            .expect("create default model")
            .asset;
        assert_eq!(default_model.tenant, "default");

        let (provider_def, provider_model_id) = provider_definition();
        let provider = service
            .create_asset(
                &principal,
                AssetKind::Provider,
                "audit-provider".to_owned(),
                provider_def,
                Some(tenant_a),
                "req-tenant-a-provider-create".to_owned(),
            )
            .await
            .expect("create tenant-a provider")
            .asset;
        let channel = service
            .create_asset(
                &principal,
                AssetKind::Channel,
                "audit-channel".to_owned(),
                channel_definition(provider.id, provider_model_id),
                Some(tenant_a),
                "req-tenant-a-channel-create".to_owned(),
            )
            .await
            .expect("create tenant-a channel")
            .asset;

        service
            .update_asset(
                &principal,
                AssetKind::Model,
                model.id,
                Some("audit-model-renamed".to_owned()),
                model_definition(32_000),
                "req-tenant-a-model-update".to_owned(),
            )
            .await
            .expect("rename tenant-a model");

        let AssetDefinition::Channel(mut channel_def) = channel.definition.clone() else {
            panic!("channel definition");
        };
        channel_def.account_label = Some("tenant-a-updated".to_owned());
        service
            .update_channel(
                &principal,
                channel.id,
                AssetDefinition::Channel(channel_def),
                Vec::new(),
                "req-tenant-a-channel-update".to_owned(),
            )
            .await
            .expect("update tenant-a channel");

        let credential = service
            .create_channel_credential(
                &principal,
                channel.id,
                "seat-a".to_owned(),
                "sk-tenant-a-secret".to_owned(),
                "req-tenant-a-cred-create".to_owned(),
            )
            .await
            .expect("create tenant-a credential")
            .credential;
        service
            .rotate_channel_credential(
                &principal,
                channel.id,
                credential.id,
                "sk-tenant-a-rotated".to_owned(),
                "req-tenant-a-cred-rotate".to_owned(),
            )
            .await
            .expect("rotate tenant-a credential");
        service
            .disable_channel_credential(
                &principal,
                channel.id,
                credential.id,
                "req-tenant-a-cred-disable".to_owned(),
            )
            .await
            .expect("disable tenant-a credential");
        service
            .disable(
                &principal,
                AssetKind::Channel,
                channel.id,
                "req-tenant-a-disable".to_owned(),
            )
            .await
            .expect("disable tenant-a channel");

        let non_default_requests = vec![
            "req-tenant-a-model-create".to_owned(),
            "req-tenant-a-provider-create".to_owned(),
            "req-tenant-a-channel-create".to_owned(),
            "req-tenant-a-model-update".to_owned(),
            "req-tenant-a-channel-update".to_owned(),
            "req-tenant-a-cred-create".to_owned(),
            "req-tenant-a-cred-rotate".to_owned(),
            "req-tenant-a-cred-disable".to_owned(),
            "req-tenant-a-disable".to_owned(),
        ];
        let in_tenant_a = sqlx::query_scalar::<_, i64>(
            "SELECT count(*)::bigint FROM audit_events
             WHERE tenant_id = $1 AND request_id = ANY($2)",
        )
        .bind(tenant_a)
        .bind(&non_default_requests)
        .fetch_one(&database.store.pool)
        .await
        .expect("count tenant-a audit events");
        assert_eq!(in_tenant_a, non_default_requests.len() as i64);

        let leaked_to_default = sqlx::query_scalar::<_, i64>(
            "SELECT count(*)::bigint FROM audit_events
             WHERE tenant_id = $1 AND request_id = ANY($2)",
        )
        .bind(default_tid)
        .bind(&non_default_requests)
        .fetch_one(&database.store.pool)
        .await
        .expect("count non-default audit events leaked to default");
        assert_eq!(leaked_to_default, 0);

        let default_audit_tenant = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT tenant_id FROM audit_events
             WHERE event_type = 'asset.create' AND request_id = 'req-default-model-create'",
        )
        .fetch_one(&database.store.pool)
        .await
        .expect("default model audit tenant");
        assert_eq!(default_audit_tenant, Some(default_tid));

        database.cleanup().await;
    }
}
