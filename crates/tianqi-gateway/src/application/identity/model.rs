use std::collections::BTreeMap;

use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::identity::{User, UserStatus};

pub(crate) struct OidcAuthorization {
    pub(crate) url: String,
    pub(crate) state: String,
    pub(crate) nonce: String,
    pub(crate) pkce_verifier: String,
}

#[derive(Clone, Debug)]
pub(crate) struct NewLoginAttempt {
    pub(crate) state_hash: [u8; 32],
    pub(crate) browser_hash: [u8; 32],
    pub(crate) nonce: String,
    pub(crate) pkce_verifier: String,
    pub(crate) return_to: String,
    pub(crate) expires_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub(crate) struct LoginAttempt {
    pub(crate) nonce: String,
    pub(crate) pkce_verifier: String,
    pub(crate) return_to: String,
}

#[derive(Clone, Debug)]
pub(crate) struct NewSession {
    pub(crate) token_hash: [u8; 32],
    pub(crate) created_at: OffsetDateTime,
    pub(crate) idle_expires_at: OffsetDateTime,
    pub(crate) absolute_expires_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct VerifiedIdentity {
    pub(crate) issuer: String,
    pub(crate) subject: String,
    pub(crate) email: Option<String>,
    pub(crate) display_name: String,
    pub(crate) groups: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct SessionView {
    pub(crate) user: User,
    pub(crate) expires_at: OffsetDateTime,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct UserQuery {
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) query: Option<String>,
    pub(crate) status: Option<UserStatus>,
    pub(crate) tenant_id: Option<Uuid>,
}

#[derive(Clone, Debug)]
pub(crate) struct UserPage {
    pub(crate) items: Vec<User>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) total: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AuditQuery {
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) user_id: Option<Uuid>,
    pub(crate) actor_id: Option<Uuid>,
    pub(crate) tenant_id: Option<Uuid>,
    pub(crate) from: Option<OffsetDateTime>,
    pub(crate) to: Option<OffsetDateTime>,
}

#[derive(Clone, Debug)]
pub(crate) struct AuditEvent {
    pub(crate) id: Uuid,
    pub(crate) event_type: String,
    pub(crate) actor_user_id: Option<Uuid>,
    pub(crate) subject_user_id: Option<Uuid>,
    pub(crate) result: String,
    pub(crate) request_id: String,
    pub(crate) occurred_at: OffsetDateTime,
    pub(crate) details: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug)]
pub(crate) struct AuditPage {
    pub(crate) items: Vec<AuditEvent>,
    pub(crate) page: u64,
    pub(crate) page_size: u64,
    pub(crate) total: u64,
}
