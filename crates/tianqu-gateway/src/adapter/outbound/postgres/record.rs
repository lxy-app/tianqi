use std::collections::{BTreeMap, BTreeSet};

use sqlx::FromRow;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    application::identity::{AuditEvent, IdentityApplicationError},
    domain::identity::{ManagementRole, User, UserStatus},
};

#[derive(FromRow)]
pub(super) struct UserRow {
    pub(super) id: Uuid,
    pub(super) issuer: String,
    pub(super) subject: String,
    pub(super) email: Option<String>,
    pub(super) display_name: String,
    pub(super) source: String,
    pub(super) tenant: String,
    pub(super) status: String,
    pub(super) roles: Vec<String>,
    pub(super) group_ids: Vec<Uuid>,
    pub(super) groups: Vec<String>,
    pub(super) last_login_at: Option<OffsetDateTime>,
    pub(super) session_count: i64,
}

impl TryFrom<UserRow> for User {
    type Error = IdentityApplicationError;

    fn try_from(row: UserRow) -> Result<Self, Self::Error> {
        let status = match row.status.as_str() {
            "active" => UserStatus::Active,
            "disabled" => UserStatus::Disabled,
            _ => return Err(IdentityApplicationError::StoreUnavailable),
        };
        let roles = row
            .roles
            .into_iter()
            .map(|role| {
                ManagementRole::from_str(&role).ok_or(IdentityApplicationError::StoreUnavailable)
            })
            .collect::<Result<BTreeSet<_>, _>>()?;
        let session_count = u64::try_from(row.session_count)
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;

        Ok(Self {
            id: row.id,
            issuer: row.issuer,
            subject: row.subject,
            email: row.email,
            display_name: row.display_name,
            source: row.source,
            tenant: row.tenant,
            status,
            roles,
            group_ids: row.group_ids,
            groups: row.groups,
            last_login_at: row.last_login_at,
            session_count,
        })
    }
}

#[derive(FromRow)]
pub(super) struct AuditRow {
    pub(super) id: Uuid,
    pub(super) event_type: String,
    pub(super) actor_user_id: Option<Uuid>,
    pub(super) subject_user_id: Option<Uuid>,
    pub(super) result: String,
    pub(super) request_id: String,
    pub(super) occurred_at: OffsetDateTime,
    pub(super) details: String,
}

impl TryFrom<AuditRow> for AuditEvent {
    type Error = IdentityApplicationError;

    fn try_from(row: AuditRow) -> Result<Self, Self::Error> {
        let details = serde_json::from_str::<BTreeMap<String, serde_json::Value>>(&row.details)
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;

        Ok(Self {
            id: row.id,
            event_type: row.event_type,
            actor_user_id: row.actor_user_id,
            subject_user_id: row.subject_user_id,
            result: row.result,
            request_id: row.request_id,
            occurred_at: row.occurred_at,
            details,
        })
    }
}
