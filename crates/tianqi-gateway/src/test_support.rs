//! In-memory identity fakes for public HTTP contract tests.
//!
//! This is not wired into the production composition root.

mod assets;
mod llm;
pub(crate) mod mcp;
mod tenants;

#[doc(hidden)]
pub use assets::{
    authenticated_asset_state, authenticated_asset_state_with_tenants, refresh_asset_snapshot,
    snapshot_provider,
};
#[doc(hidden)]
pub use llm::{authenticated_data_plane_state, authenticated_governance_state};
#[doc(hidden)]
pub use mcp::{
    MCP_TEST_SERVICE_NAME, MCP_TEST_TOOL_NAME, authenticated_mcp_admin_state,
    authenticated_mcp_denied_state, authenticated_mcp_state,
};
#[doc(hidden)]
pub use tenants::authenticated_tenant_state;

#[doc(hidden)]
pub const MCP_TEST_GROUP_ID: Uuid = Uuid::from_u128(0x3001);
#[doc(hidden)]
pub const ROUTE_TEST_GROUP_ID: Uuid = Uuid::from_u128(0x3002);

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    application::identity::{
        AuditPage, AuditQuery, AuthSettings, AuthStore, DirectoryStore, IdentityApplicationError,
        LoginAttempt, LoginTransaction, NewLoginAttempt, NewSession, OidcAuthorization,
        OidcProvider, SessionView, UserPage, UserQuery, UserUpdateTransaction, VerifiedIdentity,
    },
    domain::identity::{ManagementRole, User, UserStatus, UserUpdate},
    state::{AppState, HttpAuthSettings},
};

#[doc(hidden)]
pub fn authenticated_state(roles: &[&str]) -> (AppState, String) {
    let roles = roles
        .iter()
        .filter_map(|role| ManagementRole::from_str(role))
        .collect();
    let user = User {
        id: Uuid::from_u128(0x1000),
        issuer: "https://dex.example.test".to_owned(),
        subject: "test-subject".to_owned(),
        email: Some("admin@example.test".to_owned()),
        display_name: "Test Administrator".to_owned(),
        source: "oidc".to_owned(),
        tenant: "default".to_owned(),
        status: UserStatus::Active,
        roles,
        group_ids: Vec::new(),
        groups: vec!["platform".to_owned()],
        last_login_at: Some(OffsetDateTime::now_utc()),
        session_count: 1,
    };
    let store = Arc::new(MemoryStore {
        state: Arc::new(Mutex::new(MemoryState {
            user,
            login_attempts: HashMap::new(),
        })),
    });
    let token = "a".repeat(43);
    let state = AppState::with_identity_services(
        Arc::new(StaticProvider::default()),
        store.clone(),
        store,
        AuthSettings {
            issuer: "https://dex.example.test".to_owned(),
            bootstrap_subject: None,
            idle_timeout: Duration::from_secs(1800),
            absolute_timeout: Duration::from_secs(8 * 60 * 60),
        },
        HttpAuthSettings {
            public_origin: "http://127.0.0.1:8080".to_owned(),
            cookie_secure: false,
            trusted_proxies: Default::default(),
        },
    );
    (state, token)
}

struct MemoryState {
    user: User,
    login_attempts: HashMap<[u8; 32], NewLoginAttempt>,
}

struct MemoryStore {
    state: Arc<Mutex<MemoryState>>,
}

#[derive(Default)]
struct StaticProvider {
    next_attempt: AtomicU64,
}

#[async_trait]
impl OidcProvider for StaticProvider {
    fn authorization_request(&self) -> Result<OidcAuthorization, IdentityApplicationError> {
        let attempt = self.next_attempt.fetch_add(1, Ordering::Relaxed) + 1;
        Ok(OidcAuthorization {
            url: format!("https://dex.example.test/authorize?client_id=test&attempt={attempt}"),
            state: format!("test-state-{attempt}"),
            nonce: format!("test-nonce-{attempt}"),
            pkce_verifier: "test-verifier".to_owned(),
        })
    }

