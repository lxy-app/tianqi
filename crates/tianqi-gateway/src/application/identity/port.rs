use std::time::Duration;

use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    AuditEvent, AuditPage, AuditQuery, IdentityApplicationError, LoginAttempt, NewLoginAttempt,
    NewSession, OidcAuthorization, SessionView, UserPage, UserQuery, VerifiedIdentity,
};
use crate::domain::identity::{User, UserUpdate};

#[async_trait]
pub(crate) trait OidcProvider: Send + Sync {
    fn authorization_request(&self) -> Result<OidcAuthorization, IdentityApplicationError>;

    async fn exchange_code(
        &self,
        code: String,
        pkce_verifier: String,
        nonce: String,
    ) -> Result<VerifiedIdentity, IdentityApplicationError>;
}

#[async_trait]
pub(crate) trait AuthStore: Send + Sync {
    async fn create_login_attempt(
        &self,
        attempt: NewLoginAttempt,
    ) -> Result<(), IdentityApplicationError>;

    async fn consume_login_attempt(
        &self,
        state_hash: [u8; 32],
        browser_hash: [u8; 32],
        now: OffsetDateTime,
    ) -> Result<Option<LoginAttempt>, IdentityApplicationError>;

    async fn begin_login(&self) -> Result<Box<dyn LoginTransaction>, IdentityApplicationError>;

    async fn authenticate(
        &self,
        token_hash: [u8; 32],
        idle_timeout: Duration,
        now: OffsetDateTime,
    ) -> Result<Option<SessionView>, IdentityApplicationError>;

    async fn logout(
        &self,
        token_hash: [u8; 32],
        request_id: String,
    ) -> Result<Option<User>, IdentityApplicationError>;

    async fn record_login_failure(
        &self,
        request_id: String,
        reason: &'static str,
    ) -> Result<(), IdentityApplicationError>;
}

#[async_trait]
pub(crate) trait LoginTransaction: Send {
    async fn active_platform_admin_count(&mut self) -> Result<u64, IdentityApplicationError>;

    async fn sync_identity(
        &mut self,
        identity: &VerifiedIdentity,
        bootstrap_administrator: bool,
        request_id: String,
    ) -> Result<User, IdentityApplicationError>;

    async fn create_session(
        &mut self,
        user_id: Uuid,
        session: NewSession,
        previous_token_hash: Option<[u8; 32]>,
    ) -> Result<(), IdentityApplicationError>;

    async fn record_login_result(
        &mut self,
        user_id: Uuid,
        request_id: String,
        success: bool,
    ) -> Result<(), IdentityApplicationError>;

    async fn commit(self: Box<Self>) -> Result<(), IdentityApplicationError>;
}

#[async_trait]
pub(crate) trait DirectoryStore: Send + Sync {
    async fn list_users(&self, query: UserQuery) -> Result<UserPage, IdentityApplicationError>;

    async fn user_detail(
        &self,
        user_id: Uuid,
    ) -> Result<Option<(User, Vec<AuditEvent>)>, IdentityApplicationError>;

    async fn begin_user_update(
        &self,
        user_id: Uuid,
    ) -> Result<Box<dyn UserUpdateTransaction>, IdentityApplicationError>;

    async fn list_audit_events(
        &self,
        query: AuditQuery,
    ) -> Result<AuditPage, IdentityApplicationError>;

    async fn record_update_failure(
        &self,
        actor_user_id: Uuid,
        target_user_id: Uuid,
        update: UserUpdate,
        request_id: String,
        reason: &'static str,
    ) -> Result<(), IdentityApplicationError>;
}

#[async_trait]
pub(crate) trait UserUpdateTransaction: Send {
    async fn target_user(&mut self) -> Result<Option<User>, IdentityApplicationError>;

    async fn active_platform_admin_count(&mut self) -> Result<u64, IdentityApplicationError>;

    async fn apply(
        &mut self,
        actor_user_id: Uuid,
        target_user_id: Uuid,
        update: UserUpdate,
        request_id: String,
    ) -> Result<User, IdentityApplicationError>;

    async fn commit(self: Box<Self>) -> Result<(), IdentityApplicationError>;
}
