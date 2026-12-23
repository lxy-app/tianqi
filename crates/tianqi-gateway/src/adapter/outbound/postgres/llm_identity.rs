use std::collections::BTreeMap;

use async_trait::async_trait;
use sqlx::FromRow;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{NewAuditEvent, PgTransaction, PostgresStore, fetch_user, insert_audit_event};
use crate::{
    application::llm::{
        ApiKeyRouteGroupStatus, ApiKeyRouteGroupView, ApiKeyStore, ApiKeyView, AuthenticatedApiKey,
        DataPlaneIdentityStore, LlmError, NewApiKey,
    },
    domain::identity::{User, UserStatus},
};

const MAX_ACTIVE_API_KEYS: i64 = 10;

const LIST_API_KEYS_SQL: &str = r#"
    SELECT key.id, key.label, key.prefix, key.created_at, key.expires_at,
           key.last_used_at, key.revoked_at,
           group_row.id AS route_group_id, group_row.name AS route_group_name,
           CASE
               WHEN group_row.id IS NULL THEN NULL
               WHEN NOT EXISTS (
                   SELECT 1
                   FROM user_group_memberships ugm
                   WHERE ugm.user_id = key.user_id
                     AND ugm.group_id = group_row.id
               ) THEN 'membership_revoked'
               WHEN NOT EXISTS (
                   SELECT 1
                   FROM group_model_grants grant_row
                    WHERE grant_row.group_id = group_row.id
               ) THEN 'no_model_grants'
               ELSE 'active'
    END AS route_group_status
    FROM user_api_keys key
    JOIN users AS owner ON owner.id = key.user_id
    LEFT JOIN "groups" group_row
      ON group_row.id = key.route_group_id
     AND group_row.tenant_id = owner.tenant_id
    WHERE key.user_id = $1
    ORDER BY key.created_at DESC, key.id DESC
"#;

#[derive(FromRow)]
struct ApiKeyRow {
    id: Uuid,
    label: String,
    prefix: String,
    created_at: OffsetDateTime,
    expires_at: Option<OffsetDateTime>,
    last_used_at: Option<OffsetDateTime>,
    revoked_at: Option<OffsetDateTime>,
    route_group_id: Option<Uuid>,
    route_group_name: Option<String>,
    route_group_status: Option<String>,
}

impl TryFrom<ApiKeyRow> for ApiKeyView {
    type Error = LlmError;

    fn try_from(row: ApiKeyRow) -> Result<Self, Self::Error> {
        let (route_group, route_group_status) = match (
            row.route_group_id,
            row.route_group_name,
            row.route_group_status.as_deref(),
        ) {
            (None, None, None) => (None, None),
            (Some(id), Some(name), Some(status)) => {
                let status = match status {
                    "active" => ApiKeyRouteGroupStatus::Active,
                    "membership_revoked" => ApiKeyRouteGroupStatus::MembershipRevoked,
                    "no_model_grants" => ApiKeyRouteGroupStatus::NoModelGrants,
                    _ => return Err(LlmError::StoreUnavailable),
                };
                (Some(ApiKeyRouteGroupView { id, name }), Some(status))
            }
            _ => return Err(LlmError::StoreUnavailable),
        };
        Ok(Self {
            id: row.id,
            label: row.label,
            prefix: row.prefix,
            created_at: row.created_at,
            expires_at: row.expires_at,
            last_used_at: row.last_used_at,
            revoked_at: row.revoked_at,
            route_group,
            route_group_status,
        })
    }
}

async fn load_locked_active_user(
    mut transaction: PgTransaction,
    user_id: Uuid,
) -> Result<Option<User>, LlmError> {
    let user = fetch_user(&mut *transaction, user_id, false)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
    if let Some(user) = user.filter(|user| user.status == UserStatus::Active) {
        transaction
            .commit()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(Some(user))
    } else {
        transaction
            .rollback()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(None)
    }
}

