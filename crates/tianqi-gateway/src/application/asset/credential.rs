use time::OffsetDateTime;
use uuid::Uuid;

use crate::domain::asset::{AssetError, ProviderBaseUrl};

pub(crate) const MAX_CHANNEL_API_KEY_BYTES: usize = 4096;
pub(crate) const MAX_CREDENTIAL_LABEL_BYTES: usize = 64;
pub(crate) const CHANNEL_LABEL_AAD_VERSION: u16 = 2;

/// Encrypted API key material. It deliberately has no Debug implementation and
/// never crosses the HTTP response or domain boundaries.
#[derive(Clone)]
pub(crate) struct EncryptedChannelCredential {
    ciphertext: Vec<u8>,
    nonce: Vec<u8>,
    origin: String,
}

impl EncryptedChannelCredential {
    pub(crate) fn new(ciphertext: Vec<u8>, nonce: Vec<u8>, origin: String) -> Self {
        Self {
            ciphertext,
            nonce,
            origin,
        }
    }

    pub(crate) fn ciphertext(&self) -> &[u8] {
        &self.ciphertext
    }

    pub(crate) fn nonce(&self) -> &[u8] {
        &self.nonce
    }

    pub(crate) fn origin(&self) -> &str {
        &self.origin
    }
}

impl std::fmt::Debug for EncryptedChannelCredential {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("[ENCRYPTED]")
    }
}

/// Stored credential plus the metadata that is safe to expose to an operator.
#[derive(Clone)]
pub(crate) struct StoredChannelCredential {
    pub(crate) id: Uuid,
    pub(crate) channel_id: Uuid,
    pub(crate) label: String,
    pub(crate) disabled_at: Option<OffsetDateTime>,
    pub(crate) aad_version: u16,
    pub(crate) credential: EncryptedChannelCredential,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
}

impl StoredChannelCredential {
    pub(crate) fn binding_label(&self) -> Option<&str> {
        (self.aad_version == CHANNEL_LABEL_AAD_VERSION).then_some(self.label.as_str())
    }

    pub(crate) fn enabled(&self) -> bool {
        self.disabled_at.is_none()
    }

    pub(crate) fn status(&self) -> ChannelCredentialStatus {
        ChannelCredentialStatus {
            id: self.id,
            channel_id: self.channel_id,
            label: self.label.clone(),
            disabled_at: self.disabled_at,
            origin: self.credential.origin().to_owned(),
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

impl std::fmt::Debug for StoredChannelCredential {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("[ENCRYPTED]")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ChannelCredentialStatus {
    pub(crate) id: Uuid,
    pub(crate) channel_id: Uuid,
    pub(crate) label: String,
    pub(crate) disabled_at: Option<OffsetDateTime>,
    pub(crate) origin: String,
    pub(crate) created_at: OffsetDateTime,
    pub(crate) updated_at: OffsetDateTime,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum CredentialCipherError {
    #[error("the server master key is unavailable")]
    Unavailable,
    #[error("the channel credential could not be encrypted")]
    SealFailed,
    #[error("the channel credential could not be decrypted")]
    OpenFailed,
}

/// Application port for the server-side master key. New credentials bind the
/// Channel name, stable credential label and origin into the ciphertext.
/// `label = None` only opens migrated credentials that retain the legacy
/// provider-name binding.
pub(crate) trait ChannelCredentialCipher: Send + Sync {
    fn seal(
        &self,
        channel_name: &str,
        credential_label: &str,
        origin: &str,
        api_key: &str,
    ) -> Result<EncryptedChannelCredential, CredentialCipherError>;

    fn open(
        &self,
        channel_name: &str,
        credential_label: Option<&str>,
        origin: &str,
        credential: &EncryptedChannelCredential,
    ) -> Result<String, CredentialCipherError>;
}

pub(crate) fn channel_origin(base_url: &ProviderBaseUrl) -> String {
    base_url.url().origin().ascii_serialization()
}

pub(crate) fn validate_channel_api_key(value: &str) -> Result<(), AssetError> {
    if value.is_empty() {
        return Err(AssetError::EmptyChannelApiKey);
    }
    if value.len() > MAX_CHANNEL_API_KEY_BYTES {
        return Err(AssetError::ChannelApiKeyTooLong);
    }
    if !value.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        return Err(AssetError::InvalidChannelApiKeyCharacters);
    }
    Ok(())
}

pub(crate) fn validate_credential_label(value: &str) -> Result<(), AssetError> {
    if value.is_empty()
        || value != value.trim()
        || value.len() > MAX_CREDENTIAL_LABEL_BYTES
        || !value.bytes().all(|byte| byte.is_ascii_graphic())
    {
        return Err(AssetError::InvalidCredentialLabel);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_api_keys_accept_visible_ascii_only() {
        assert_eq!(validate_channel_api_key("sk-test-123"), Ok(()));
        assert_eq!(
            validate_channel_api_key(""),
            Err(AssetError::EmptyChannelApiKey)
        );
        assert_eq!(
            validate_channel_api_key("sk-test-123\n"),
            Err(AssetError::InvalidChannelApiKeyCharacters)
        );
        assert_eq!(
            validate_channel_api_key(&"a".repeat(MAX_CHANNEL_API_KEY_BYTES + 1)),
            Err(AssetError::ChannelApiKeyTooLong)
        );
    }

    #[test]
    fn credential_labels_are_stable_visible_text() {
        assert_eq!(validate_credential_label("seat-01"), Ok(()));
        assert_eq!(
            validate_credential_label(""),
            Err(AssetError::InvalidCredentialLabel)
        );
        assert_eq!(
            validate_credential_label("seat 01"),
            Err(AssetError::InvalidCredentialLabel)
        );
        assert_eq!(
            validate_credential_label(&"a".repeat(MAX_CREDENTIAL_LABEL_BYTES + 1)),
            Err(AssetError::InvalidCredentialLabel)
        );
    }
}