    async fn exchange_code(
        &self,
        code: String,
        pkce_verifier: String,
        nonce: String,
    ) -> Result<VerifiedIdentity, IdentityApplicationError> {
        if code != "valid-code"
            || pkce_verifier != "test-verifier"
            || !nonce.starts_with("test-nonce-")
        {
            return Err(IdentityApplicationError::LoginFailed);
        }
        Ok(VerifiedIdentity {
            issuer: "https://dex.example.test".to_owned(),
            subject: "test-subject".to_owned(),
            email: Some("admin@example.test".to_owned()),
            display_name: "Test Administrator".to_owned(),
            groups: vec!["platform".to_owned()],
        })
    }
}

#[async_trait]
impl AuthStore for MemoryStore {
    async fn create_login_attempt(
        &self,
        attempt: NewLoginAttempt,
    ) -> Result<(), IdentityApplicationError> {
        self.state
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?
            .login_attempts
            .insert(attempt.state_hash, attempt);
        Ok(())
    }

    async fn consume_login_attempt(
        &self,
        state_hash: [u8; 32],
        browser_hash: [u8; 32],
        now: OffsetDateTime,
    ) -> Result<Option<LoginAttempt>, IdentityApplicationError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let matches = state
            .login_attempts
            .get(&state_hash)
            .is_some_and(|attempt| {
                attempt.browser_hash == browser_hash && attempt.expires_at > now
            });
        if !matches {
            return Ok(None);
        }
        Ok(state
            .login_attempts
            .remove(&state_hash)
            .map(|attempt| LoginAttempt {
                nonce: attempt.nonce,
                pkce_verifier: attempt.pkce_verifier,
                return_to: attempt.return_to,
            }))
    }

    async fn begin_login(&self) -> Result<Box<dyn LoginTransaction>, IdentityApplicationError> {
        Ok(Box::new(MemoryLogin {
            store: self.state.clone(),
        }))
    }

    async fn authenticate(
        &self,
        _token_hash: [u8; 32],
        _idle_timeout: Duration,
        now: OffsetDateTime,
    ) -> Result<Option<SessionView>, IdentityApplicationError> {
        let state = self
            .state
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        if state.user.session_count == 0 || state.user.status == UserStatus::Disabled {
            return Ok(None);
        }
        Ok(Some(SessionView {
            user: state.user.clone(),
            expires_at: now + Duration::from_secs(1800),
        }))
    }

    async fn logout(
        &self,
        _token_hash: [u8; 32],
        _request_id: String,
    ) -> Result<Option<User>, IdentityApplicationError> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        state.user.session_count = 0;
        Ok(Some(state.user.clone()))
    }

    async fn record_login_failure(
        &self,
        _request_id: String,
        _reason: &'static str,
    ) -> Result<(), IdentityApplicationError> {
        Ok(())
    }
}

struct MemoryLogin {
    store: Arc<Mutex<MemoryState>>,
}

#[async_trait]
impl LoginTransaction for MemoryLogin {
    async fn active_platform_admin_count(&mut self) -> Result<u64, IdentityApplicationError> {
        let state = self
            .store
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        Ok(u64::from(
            state.user.status == UserStatus::Active
                && state.user.roles.contains(&ManagementRole::PlatformAdmin),
        ))
    }

    async fn sync_identity(
        &mut self,
        _identity: &VerifiedIdentity,
        bootstrap_administrator: bool,
        _request_id: String,
    ) -> Result<User, IdentityApplicationError> {
        let mut state = self
            .store
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        if bootstrap_administrator {
            state.user.roles.insert(ManagementRole::PlatformAdmin);
        }
        Ok(state.user.clone())
    }

