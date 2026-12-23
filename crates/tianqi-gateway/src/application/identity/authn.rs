use std::{sync::Arc, time::Duration};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::RngCore;
use sha2::{Digest, Sha256};
use time::OffsetDateTime;

use super::{
    AuthStore, IdentityApplicationError, NewLoginAttempt, NewSession, OidcProvider, SessionView,
};

const SESSION_TOKEN_BYTES: usize = 32;
const LOGIN_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Clone)]
pub(crate) struct AuthSettings {
    pub(crate) issuer: String,
    pub(crate) bootstrap_subject: Option<String>,
    pub(crate) idle_timeout: Duration,
    pub(crate) absolute_timeout: Duration,
}

pub(crate) struct SessionToken(String);

impl SessionToken {
    pub(crate) fn from_cookie(value: &str) -> Option<Self> {
        (value.len() == 43 && value.bytes().all(is_url_safe_byte)).then(|| Self(value.to_owned()))
    }

    fn random() -> Self {
        let mut bytes = [0_u8; SESSION_TOKEN_BYTES];
        rand::rng().fill_bytes(&mut bytes);
        Self(URL_SAFE_NO_PAD.encode(bytes))
    }

    fn hash(&self) -> [u8; 32] {
        Sha256::digest(self.0.as_bytes()).into()
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

fn is_url_safe_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

pub(crate) struct LoginStart {
    pub(crate) authorization_url: String,
    pub(crate) browser_token: SessionToken,
}

pub(crate) struct LoginSuccess {
    pub(crate) token: SessionToken,
    pub(crate) return_to: String,
}

#[derive(Clone)]
pub(crate) struct AuthService {
    provider: Arc<dyn OidcProvider>,
    store: Arc<dyn AuthStore>,
    settings: AuthSettings,
}

impl AuthService {
    pub(crate) const fn new(
        provider: Arc<dyn OidcProvider>,
        store: Arc<dyn AuthStore>,
        settings: AuthSettings,
    ) -> Self {
        Self {
            provider,
            store,
            settings,
        }
    }

    pub(crate) const fn absolute_timeout_seconds(&self) -> u64 {
        self.settings.absolute_timeout.as_secs()
    }

    pub(crate) async fn start_login(
        &self,
        return_to: Option<String>,
        existing_browser: Option<SessionToken>,
    ) -> Result<LoginStart, IdentityApplicationError> {
        let return_to = normalize_return_to(return_to)?;
        let authorization = self.provider.authorization_request()?;
        let browser_token = existing_browser.unwrap_or_else(SessionToken::random);
        self.store
            .create_login_attempt(NewLoginAttempt {
                state_hash: hash_sensitive_value(authorization.state.as_bytes()),
                browser_hash: browser_token.hash(),
                nonce: authorization.nonce,
                pkce_verifier: authorization.pkce_verifier,
                return_to,
                expires_at: OffsetDateTime::now_utc() + LOGIN_ATTEMPT_TIMEOUT,
            })
            .await?;

        Ok(LoginStart {
            authorization_url: authorization.url,
            browser_token,
        })
    }

    pub(crate) async fn complete_login(
        &self,
        code: String,
        state: String,
        login_browser: Option<SessionToken>,
        previous_session: Option<SessionToken>,
        request_id: String,
    ) -> Result<LoginSuccess, IdentityApplicationError> {
        let state_hash = hash_sensitive_value(state.as_bytes());
        let browser_hash = login_browser
            .as_ref()
            .map(SessionToken::hash)
            .ok_or(IdentityApplicationError::LoginFailed)?;
        let Some(attempt) = self
            .store
            .consume_login_attempt(state_hash, browser_hash, OffsetDateTime::now_utc())
            .await?
        else {
            return Err(IdentityApplicationError::LoginFailed);
        };

        let identity = match self
            .provider
            .exchange_code(code, attempt.pkce_verifier, attempt.nonce)
            .await
        {
            Ok(identity) => identity,
            Err(_) => {
                self.store
                    .record_login_failure(request_id, "oidc_exchange_failed")
                    .await?;
                return Err(IdentityApplicationError::LoginFailed);
            }
        };

        let mut transaction = self.store.begin_login().await?;
        let administrator_count = transaction.active_platform_admin_count().await?;
        let bootstrap_administrator = administrator_count == 0
            && identity.issuer == self.settings.issuer
            && self.settings.bootstrap_subject.as_deref() == Some(identity.subject.as_str());
        let mut user = match transaction
            .sync_identity(&identity, bootstrap_administrator, request_id.clone())
            .await
        {
            Ok(user) => user,
            Err(error @ IdentityApplicationError::AccountDisabled) => {
                // A pre-bound new identity whose target tenant is disabled is
                // rejected without creating a user or falling back to default.
                drop(transaction);
                self.store
                    .record_login_failure(request_id, "tenant_disabled")
                    .await?;
                return Err(error);
            }
            Err(error) => return Err(error),
        };

        if user.status == crate::domain::identity::UserStatus::Disabled {
            transaction
                .record_login_result(user.id, request_id, false)
                .await?;
            transaction.commit().await?;
            return Err(IdentityApplicationError::AccountDisabled);
        }

        let now = OffsetDateTime::now_utc();
        let idle_expires_at = checked_expiry(now, self.settings.idle_timeout)?;
        let absolute_expires_at = checked_expiry(now, self.settings.absolute_timeout)?;
        let token = SessionToken::random();
        if let Err(error) = transaction
            .create_session(
                user.id,
                NewSession {
                    token_hash: token.hash(),
                    created_at: now,
                    idle_expires_at,
                    absolute_expires_at,
                },
                previous_session.as_ref().map(SessionToken::hash),
            )
            .await
        {
            if error == IdentityApplicationError::AccountDisabled {
                // Persist a subject-attributed failure audit in the transaction
                // (no session was created) and never rotate an old session here.
                transaction
                    .record_login_result(user.id, request_id, false)
                    .await?;
                transaction.commit().await?;
            }
            return Err(error);
        }
        transaction
            .record_login_result(user.id, request_id, true)
            .await?;
        transaction.commit().await?;

        user.last_login_at = Some(now);
        user.session_count = user.session_count.saturating_add(1);
        Ok(LoginSuccess {
            token,
            return_to: attempt.return_to,
        })
    }

    pub(crate) async fn authenticate(
        &self,
        token: &SessionToken,
    ) -> Result<SessionView, IdentityApplicationError> {
        let now = OffsetDateTime::now_utc();
        let session = self
            .store
            .authenticate(token.hash(), self.settings.idle_timeout, now)
            .await?
            .ok_or(IdentityApplicationError::Unauthenticated)?;
        if session.user.status == crate::domain::identity::UserStatus::Disabled {
            return Err(IdentityApplicationError::Unauthenticated);
        }
        Ok(session)
    }

    pub(crate) async fn logout(
        &self,
        token: &SessionToken,
        request_id: String,
    ) -> Result<(), IdentityApplicationError> {
        self.store.logout(token.hash(), request_id).await?;
        Ok(())
    }
}

fn checked_expiry(
    now: OffsetDateTime,
    timeout: Duration,
) -> Result<OffsetDateTime, IdentityApplicationError> {
    let timeout = time::Duration::try_from(timeout)
        .map_err(|_| IdentityApplicationError::ProviderUnavailable)?;
    now.checked_add(timeout)
        .ok_or(IdentityApplicationError::ProviderUnavailable)
}

fn hash_sensitive_value(value: &[u8]) -> [u8; 32] {
    Sha256::digest(value).into()
}

fn normalize_return_to(return_to: Option<String>) -> Result<String, IdentityApplicationError> {
    let return_to = return_to.unwrap_or_else(|| "/admin/overview".to_owned());
    let valid_prefix = return_to == "/"
        || ["/admin", "/console"].into_iter().any(|prefix| {
            return_to == prefix
                || return_to.starts_with(&format!("{prefix}/"))
                || return_to.starts_with(&format!("{prefix}?"))
                || return_to.starts_with(&format!("{prefix}#"))
        });
    if !valid_prefix
        || !return_to.is_ascii()
        || return_to.starts_with("//")
        || return_to.contains('\\')
        || return_to.chars().any(char::is_control)
    {
        return Err(IdentityApplicationError::LoginFailed);
    }
    Ok(return_to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use std::sync::{Arc, Mutex};
    use uuid::Uuid;

    use crate::{
        application::identity::{
            LoginAttempt, LoginTransaction, OidcAuthorization, VerifiedIdentity,
        },
        domain::identity::{User, UserStatus},
    };

    #[derive(Clone, Copy, Debug, Eq, PartialEq)]
    enum DisabledTenantCase {
        NewIdentity,
        ExistingUser,
    }

    #[derive(Default)]
    struct LoginAuditState {
        failure_reasons: Vec<&'static str>,
        login_results: Vec<bool>,
        session_attempts: usize,
        commits: usize,
    }

    struct DisabledTenantProvider;

    #[async_trait]
    impl OidcProvider for DisabledTenantProvider {
        fn authorization_request(&self) -> Result<OidcAuthorization, IdentityApplicationError> {
            Err(IdentityApplicationError::ProviderUnavailable)
        }

        async fn exchange_code(
            &self,
            _code: String,
            _pkce_verifier: String,
            _nonce: String,
        ) -> Result<VerifiedIdentity, IdentityApplicationError> {
            Ok(VerifiedIdentity {
                issuer: "https://idp.example.test".to_owned(),
                subject: "bound-subject".to_owned(),
                email: None,
                display_name: "Bound User".to_owned(),
                groups: Vec::new(),
            })
        }
    }

    struct DisabledTenantAuthStore {
        case: DisabledTenantCase,
        state: Arc<Mutex<LoginAuditState>>,
    }

    #[async_trait]
    impl AuthStore for DisabledTenantAuthStore {
        async fn create_login_attempt(
            &self,
            _attempt: NewLoginAttempt,
        ) -> Result<(), IdentityApplicationError> {
            Ok(())
        }

        async fn consume_login_attempt(
            &self,
            _state_hash: [u8; 32],
            _browser_hash: [u8; 32],
            _now: OffsetDateTime,
        ) -> Result<Option<LoginAttempt>, IdentityApplicationError> {
            Ok(Some(LoginAttempt {
                nonce: "nonce".to_owned(),
                pkce_verifier: "verifier".to_owned(),
                return_to: "/admin/overview".to_owned(),
            }))
        }

        async fn begin_login(&self) -> Result<Box<dyn LoginTransaction>, IdentityApplicationError> {
            Ok(Box::new(DisabledTenantLoginTransaction {
                case: self.case,
                state: self.state.clone(),
            }))
        }

        async fn authenticate(
            &self,
            _token_hash: [u8; 32],
            _idle_timeout: Duration,
            _now: OffsetDateTime,
        ) -> Result<Option<SessionView>, IdentityApplicationError> {
            Ok(None)
        }

        async fn logout(
            &self,
            _token_hash: [u8; 32],
            _request_id: String,
        ) -> Result<Option<User>, IdentityApplicationError> {
            Ok(None)
        }

        async fn record_login_failure(
            &self,
            _request_id: String,
            reason: &'static str,
        ) -> Result<(), IdentityApplicationError> {
            self.state
                .lock()
                .expect("login audit state lock")
                .failure_reasons
                .push(reason);
            Ok(())
        }
    }

    struct DisabledTenantLoginTransaction {
        case: DisabledTenantCase,
        state: Arc<Mutex<LoginAuditState>>,
    }

    #[async_trait]
    impl LoginTransaction for DisabledTenantLoginTransaction {
        async fn active_platform_admin_count(&mut self) -> Result<u64, IdentityApplicationError> {
            Ok(1)
        }

        async fn sync_identity(
            &mut self,
            _identity: &VerifiedIdentity,
            _bootstrap_administrator: bool,
            _request_id: String,
        ) -> Result<User, IdentityApplicationError> {
            if self.case == DisabledTenantCase::NewIdentity {
                return Err(IdentityApplicationError::AccountDisabled);
            }
            Ok(User {
                id: Uuid::from_u128(0x77),
                issuer: "https://idp.example.test".to_owned(),
                subject: "bound-subject".to_owned(),
                email: None,
                display_name: "Bound User".to_owned(),
                source: "oidc".to_owned(),
                tenant: "tenant-b".to_owned(),
                status: UserStatus::Active,
                roles: std::collections::BTreeSet::new(),
                group_ids: Vec::new(),
                groups: Vec::new(),
                last_login_at: None,
                session_count: 0,
            })
        }

        async fn create_session(
            &mut self,
            _user_id: Uuid,
            _session: NewSession,
            _previous_token_hash: Option<[u8; 32]>,
        ) -> Result<(), IdentityApplicationError> {
            self.state
                .lock()
                .expect("login audit state lock")
                .session_attempts += 1;
            Err(IdentityApplicationError::AccountDisabled)
        }

        async fn record_login_result(
            &mut self,
            _user_id: Uuid,
            _request_id: String,
            success: bool,
        ) -> Result<(), IdentityApplicationError> {
            self.state
                .lock()
                .expect("login audit state lock")
                .login_results
                .push(success);
            Ok(())
        }

        async fn commit(self: Box<Self>) -> Result<(), IdentityApplicationError> {
            self.state.lock().expect("login audit state lock").commits += 1;
            Ok(())
        }
    }

    async fn complete_disabled_tenant_login(
        case: DisabledTenantCase,
    ) -> Arc<Mutex<LoginAuditState>> {
        let state = Arc::new(Mutex::new(LoginAuditState::default()));
        let service = AuthService::new(
            Arc::new(DisabledTenantProvider),
            Arc::new(DisabledTenantAuthStore {
                case,
                state: state.clone(),
            }),
            AuthSettings {
                issuer: "https://idp.example.test".to_owned(),
                bootstrap_subject: None,
                idle_timeout: Duration::from_secs(60),
                absolute_timeout: Duration::from_secs(600),
            },
        );
        let browser = SessionToken::from_cookie(&"b".repeat(43)).expect("valid browser token");
        let result = service
            .complete_login(
                "code".to_owned(),
                "state".to_owned(),
                Some(browser),
                None,
                "req-disabled-tenant".to_owned(),
            )
            .await;
        assert_eq!(
            result.err(),
            Some(IdentityApplicationError::AccountDisabled)
        );
        state
    }

    #[tokio::test]
    async fn disabled_bound_tenant_never_creates_a_new_user_or_falls_back_to_jit() {
        let state = complete_disabled_tenant_login(DisabledTenantCase::NewIdentity).await;
        let state = state.lock().expect("login audit state lock");
        assert_eq!(state.failure_reasons, ["tenant_disabled"]);
        assert_eq!(state.session_attempts, 0);
        assert!(state.login_results.is_empty());
        assert_eq!(state.commits, 0);
    }

    #[tokio::test]
    async fn existing_user_in_disabled_tenant_commits_only_failure_audit() {
        let state = complete_disabled_tenant_login(DisabledTenantCase::ExistingUser).await;
        let state = state.lock().expect("login audit state lock");
        assert!(state.failure_reasons.is_empty());
        assert_eq!(state.session_attempts, 1);
        assert_eq!(state.login_results, [false]);
        assert_eq!(state.commits, 1);
    }

    #[test]
    fn return_to_only_accepts_local_application_paths() {
        assert_eq!(
            normalize_return_to(None).expect("default path"),
            "/admin/overview"
        );
        assert_eq!(
            normalize_return_to(Some("/admin/users?page=2".to_owned())).expect("local path"),
            "/admin/users?page=2"
        );
        for valid in [
            "/",
            "/console",
            "/console/models",
            "/console?tab=models",
            "/console#models",
        ] {
            assert_eq!(
                normalize_return_to(Some(valid.to_owned())).expect("local console path"),
                valid
            );
        }
        for invalid in [
            "https://attacker.example",
            "//attacker.example",
            "/auth/callback",
            "/admin\\attacker.example",
            "/admin/overview?query=测试",
            "/consoles",
            "/console\\attacker.example",
            "/console/测试",
        ] {
            assert!(
                normalize_return_to(Some(invalid.to_owned())).is_err(),
                "unsafe path should be rejected: {invalid}"
            );
        }
    }

    #[test]
    fn session_cookie_syntax_is_strict() {
        assert!(SessionToken::from_cookie(&"a".repeat(43)).is_some());
        assert!(SessionToken::from_cookie("short").is_none());
        assert!(SessionToken::from_cookie(&format!("{}=", "a".repeat(42))).is_none());
    }
}
