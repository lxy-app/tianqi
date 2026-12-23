use std::collections::BTreeMap;

use async_trait::async_trait;
use time::OffsetDateTime;

use super::{NewAuditEvent, PostgresStore, insert_audit_event_for_tenant};
use crate::application::asset::{DiscoveryAudit, DiscoveryAuditStore, DiscoveryError};

#[async_trait]
impl DiscoveryAuditStore for PostgresStore {
    async fn record(&self, audit: DiscoveryAudit) -> Result<(), DiscoveryError> {
        let duration_ms = u64::try_from(audit.duration.as_millis()).unwrap_or(u64::MAX);
        let mut details = BTreeMap::from([
            (
                "actor_user_id".to_owned(),
                audit.context.actor_user_id.to_string().into(),
            ),
            (
                "request_id".to_owned(),
                audit.context.request_id.clone().into(),
            ),
            ("channel_id".to_owned(), audit.channel_id.to_string().into()),
            (
                "protocol".to_owned(),
                audit.protocol.as_str().to_owned().into(),
            ),
            ("duration_ms".to_owned(), duration_ms.into()),
        ]);
        if let Some(count) = audit.item_count {
            details.insert("item_count".to_owned(), count.into());
        }
        if let Some(truncated) = audit.truncated {
            details.insert("truncated".to_owned(), truncated.into());
        }
        let tenant_id = sqlx::query_scalar::<_, uuid::Uuid>(
            "SELECT tenant_id FROM assets WHERE id = $1 AND kind = 'channel'",
        )
        .bind(audit.channel_id)
        .fetch_optional(&self.pool)
        .await
        .map_err(|_| DiscoveryError::StoreUnavailable)?
        .ok_or(DiscoveryError::StoreUnavailable)?;
        insert_audit_event_for_tenant(
            &self.pool,
            NewAuditEvent {
                event_type: "channel.model_discovery",
                actor_user_id: Some(audit.context.actor_user_id),
                subject_user_id: None,
                result: audit.result,
                request_id: audit.context.request_id,
                occurred_at: OffsetDateTime::now_utc(),
                details,
            },
            tenant_id,
        )
        .await
        .map_err(|_| DiscoveryError::StoreUnavailable)
    }
}