    async fn create_session(
        &mut self,
        user_id: Uuid,
        session: NewSession,
        _previous_token_hash: Option<[u8; 32]>,
    ) -> Result<(), IdentityApplicationError> {
        let mut state = self
            .store
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        if state.user.id != user_id {
            return Err(IdentityApplicationError::UserNotFound);
        }
        state.user.last_login_at = Some(session.created_at);
        state.user.session_count = state.user.session_count.saturating_add(1);
        Ok(())
    }

    async fn record_login_result(
        &mut self,
        _user_id: Uuid,
        _request_id: String,
        _success: bool,
    ) -> Result<(), IdentityApplicationError> {
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), IdentityApplicationError> {
        Ok(())
    }
}

#[async_trait]
impl DirectoryStore for MemoryStore {
    async fn list_users(&self, query: UserQuery) -> Result<UserPage, IdentityApplicationError> {
        let state = self
            .state
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        let matches = query.status == Some(state.user.status) || query.status.is_none();
        let items = if matches {
            vec![state.user.clone()]
        } else {
            Vec::new()
        };
        Ok(UserPage {
            total: u64::try_from(items.len()).unwrap_or(u64::MAX),
            items,
            page: query.page,
            page_size: query.page_size,
        })
    }

    async fn user_detail(
        &self,
        user_id: Uuid,
    ) -> Result<
        Option<(User, Vec<crate::application::identity::AuditEvent>)>,
        IdentityApplicationError,
    > {
        let state = self
            .state
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        Ok((state.user.id == user_id).then(|| (state.user.clone(), Vec::new())))
    }

    async fn begin_user_update(
        &self,
        user_id: Uuid,
    ) -> Result<Box<dyn UserUpdateTransaction>, IdentityApplicationError> {
        Ok(Box::new(MemoryUpdate {
            store: self.state.clone(),
            user_id,
        }))
    }

    async fn record_update_failure(
        &self,
        _actor_user_id: Uuid,
        _target_user_id: Uuid,
        _update: UserUpdate,
        _request_id: String,
        _reason: &'static str,
    ) -> Result<(), IdentityApplicationError> {
        Ok(())
    }

    async fn list_audit_events(
        &self,
        query: AuditQuery,
    ) -> Result<AuditPage, IdentityApplicationError> {
        Ok(AuditPage {
            items: Vec::new(),
            page: query.page,
            page_size: query.page_size,
            total: 0,
        })
    }
}

struct MemoryUpdate {
    store: Arc<Mutex<MemoryState>>,
    user_id: Uuid,
}

#[async_trait]
impl UserUpdateTransaction for MemoryUpdate {
    async fn target_user(&mut self) -> Result<Option<User>, IdentityApplicationError> {
        let state = self
            .store
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        Ok((state.user.id == self.user_id).then(|| state.user.clone()))
    }

    async fn active_platform_admin_count(&mut self) -> Result<u64, IdentityApplicationError> {
        let state = self
            .store
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        Ok(u64::from(
            state.user.status == UserStatus::Active
                && state.user.roles.contains(&ManagementRole::PlatformAdmin),
        ))
    }

    async fn apply(
        &mut self,
        _actor_user_id: Uuid,
        target_user_id: Uuid,
        update: UserUpdate,
        _request_id: String,
    ) -> Result<User, IdentityApplicationError> {
        let mut state = self
            .store
            .lock()
            .map_err(|_| IdentityApplicationError::StoreUnavailable)?;
        if state.user.id != target_user_id {
            return Err(IdentityApplicationError::UserNotFound);
        }
        match update {
            UserUpdate::SetStatus(status) => {
                state.user.status = status;
                if status == UserStatus::Disabled {
                    state.user.session_count = 0;
                }
            }
            UserUpdate::SetRoles(roles) => {
                if state.user.roles != roles {
                    state.user.roles = roles;
                    state.user.session_count = 0;
                }
            }
        }
        Ok(state.user.clone())
    }

    async fn commit(self: Box<Self>) -> Result<(), IdentityApplicationError> {
        Ok(())
    }
}