#[async_trait]
impl DataPlaneIdentityStore for PostgresStore {
    async fn api_key_user(
        &self,
        token_hash: [u8; 32],
    ) -> Result<Option<AuthenticatedApiKey>, LlmError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        // Hold row-share locks until User is loaded so concurrent user/tenant
        // disable or API-key policy changes serialize with this check.
        let row = sqlx::query_as::<_, (Uuid, Uuid, Option<Uuid>)>(
            "SELECT key.id, key.user_id, key.route_group_id
             FROM user_api_keys key
             JOIN users u ON u.id = key.user_id
             JOIN tenants tenant ON tenant.id = u.tenant_id
             WHERE key.token_hash = $1
               AND key.revoked_at IS NULL
               AND (key.expires_at IS NULL OR key.expires_at > now())
               AND u.status = 'active'
               AND tenant.status = 'active'
               AND (u.api_keys_enabled OR tenant.api_keys_enabled)
             FOR SHARE OF u, tenant",
        )
        .bind(token_hash.as_slice())
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let Some((key_id, user_id, route_group_id)) = row else {
            transaction
                .rollback()
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
            return Ok(None);
        };
        let Some(user) = load_locked_active_user(transaction, user_id).await? else {
            return Ok(None);
        };
        Ok(Some(AuthenticatedApiKey {
            id: key_id,
            route_group_id,
            user,
        }))
    }

    async fn oidc_user(&self, issuer: &str, subject: &str) -> Result<Option<User>, LlmError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|_| LlmError::StoreUnavailable)?;
        let user_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT u.id
             FROM users u
             JOIN tenants tenant ON tenant.id = u.tenant_id
             WHERE u.issuer = $1
               AND u.subject = $2
               AND u.status = 'active'
               AND tenant.status = 'active'
             FOR SHARE OF u, tenant",
        )
        .bind(issuer)
        .bind(subject)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        let Some(user_id) = user_id else {
            transaction
                .rollback()
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
            return Ok(None);
        };
        load_locked_active_user(transaction, user_id).await
    }

    async fn touch_api_key(&self, key_id: Uuid, at: OffsetDateTime) -> Result<(), LlmError> {
        sqlx::query(
            "UPDATE user_api_keys AS key
             SET last_used_at = GREATEST(COALESCE(key.last_used_at, $2), $2)
             FROM users AS u
             JOIN tenants AS tenant ON tenant.id = u.tenant_id
             WHERE key.id = $1
               AND key.user_id = u.id
               AND key.revoked_at IS NULL
               AND u.status = 'active'
               AND tenant.status = 'active'",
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
        sqlx::query_as::<_, ApiKeyRow>(LIST_API_KEYS_SQL)
            .bind(user_id)
            .fetch_all(&self.pool)
            .await
            .map_err(|_| LlmError::StoreUnavailable)?
            .into_iter()
            .map(ApiKeyView::try_from)
            .collect()
    }

    async fn available_route_groups(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<ApiKeyRouteGroupView>, LlmError> {
        let rows = sqlx::query_as::<_, (Uuid, String)>(
            "SELECT group_row.id, group_row.name
             FROM \"groups\" group_row
             JOIN user_group_memberships ugm ON ugm.group_id = group_row.id
             JOIN users u ON u.id = ugm.user_id
             JOIN tenants tenant ON tenant.id = u.tenant_id
             WHERE ugm.user_id = $1
               AND group_row.tenant_id = u.tenant_id
               AND u.status = 'active'
               AND tenant.status = 'active'
             ORDER BY group_row.name, group_row.id",
        )
        .bind(user_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?;
        Ok(rows
            .into_iter()
            .map(|(id, name)| ApiKeyRouteGroupView { id, name })
            .collect())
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
             WHERE u.id = $1 AND u.status = 'active' AND tenant.status = 'active'
             FOR UPDATE OF u, tenant",
        )
        .bind(key.user_id)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|_| LlmError::StoreUnavailable)?
        .ok_or(LlmError::NotFound)?;
        if !enabled {
            return Err(LlmError::ApiKeyCreationDisabled);
        }
        let route_group = match key.route_group_id {
            Some(group_id) => {
                let name = sqlx::query_scalar::<_, String>(
                    "SELECT group_row.name
                     FROM \"groups\" group_row
                     JOIN user_group_memberships ugm ON ugm.group_id = group_row.id
                     JOIN users u ON u.id = ugm.user_id
                     WHERE group_row.id = $1
                       AND ugm.user_id = $2
                       AND group_row.tenant_id = u.tenant_id",
                )
                .bind(group_id)
                .bind(key.user_id)
                .fetch_optional(&mut *transaction)
                .await
                .map_err(|_| LlmError::StoreUnavailable)?
                .ok_or(LlmError::Forbidden)?;
                Some(ApiKeyRouteGroupView { id: group_id, name })
            }
            None => None,
        };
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
        let id = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO user_api_keys (
                user_id, label, prefix, token_hash, created_at, expires_at, route_group_id
             ) VALUES ($1, $2, $3, $4, $5, $6, $7)
             RETURNING id",
        )
        .bind(key.user_id)
        .bind(&key.label)
        .bind(&key.prefix)
        .bind(key.token_hash.as_slice())
        .bind(key.created_at)
        .bind(key.expires_at)
        .bind(key.route_group_id)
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
        let route_group_status = match route_group.as_ref() {
            Some(group) => {
                let has_grants = sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (
                        SELECT 1 FROM group_model_grants WHERE group_id = $1
                     )",
                )
                .bind(group.id)
                .fetch_one(&mut *transaction)
                .await
                .map_err(|_| LlmError::StoreUnavailable)?;
                Some(if has_grants {
                    ApiKeyRouteGroupStatus::Active
                } else {
                    ApiKeyRouteGroupStatus::NoModelGrants
                })
            }
            None => None,
        };
        let metadata = ApiKeyView {
            id,
            label: key.label,
            prefix: key.prefix,
            created_at: key.created_at,
            expires_at: key.expires_at,
            last_used_at: None,
            revoked_at: None,
            route_group,
            route_group_status,
        };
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
                    (
                        "route_group_id".to_owned(),
                        metadata
                            .route_group
                            .as_ref()
                            .map_or(serde_json::Value::Null, |group| group.id.to_string().into()),
                    ),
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use async_trait::async_trait;
    use sha2::{Digest as _, Sha256};
    use sqlx::{PgPool, postgres::PgPoolOptions};
    use time::Duration;

    use super::*;
    use crate::{
        application::{
            identity::tenant::TenantStore,
            llm::{
                AccessTokenVerifier, DataPlaneAuthenticator, DataPlaneCredential,
                VerifiedAccessToken,
            },
        },
        domain::identity::UserStatus,
    };

    struct FixedOidcVerifier;

    #[async_trait]
    impl AccessTokenVerifier for FixedOidcVerifier {
        async fn verify(&self, token: &str) -> Result<VerifiedAccessToken, LlmError> {
            if token == "oidc-token" {
                Ok(VerifiedAccessToken {
                    issuer: "test".to_owned(),
                    subject: "other-subject".to_owned(),
                })
            } else {
                Err(LlmError::Unauthenticated)
            }
        }
    }

    fn sample_row() -> ApiKeyRow {
        ApiKeyRow {
            id: Uuid::from_u128(1),
            label: "work".to_owned(),
            prefix: "tq_sk_abcde".to_owned(),
            created_at: OffsetDateTime::now_utc(),
            expires_at: None,
            last_used_at: None,
            revoked_at: None,
            route_group_id: None,
            route_group_name: None,
            route_group_status: None,
        }
    }

    #[test]
    fn api_key_row_maps_group_and_status_consistently() {
        let unbound = ApiKeyView::try_from(sample_row()).expect("unbound row");
        assert!(unbound.route_group.is_none());
        assert_eq!(unbound.route_group_status, None);

        let group_id = Uuid::from_u128(0x4100);
        for (raw, expected) in [
            ("active", ApiKeyRouteGroupStatus::Active),
            (
                "membership_revoked",
                ApiKeyRouteGroupStatus::MembershipRevoked,
            ),
            ("no_model_grants", ApiKeyRouteGroupStatus::NoModelGrants),
        ] {
            let mut row = sample_row();
            row.route_group_id = Some(group_id);
            row.route_group_name = Some("group-a".to_owned());
            row.route_group_status = Some(raw.to_owned());
            let view = ApiKeyView::try_from(row).expect("bound row");
            assert_eq!(
                view.route_group,
                Some(ApiKeyRouteGroupView {
                    id: group_id,
                    name: "group-a".to_owned(),
                })
            );
            assert_eq!(view.route_group_status, Some(expected));
        }

        for broken in [
            (Some(group_id), None, Some("active")),
            (Some(group_id), Some("group-a"), None),
            (None, Some("group-a"), Some("active")),
            (None, None, Some("active")),
            (Some(group_id), Some("group-a"), Some("unexpected")),
        ] {
            let mut row = sample_row();
            row.route_group_id = broken.0;
            row.route_group_name = broken.1.map(str::to_owned);
            row.route_group_status = broken.2.map(str::to_owned);
            assert_eq!(
                ApiKeyView::try_from(row).expect_err("inconsistent group status"),
                LlmError::StoreUnavailable
            );
        }
    }

    struct TestDatabase {
        store: PostgresStore,
        admin: PgPool,
        schema: String,
    }

    impl TestDatabase {
        async fn new() -> Self {
            let url = std::env::var("TIANQI_TEST_DATABASE_URL").expect(
                "TIANQI_TEST_DATABASE_URL must point to an isolated PostgreSQL 18 database",
            );
            let admin = PgPool::connect(&url).await.expect("connect test database");
            let schema = format!("llm_identity_test_{}", Uuid::new_v4().simple());
            // Schema names are generated exclusively from UUID hex digits above.
            sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
                .execute(&admin)
                .await
                .expect("create isolated schema");
            let connection_schema = schema.clone();
            let pool = PgPoolOptions::new()
                .max_connections(4)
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
            let store = PostgresStore::new(pool);
            store.migrate().await.expect("run all migrations");
            Self {
                store,
                admin,
                schema,
            }
        }

        async fn cleanup(self) {
            self.store.pool.close().await;
            // The schema was generated from UUID hex digits in TestDatabase::new.
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP SCHEMA {} CASCADE",
                self.schema
            )))
            .execute(&self.admin)
            .await
            .expect("drop isolated schema");
            self.admin.close().await;
        }
    }

    fn new_key(
        user_id: Uuid,
        label: &str,
        token_hash: [u8; 32],
        created_at: OffsetDateTime,
        route_group_id: Option<Uuid>,
    ) -> NewApiKey {
        NewApiKey {
            user_id,
            label: label.to_owned(),
            prefix: format!("tq_sk_test{:02}", token_hash[0]),
            token_hash,
            created_at,
            expires_at: None,
            request_id: format!("request-{label}"),
            route_group_id,
        }
    }

    async fn insert_user(pool: &PgPool, tenant_id: Uuid, subject: &str) -> Uuid {
        sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO users (
                tenant_id, issuer, subject, display_name, source, status,
                api_keys_enabled, created_at, updated_at
             ) VALUES ($1, 'test', $2, 'Test User', 'test', 'active', true, NOW(), NOW())
             RETURNING id",
        )
        .bind(tenant_id)
        .bind(subject)
        .fetch_one(pool)
        .await
        .expect("insert test user")
    }

    async fn insert_group(pool: &PgPool, tenant_id: Uuid, name: &str) -> Uuid {
        sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO \"groups\" (tenant_id, name, created_at)
             VALUES ($1, $2, NOW()) RETURNING id",
        )
        .bind(tenant_id)
        .bind(name)
        .fetch_one(pool)
        .await
        .expect("insert test group")
    }

    async fn add_membership(pool: &PgPool, user_id: Uuid, group_id: Uuid) {
        sqlx::query(
            "INSERT INTO user_group_memberships (user_id, group_id, created_at)
             VALUES ($1, $2, NOW())",
        )
        .bind(user_id)
        .bind(group_id)
        .execute(pool)
        .await
        .expect("insert membership");
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn postgres_api_key_route_groups_status_auth_and_audit() {
        let database = TestDatabase::new().await;
        let pool = &database.store.pool;
        let default_tenant =
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM tenants WHERE slug = 'default'")
                .fetch_one(pool)
                .await
                .expect("default tenant");
        let other_tenant = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO tenants (id, slug, name, created_at) VALUES ($1, 'other', 'other', NOW())",
        )
        .bind(other_tenant)
        .execute(pool)
        .await
        .expect("insert second tenant");

        let user_id = insert_user(pool, default_tenant, "owner-subject").await;
        let other_user_id = insert_user(pool, other_tenant, "other-subject").await;
        let alpha_id = insert_group(pool, default_tenant, "alpha").await;
        let beta_id = insert_group(pool, default_tenant, "beta").await;
        let zeta_id = insert_group(pool, default_tenant, "zeta").await;
        let unjoined_id = insert_group(pool, default_tenant, "unjoined").await;
        let other_group_id = insert_group(pool, other_tenant, "other-group").await;

        add_membership(pool, user_id, alpha_id).await;
        add_membership(pool, user_id, beta_id).await;
        add_membership(pool, user_id, zeta_id).await;
        add_membership(pool, other_user_id, other_group_id).await;

        let model_one = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO assets (tenant_id, kind, name) VALUES ($1, 'model', 'model-one') RETURNING id",
        )
        .bind(default_tenant)
        .fetch_one(pool)
        .await
        .expect("insert first model asset");
        let model_two = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO assets (tenant_id, kind, name) VALUES ($1, 'model', 'model-two') RETURNING id",
        )
        .bind(default_tenant)
        .fetch_one(pool)
        .await
        .expect("insert second model asset");
        for (group_id, model_id) in [
            (alpha_id, model_one),
            (alpha_id, model_two),
            (zeta_id, model_one),
        ] {
            sqlx::query(
                "INSERT INTO group_model_grants (group_id, model_asset_id, created_at)
                 VALUES ($1, $2, NOW())",
            )
            .bind(group_id)
            .bind(model_id)
            .execute(pool)
            .await
            .expect("insert group model grant");
        }

        let available = database
            .store
            .available_route_groups(user_id)
            .await
            .expect("available groups");
        assert_eq!(
            available
                .iter()
                .map(|group| (group.id, group.name.as_str()))
                .collect::<Vec<_>>(),
            vec![(alpha_id, "alpha"), (beta_id, "beta"), (zeta_id, "zeta")]
        );
        assert!(
            database
                .store
                .available_route_groups(Uuid::new_v4())
                .await
                .expect("unknown user groups")
                .is_empty()
        );

        let base_time = OffsetDateTime::now_utc() - Duration::hours(1);
        let unbound = database
            .store
            .create_api_key(new_key(user_id, "unbound-key", [1; 32], base_time, None))
            .await
            .expect("create unbound key");
        assert!(unbound.route_group.is_none());
        assert_eq!(unbound.route_group_status, None);

        let alpha_key = database
            .store
            .create_api_key(new_key(
                user_id,
                "alpha-key",
                [2; 32],
                base_time + Duration::seconds(1),
                Some(alpha_id),
            ))
            .await
            .expect("create alpha key despite multiple grants");
        assert_eq!(
            alpha_key.route_group,
            Some(ApiKeyRouteGroupView {
                id: alpha_id,
                name: "alpha".to_owned()
            })
        );
        assert_eq!(
            alpha_key.route_group_status,
            Some(ApiKeyRouteGroupStatus::Active)
        );

        let beta_key = database
            .store
            .create_api_key(new_key(
                user_id,
                "beta-key",
                [3; 32],
                base_time + Duration::seconds(2),
                Some(beta_id),
            ))
            .await
            .expect("create key for group without grants");
        assert_eq!(
            beta_key.route_group_status,
            Some(ApiKeyRouteGroupStatus::NoModelGrants)
        );
        assert_eq!(
            beta_key.route_group.as_ref().map(|group| group.id),
            Some(beta_id)
        );

        let zeta_key = database
            .store
            .create_api_key(new_key(
                user_id,
                "zeta-key",
                [4; 32],
                base_time + Duration::seconds(3),
                Some(zeta_id),
            ))
            .await
            .expect("create zeta key while still a member");
        assert_eq!(
            zeta_key.route_group_status,
            Some(ApiKeyRouteGroupStatus::Active)
        );

        assert_eq!(
            sqlx::query_scalar::<_, Option<Uuid>>(
                "SELECT route_group_id FROM user_api_keys WHERE id = $1"
            )
            .bind(alpha_key.id)
            .fetch_one(pool)
            .await
            .expect("persisted alpha route group"),
            Some(alpha_id)
        );
        assert_eq!(
            sqlx::query_scalar::<_, Option<Uuid>>(
                "SELECT route_group_id FROM user_api_keys WHERE id = $1"
            )
            .bind(unbound.id)
            .fetch_one(pool)
            .await
            .expect("unbound route_group_id column"),
            None
        );

        let authenticated_alpha = database
            .store
            .api_key_user([2; 32])
            .await
            .expect("authenticate alpha key")
            .expect("alpha key found");
        assert_eq!(authenticated_alpha.id, alpha_key.id);
        assert_eq!(authenticated_alpha.route_group_id, Some(alpha_id));
        assert_eq!(authenticated_alpha.user.id, user_id);
        let authenticated_unbound = database
            .store
            .api_key_user([1; 32])
            .await
            .expect("authenticate unbound key")
            .expect("unbound key found");
        assert_eq!(authenticated_unbound.id, unbound.id);
        assert_eq!(authenticated_unbound.route_group_id, None);
        assert!(
            database
                .store
                .api_key_user([9; 32])
                .await
                .expect("unknown token hash")
                .is_none()
        );

        let keys_before = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM user_api_keys")
            .fetch_one(pool)
            .await
            .expect("count keys before forbidden creates");
        let audits_before = sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM audit_events WHERE event_type = 'data_plane.api_key.create'",
        )
        .fetch_one(pool)
        .await
        .expect("count create audits before forbidden creates");
        for (owner, group) in [
            (user_id, unjoined_id),
            (user_id, other_group_id),
            (user_id, Uuid::new_v4()),
            (other_user_id, alpha_id),
        ] {
            let error = database
                .store
                .create_api_key(new_key(
                    owner,
                    "forbidden-key",
                    [8; 32],
                    base_time + Duration::seconds(10),
                    Some(group),
                ))
                .await
                .expect_err("non-member route group must be forbidden");
            assert_eq!(error, LlmError::Forbidden);
        }
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM user_api_keys")
                .fetch_one(pool)
                .await
                .expect("count keys after forbidden creates"),
            keys_before
        );
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM audit_events WHERE event_type = 'data_plane.api_key.create'",
            )
            .fetch_one(pool)
            .await
            .expect("count create audits after forbidden creates"),
            audits_before
        );

        sqlx::query("DELETE FROM user_group_memberships WHERE user_id = $1 AND group_id = $2")
            .bind(user_id)
            .bind(zeta_id)
            .execute(pool)
            .await
            .expect("remove zeta membership");

        let listed = database
            .store
            .list_api_keys(user_id)
            .await
            .expect("list API keys");
        assert_eq!(listed.len(), 4, "grant rows must not duplicate key rows");
        assert_eq!(
            listed
                .iter()
                .map(|key| key.label.as_str())
                .collect::<Vec<_>>(),
            vec!["zeta-key", "beta-key", "alpha-key", "unbound-key"]
        );
        assert_eq!(
            listed[0].route_group_status,
            Some(ApiKeyRouteGroupStatus::MembershipRevoked)
        );
        assert_eq!(
            listed[0].route_group,
            Some(ApiKeyRouteGroupView {
                id: zeta_id,
                name: "zeta".to_owned()
            })
        );
        assert_eq!(
            listed[1].route_group_status,
            Some(ApiKeyRouteGroupStatus::NoModelGrants)
        );
        assert_eq!(
            listed[1]
                .route_group
                .as_ref()
                .map(|group| group.name.as_str()),
            Some("beta")
        );
        assert_eq!(
            listed[2].route_group_status,
            Some(ApiKeyRouteGroupStatus::Active)
        );
        assert!(listed[3].route_group.is_none() && listed[3].route_group_status.is_none());

        let remaining_groups = database
            .store
            .available_route_groups(user_id)
            .await
            .expect("available groups after membership removal");
        assert_eq!(
            remaining_groups
                .iter()
                .map(|group| group.name.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "beta"]
        );

        let audit_details: Vec<String> = sqlx::query_scalar(
            "SELECT details::text FROM audit_events
             WHERE event_type = 'data_plane.api_key.create' AND subject_user_id = $1",
        )
        .bind(user_id)
        .fetch_all(pool)
        .await
        .expect("query create audit details");
        assert_eq!(audit_details.len(), 4);
        for raw in &audit_details {
            let value: serde_json::Value =
                serde_json::from_str(raw).expect("structured audit details JSON");
            let object = value.as_object().expect("audit details object");
            assert_eq!(object.len(), 4);
            for field in ["api_key_id", "label", "prefix", "route_group_id"] {
                assert!(object.contains_key(field), "missing audit field {field}");
            }
            assert!(!raw.contains("\"secret\""));
            assert!(!raw.contains("token_hash"));
            match value["label"].as_str().expect("audit label") {
                "alpha-key" => assert_eq!(value["route_group_id"], alpha_id.to_string()),
                "beta-key" => assert_eq!(value["route_group_id"], beta_id.to_string()),
                "zeta-key" => assert_eq!(value["route_group_id"], zeta_id.to_string()),
                "unbound-key" => assert!(value["route_group_id"].is_null()),
                other => panic!("unexpected audit label {other}"),
            }
        }

        assert!(
            database
                .store
                .revoke_api_key(user_id, alpha_key.id, "request-revoke-alpha".to_owned())
                .await
                .expect("revoke alpha key")
        );
        assert!(
            database
                .store
                .api_key_user([2; 32])
                .await
                .expect("authenticate revoked key")
                .is_none()
        );
        sqlx::query("UPDATE users SET api_keys_enabled = false WHERE id = $1")
            .bind(user_id)
            .execute(pool)
            .await
            .expect("disable user API keys");
        assert!(
            database
                .store
                .api_key_user([3; 32])
                .await
                .expect("authenticate policy-disabled key")
                .is_none()
        );

        database.cleanup().await;
    }

    #[tokio::test]
    #[ignore = "requires an isolated PostgreSQL 18 TIANQI_TEST_DATABASE_URL"]
    async fn postgres_data_plane_credentials_and_key_writes_enforce_tenant_status_and_group_tenant()
    {
        let database = TestDatabase::new().await;
        let pool = &database.store.pool;
        let default_tenant =
            sqlx::query_scalar::<_, Uuid>("SELECT id FROM tenants WHERE slug = 'default'")
                .fetch_one(pool)
                .await
                .expect("default tenant");
        let other_tenant = sqlx::query_scalar::<_, Uuid>(
            "INSERT INTO tenants (slug, name, created_at)
             VALUES ('tenant-b', 'tenant-b', NOW()) RETURNING id",
        )
        .fetch_one(pool)
        .await
        .expect("insert second tenant");
        let admin_id = insert_user(pool, default_tenant, "default-admin").await;
        sqlx::query(
            "INSERT INTO user_roles (user_id, role, created_at)
             VALUES ($1, 'platform_admin', NOW())",
        )
        .bind(admin_id)
        .execute(pool)
        .await
        .expect("grant default admin");

        let user_id = insert_user(pool, other_tenant, "other-subject").await;
        let own_group = insert_group(pool, other_tenant, "own-group").await;
        let foreign_group = insert_group(pool, default_tenant, "foreign-group").await;
        add_membership(pool, user_id, own_group).await;
        // Simulate a dirty cross-tenant membership row to prove queries do not
        // trust membership alone without group/user tenant equality.
        add_membership(pool, user_id, foreign_group).await;

        let available = database
            .store
            .available_route_groups(user_id)
            .await
            .expect("available route groups");
        assert_eq!(
            available.iter().map(|group| group.id).collect::<Vec<_>>(),
            vec![own_group]
        );

        let secret = format!("tq_sk_{}", "k".repeat(43));
        let token_hash: [u8; 32] = Sha256::digest(secret.as_bytes()).into();
        let key = database
            .store
            .create_api_key(NewApiKey {
                user_id,
                label: "own-key".to_owned(),
                prefix: secret.chars().take(12).collect(),
                token_hash,
                created_at: OffsetDateTime::now_utc(),
                expires_at: None,
                request_id: "req-own-key".to_owned(),
                route_group_id: Some(own_group),
            })
            .await
            .expect("create key in own group");

        let foreign_key = database
            .store
            .create_api_key(NewApiKey {
                user_id,
                label: "foreign-key".to_owned(),
                prefix: "tq_sk_foreign".to_owned(),
                token_hash: [81_u8; 32],
                created_at: OffsetDateTime::now_utc(),
                expires_at: None,
                request_id: "req-foreign-key".to_owned(),
                route_group_id: Some(foreign_group),
            })
            .await;
        assert!(matches!(foreign_key, Err(LlmError::Forbidden)));

        let authenticator = DataPlaneAuthenticator::new(
            Arc::new(FixedOidcVerifier),
            Arc::new(PostgresStore::new(pool.clone())),
        );
        assert!(
            authenticator
                .authenticate(DataPlaneCredential::ApiKey(secret.clone()))
                .await
                .is_ok()
        );
        assert!(
            authenticator
                .authenticate(DataPlaneCredential::Oidc("oidc-token".to_owned()))
                .await
                .is_ok()
        );

        database
            .store
            .disable_tenant(admin_id, other_tenant, "req-disable-b".to_owned())
            .await
            .expect("disable tenant")
            .expect("tenant exists");

        assert!(
            database
                .store
                .api_key_user(token_hash)
                .await
                .expect("api key auth while disabled")
                .is_none()
        );
        assert!(
            database
                .store
                .oidc_user("test", "other-subject")
                .await
                .expect("oidc auth while disabled")
                .is_none()
        );
        assert!(
            database
                .store
                .available_route_groups(user_id)
                .await
                .expect("route groups while disabled")
                .is_empty()
        );
        assert!(matches!(
            database
                .store
                .create_api_key(new_key(
                    user_id,
                    "while-disabled",
                    [82_u8; 32],
                    OffsetDateTime::now_utc(),
                    None,
                ))
                .await,
            Err(LlmError::NotFound)
        ));
        assert_eq!(
            authenticator
                .authenticate(DataPlaneCredential::ApiKey(secret.clone()))
                .await
                .err(),
            Some(LlmError::Unauthenticated)
        );
        assert_eq!(
            authenticator
                .authenticate(DataPlaneCredential::Oidc("oidc-token".to_owned()))
                .await
                .err(),
            Some(LlmError::Unauthenticated)
        );

        sqlx::query("UPDATE user_api_keys SET last_used_at = NULL WHERE id = $1")
            .bind(key.id)
            .execute(pool)
            .await
            .expect("reset last_used_at");
        database
            .store
            .touch_api_key(key.id, OffsetDateTime::now_utc())
            .await
            .expect("touch disabled key");
        assert_eq!(
            sqlx::query_scalar::<_, Option<OffsetDateTime>>(
                "SELECT last_used_at FROM user_api_keys WHERE id = $1"
            )
            .bind(key.id)
            .fetch_one(pool)
            .await
            .expect("last_used_at after disabled touch"),
            None
        );

        database
            .store
            .enable_tenant(admin_id, other_tenant, "req-enable-b".to_owned())
            .await
            .expect("enable tenant")
            .expect("tenant exists");
        let restored = database
            .store
            .api_key_user(token_hash)
            .await
            .expect("api key after re-enable")
            .expect("unrevoked key works after re-enable");
        assert_eq!(restored.user.status, UserStatus::Active);
        assert_eq!(restored.user.tenant, "tenant-b");
        assert!(
            database
                .store
                .oidc_user("test", "other-subject")
                .await
                .expect("oidc after re-enable")
                .is_some()
        );

        database.cleanup().await;
    }
}
