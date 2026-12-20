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
        let mut user = transaction
            .sync_identity(&identity, bootstrap_administrator, request_id.clone())
            .await?;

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
        transaction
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
            .await?;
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
