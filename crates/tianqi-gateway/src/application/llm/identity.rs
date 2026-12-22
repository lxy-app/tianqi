use std::sync::Arc;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::RngCore as _;
use sha2::{Digest as _, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;

use super::{
    AccessTokenVerifier, ApiKeyRouteGroupView, ApiKeyStore, ApiKeyView, CreatedApiKey,
    DataPlaneAuthMethod, DataPlaneIdentityStore, DataPlanePrincipal, LlmError, NewApiKey,
};
use crate::domain::identity::UserStatus;

const API_KEY_PREFIX: &str = "tq_sk_";
const API_KEY_BODY_BYTES: usize = 32;
const API_KEY_BODY_LENGTH: usize = 43;
const MAX_LABEL_CHARS: usize = 64;

#[derive(Clone, Debug)]
pub(crate) enum DataPlaneCredential {
    ApiKey(String),
    Oidc(String),
}

#[derive(Clone)]
pub(crate) struct DataPlaneAuthenticator {
    oidc: Arc<dyn AccessTokenVerifier>,
    store: Arc<dyn DataPlaneIdentityStore>,
}

impl DataPlaneAuthenticator {
    pub(crate) const fn new(
        oidc: Arc<dyn AccessTokenVerifier>,
        store: Arc<dyn DataPlaneIdentityStore>,
    ) -> Self {
        Self { oidc, store }
    }

    pub(crate) async fn authenticate(
        &self,
        credential: DataPlaneCredential,
    ) -> Result<DataPlanePrincipal, LlmError> {
        let (user, method, api_key_id, api_key_route_group_id) = match credential {
            DataPlaneCredential::ApiKey(token) => {
                if !valid_api_key(&token) {
                    return Err(LlmError::Unauthenticated);
                }
                let Some(key) = self
                    .store
                    .api_key_user(Sha256::digest(token.as_bytes()).into())
                    .await?
                else {
                    return Err(LlmError::Unauthenticated);
                };
                (
                    key.user,
                    DataPlaneAuthMethod::ApiKey,
                    Some(key.id),
                    key.route_group_id,
                )
            }
            DataPlaneCredential::Oidc(token) => {
                if token.is_empty()
                    || token.len() > 16 * 1024
                    || token.bytes().any(|byte| byte <= 0x20 || byte == 0x7f)
                {
                    return Err(LlmError::Unauthenticated);
                }
                let verified = self.oidc.verify(&token).await?;
                let Some(user) = self
                    .store
                    .oidc_user(&verified.issuer, &verified.subject)
                    .await?
                else {
                    return Err(LlmError::Unauthenticated);
                };
                (user, DataPlaneAuthMethod::Oidc, None, None)
            }
        };
        if user.status != UserStatus::Active {
            return Err(LlmError::Unauthenticated);
        }
        if let Some(key_id) = api_key_id {
            self.store
                .touch_api_key(key_id, OffsetDateTime::now_utc())
                .await?;
        }
        Ok(DataPlanePrincipal {
            user,
            method,
            api_key_id,
            api_key_route_group_id,
        })
    }
}

fn valid_api_key(token: &str) -> bool {
    token
        .strip_prefix(API_KEY_PREFIX)
        .is_some_and(|body| body.len() == API_KEY_BODY_LENGTH && body.bytes().all(is_url_safe))
}

const fn is_url_safe(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
}

#[derive(Clone)]
pub(crate) struct ApiKeyService {
    store: Arc<dyn ApiKeyStore>,
}

impl ApiKeyService {
    pub(crate) const fn new(store: Arc<dyn ApiKeyStore>) -> Self {
        Self { store }
    }

    pub(crate) async fn list(&self, user_id: Uuid) -> Result<Vec<ApiKeyView>, LlmError> {
        self.store.list_api_keys(user_id).await
    }

    pub(crate) async fn create(
        &self,
        user_id: Uuid,
        label: String,
        expires_at: Option<OffsetDateTime>,
        route_group_id: Option<Uuid>,
        request_id: String,
    ) -> Result<CreatedApiKey, LlmError> {
        let label = normalize_label(&label)?;
        if route_group_id.is_some_and(|group_id| group_id.is_nil()) {
            return Err(LlmError::InvalidRequest);
        }
        let created_at = OffsetDateTime::now_utc();
        if expires_at.is_some_and(|expiry| expiry <= created_at) {
            return Err(LlmError::InvalidRequest);
        }
        let mut random = [0_u8; API_KEY_BODY_BYTES];
        rand::rng().fill_bytes(&mut random);
        let secret = format!("{API_KEY_PREFIX}{}", URL_SAFE_NO_PAD.encode(random));
        let prefix = secret.chars().take(12).collect::<String>();
        let metadata = self
            .store
            .create_api_key(NewApiKey {
                user_id,
                label,
                prefix,
                token_hash: Sha256::digest(secret.as_bytes()).into(),
                created_at,
                expires_at,
                request_id,
                route_group_id,
            })
            .await?;
        Ok(CreatedApiKey { metadata, secret })
    }

    pub(crate) async fn route_groups(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<ApiKeyRouteGroupView>, LlmError> {
        self.store.available_route_groups(user_id).await
    }

    pub(crate) async fn revoke(
        &self,
        user_id: Uuid,
        key_id: Uuid,
        request_id: String,
    ) -> Result<(), LlmError> {
        if self
            .store
            .revoke_api_key(user_id, key_id, request_id)
            .await?
        {
            Ok(())
        } else {
            Err(LlmError::NotFound)
        }
    }
}

fn normalize_label(label: &str) -> Result<String, LlmError> {
    let label = label.trim();
    if label.is_empty()
        || label.chars().count() > MAX_LABEL_CHARS
        || label.chars().any(char::is_control)
    {
        return Err(LlmError::InvalidRequest);
    }
    Ok(label.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_key_syntax_is_strict_and_does_not_accept_session_tokens() {
        assert!(!valid_api_key(&"a".repeat(43)));
        assert!(!valid_api_key("tq_sk_short"));
        assert!(valid_api_key(&format!("tq_sk_{}", "a".repeat(43))));
        assert!(!valid_api_key(&format!("tq_sk_{}=", "a".repeat(42))));
    }

    #[test]
    fn labels_are_normalized_and_control_characters_are_rejected() {
        assert_eq!(
            normalize_label("  work laptop  ").expect("label"),
            "work laptop"
        );
        assert!(normalize_label("  ").is_err());
        assert!(normalize_label("bad\nlabel").is_err());
        assert!(normalize_label(&"x".repeat(65)).is_err());
    }
}
