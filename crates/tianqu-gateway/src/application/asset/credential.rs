use time::OffsetDateTime;

use crate::domain::asset::{AssetError, ProviderBaseUrl};

pub(crate) const MAX_PROVIDER_API_KEY_BYTES: usize = 4096;

/// Encrypted API key material. It deliberately has no Debug implementation and
/// never crosses the HTTP response or domain boundaries.
#[derive(Clone)]
pub(crate) struct EncryptedProviderCredential {
    ciphertext: Vec<u8>,
    nonce: Vec<u8>,
    origin: String,
}

impl EncryptedProviderCredential {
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

impl std::fmt::Debug for EncryptedProviderCredential {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("[ENCRYPTED]")
    }
}

/// Stored credential plus the metadata that is safe to expose to an operator.
#[derive(Clone)]
pub(crate) struct StoredProviderCredential {
    pub(crate) credential: EncryptedProviderCredential,
    pub(crate) updated_at: OffsetDateTime,
}

#[derive(Clone, Debug)]
pub(crate) struct ProviderCredentialStatus {
    pub(crate) configured: bool,
    pub(crate) origin: Option<String>,
    pub(crate) updated_at: Option<OffsetDateTime>,
}

impl ProviderCredentialStatus {
    pub(crate) fn from_stored(stored: Option<&StoredProviderCredential>) -> Self {
        match stored {
            Some(stored) => Self {
                configured: true,
                origin: Some(stored.credential.origin().to_owned()),
                updated_at: Some(stored.updated_at),
            },
            None => Self {
                configured: false,
                origin: None,
                updated_at: None,
            },
        }
    }
}

impl std::fmt::Debug for StoredProviderCredential {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("[ENCRYPTED]")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum CredentialCipherError {
    #[error("the server master key is unavailable")]
    Unavailable,
    #[error("the provider credential could not be encrypted")]
    SealFailed,
    #[error("the provider credential could not be decrypted")]
    OpenFailed,
}

/// Application port for the server-side master key. Implementations must bind
/// the Provider name and allowed origin into the authenticated ciphertext.
pub(crate) trait ProviderCredentialCipher: Send + Sync {
    fn seal(
        &self,
        provider_name: &str,
        origin: &str,
        api_key: &str,
    ) -> Result<EncryptedProviderCredential, CredentialCipherError>;

    fn open(
        &self,
        provider_name: &str,
        origin: &str,
        credential: &EncryptedProviderCredential,
    ) -> Result<String, CredentialCipherError>;
}

pub(crate) fn provider_origin(base_url: &ProviderBaseUrl) -> String {
    base_url.url().origin().ascii_serialization()
}

pub(crate) fn validate_provider_api_key(value: &str) -> Result<(), AssetError> {
    if value.is_empty() {
        return Err(AssetError::EmptyProviderApiKey);
    }
    if value.len() > MAX_PROVIDER_API_KEY_BYTES {
        return Err(AssetError::ProviderApiKeyTooLong);
    }
    if !value.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        return Err(AssetError::InvalidProviderApiKeyCharacters);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_api_keys_accept_visible_ascii_only() {
        assert_eq!(validate_provider_api_key("sk-test-123"), Ok(()));
        assert_eq!(
            validate_provider_api_key(""),
            Err(AssetError::EmptyProviderApiKey)
        );
        assert_eq!(
            validate_provider_api_key("sk-test-123\n"),
            Err(AssetError::InvalidProviderApiKeyCharacters)
        );
        assert_eq!(
            validate_provider_api_key(&"a".repeat(MAX_PROVIDER_API_KEY_BYTES + 1)),
            Err(AssetError::ProviderApiKeyTooLong)
        );
    }
}
