use std::collections::BTreeMap;

use async_trait::async_trait;
use sqlx::FromRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{NewAuditEvent, PostgresStore, fetch_user, insert_audit_event};
use crate::{
    application::llm::{ApiKeyStore, ApiKeyView, DataPlaneIdentityStore, LlmError, NewApiKey},
    domain::identity::User,
};

const MAX_ACTIVE_API_KEYS: i64 = 10;

#[derive(FromRow)]
struct ApiKeyRow {
    id: Uuid,
    label: String,
    prefix: String,
    created_at: OffsetDateTime,
    expires_at: Option<OffsetDateTime>,
    last_used_at: Option<OffsetDateTime>,
    revoked_at: Option<OffsetDateTime>,
}

impl From<ApiKeyRow> for ApiKeyView {
    fn from(row: ApiKeyRow) -> Self {
        Self {
            id: row.id,
            label: row.label,
            prefix: row.prefix,
            created_at: row.created_at,
            expires_at: row.expires_at,
            last_used_at: row.last_used_at,
            revoked_at: row.revoked_at,
        }
    }
}

#[async_trait]
impl DataPlaneIdentityStore for PostgresStore {
    async fn api_key_user(&self, token_hash: [u8; 32]) -> Result<Option<(Uuid, User)>, LlmError> {
        let row = sqlx::query_as::<_, (Uuid, Uuid)>(
            "SELECT key.id, key.user_id
             FROM user_api_keys key
             JOIN users u ON u.id = key.user_id
             JOIN tenants tenant ON tenant.id = u.tenant_id
             WHERE key.token_hash = $1
               AND key.revoked_at IS NULL
               AND (key.expires_at IS NULL OR key.expires_at > now())
               AND u.status = 'active'
               AND (u.api_keys_enabled OR tenant.api_keys_enabled)",
        )
        .bind(token_hash.as_slice())
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let Some((key_id, user_id)) = row else {
            return Ok(None);
        };
        let user = fetch_user(&self.pool, user_id, false)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?
            .ok_or(LlmError::StoreUnavailable)?;
        Ok(Some((key_id, user)))
    }

    async fn oidc_user(&self, issuer: &str, subject: &str) -> Result<Option<User>, LlmError> {
        let user_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM users WHERE issuer = $1 AND subject = $2",
        )
        .bind(issuer)
        .bind(subject)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let Some(user_id) = user_id else {
            return Ok(None);
        };
        fetch_user(&self.pool, user_id, false)
            .await
            .map_err(|_| LlmError::StoreUnavailable)
    }

    async fn touch_api_key(&self, key_id: Uuid, at: OffsetDateTime) -> Result<(), LlmError> {
        sqlx::query(
            "UPDATE user_api_keys
             SET last_used_at = GREATEST(COALESCE(last_used_at, $2), $2)
             WHERE id = $1 AND revoked_at IS NULL",
        )
        .bind(key_id)
        .bind(at)
        .execute(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(())
    }
}

#[async_trait]
impl ApiKeyStore for PostgresStore {
    async fn list_api_keys(&self, user_id: Uuid) -> Result<Vec<ApiKeyView>, LlmError> {
        sqlx::query_as::<_, ApiKeyRow>(
            "SELECT id, label, prefix, created_at, expires_at, last_used_at, revoked_at
             FROM user_api_keys WHERE user_id = $1
             ORDER BY created_at DESC, id DESC",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map(|rows| rows.into_iter().map(ApiKeyView::from).collect())
        .map_err(|_| LlmError::StoreUnavailable)
    }

    async fn create_api_key(&self, key: NewApiKey) -> Result<ApiKeyView, LlmError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let enabled = sqlx::query_scalar::<_, bool>(
            "SELECT u.api_keys_enabled OR tenant.api_keys_enabled
             FROM users u JOIN tenants tenant ON tenant.id = u.tenant_id
             WHERE u.id = $1 AND u.status = 'active'
             FOR UPDATE OF u",
        )
        .bind(key.user_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::NotFound)?;
        if !enabled {
            return Err(LlmError::ApiKeyCreationDisabled);
        }
        let active = sqlx::query_scalar::<_, i64>(
            "SELECT count(*)::bigint FROM user_api_keys
             WHERE user_id = $1 AND revoked_at IS NULL",
        )
        .bind(key.user_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        if active >= MAX_ACTIVE_API_KEYS {
            return Err(LlmError::Conflict);
        }
        let row = sqlx::query_as::<_, ApiKeyRow>(
            "INSERT INTO user_api_keys (
                user_id, label, prefix, token_hash, created_at, expires_at
             ) VALUES ($1, $2, $3, $4, $5, $6)
             RETURNING id, label, prefix, created_at, expires_at, last_used_at, revoked_at",
        )
        .bind(key.user_id)
        .bind(&key.label)
        .bind(&key.prefix)
        .bind(key.token_hash.as_slice())
        .bind(key.created_at)
        .bind(key.expires_at)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| {
            if error.as_database_error().is_some_and(|database| {
                database.constraint() == Some("user_api_keys_active_label_idx")
            }) {
                LlmError::Conflict
            } else {
                LlmError::StoreUnavailable
            }
        })?;
        let metadata = ApiKeyView::from(row);
        insert_audit_event(
            &mut *transaction,
            NewAuditEvent {
                event_type: "data_plane.api_key.create",
                actor_user_id: Some(key.user_id),
                subject_user_id: Some(key.user_id),
                result: "success",
                request_id: key.request_id,
                occurred_at: key.created_at,
                details: BTreeMap::from([
                    ("api_key_id".to_owned(), metadata.id.to_string().into()),
                    ("label".to_owned(), metadata.label.clone().into()),
                    ("prefix".to_owned(), metadata.prefix.clone().into()),
                ]),
            },
        )
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(metadata)
    }

    async fn revoke_api_key(
        &self,
        user_id: Uuid,
        key_id: Uuid,
        request_id: String,
    ) -> Result<bool, LlmError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let previous = sqlx::query_scalar::<_, Option<OffsetDateTime>>(
            "SELECT revoked_at FROM user_api_keys
             WHERE id = $1 AND user_id = $2 FOR UPDATE",
        )
        .bind(key_id)
        .bind(user_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let Some(previous) = previous else {
            return Ok(false);
        };
        let now = OffsetDateTime::now_utc();
        sqlx::query("UPDATE user_api_keys SET revoked_at = $3 WHERE id = $1 AND user_id = $2")
            .bind(key_id)
            .bind(user_id)
            .bind(previous.unwrap_or(now))
            .execute(&mut *transaction)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        if previous.is_none() {
            insert_audit_event(
                &mut *transaction,
                NewAuditEvent {
                    event_type: "data_plane.api_key.revoke",
                    actor_user_id: Some(user_id),
                    subject_user_id: Some(user_id),
                    result: "success",
                    request_id,
                    occurred_at: now,
                    details: BTreeMap::from([("api_key_id".to_owned(), key_id.to_string().into())]),
                },
            )
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        }
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(true)
    }
}
