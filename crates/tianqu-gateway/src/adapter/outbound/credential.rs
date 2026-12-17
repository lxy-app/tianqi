use std::sync::Arc;

use async_trait::async_trait;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};

use crate::application::asset::{
    AssetStore, CredentialCipherError, CredentialResolver, DiscoveryError,
    EncryptedProviderCredential, ProviderApiKey, ProviderConnection, ProviderCredentialCipher,
};

const MASTER_KEY_BYTES: usize = 32;
const AAD_PREFIX: &[u8] = b"tianqu:provider-credential:v1\0";

/// Server-side master key for Provider API keys stored in PostgreSQL. The key
/// itself never enters the database; only AEAD ciphertext does. The Provider
/// immutable name and current origin are authenticated as associated data.
pub(crate) struct MasterKeyCipher {
    key: Option<LessSafeKey>,
}

impl MasterKeyCipher {
    pub(crate) fn new(
        master_key: Option<[u8; MASTER_KEY_BYTES]>,
    ) -> Result<Self, CredentialCipherError> {
        let key = master_key
            .map(|key| {
                UnboundKey::new(&AES_256_GCM, &key)
                    .map(LessSafeKey::new)
                    .map_err(|_| CredentialCipherError::Unavailable)
            })
            .transpose()?;
        Ok(Self { key })
    }

    fn key(&self) -> Result<&LessSafeKey, CredentialCipherError> {
        self.key.as_ref().ok_or(CredentialCipherError::Unavailable)
    }
}

fn associated_data(provider_name: &str, origin: &str) -> Vec<u8> {
    let mut aad = AAD_PREFIX.to_vec();
    aad.extend_from_slice(provider_name.as_bytes());
    aad.push(0);
    aad.extend_from_slice(origin.as_bytes());
    aad
}

impl ProviderCredentialCipher for MasterKeyCipher {
    fn seal(
        &self,
        provider_name: &str,
        origin: &str,
        api_key: &str,
    ) -> Result<EncryptedProviderCredential, CredentialCipherError> {
        let mut nonce_bytes = [0u8; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce_bytes)
            .map_err(|_| CredentialCipherError::SealFailed)?;
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);
        let mut ciphertext = api_key.as_bytes().to_vec();
        self.key()?
            .seal_in_place_append_tag(
                nonce,
                Aad::from(associated_data(provider_name, origin)),
                &mut ciphertext,
            )
            .map_err(|_| CredentialCipherError::SealFailed)?;
        Ok(EncryptedProviderCredential::new(
            ciphertext,
            nonce_bytes.to_vec(),
            origin.to_owned(),
        ))
    }

    fn open(
        &self,
        provider_name: &str,
        origin: &str,
        credential: &EncryptedProviderCredential,
    ) -> Result<String, CredentialCipherError> {
        let nonce: [u8; NONCE_LEN] = credential
            .nonce()
            .try_into()
            .map_err(|_| CredentialCipherError::OpenFailed)?;
        let mut plaintext = credential.ciphertext().to_vec();
        let plaintext = self
            .key()?
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(associated_data(provider_name, origin)),
                &mut plaintext,
            )
            .map_err(|_| CredentialCipherError::OpenFailed)?;
        String::from_utf8(plaintext.to_vec()).map_err(|_| CredentialCipherError::OpenFailed)
    }
}

/// Resolves the Provider's own encrypted credential from PostgreSQL and opens
/// it only for the currently published Provider name and origin.
pub(crate) struct DatabaseCredentialResolver {
    store: Arc<dyn AssetStore>,
    cipher: Arc<dyn ProviderCredentialCipher>,
}

impl DatabaseCredentialResolver {
    pub(crate) fn new(
        store: Arc<dyn AssetStore>,
        cipher: Arc<dyn ProviderCredentialCipher>,
    ) -> Self {
        Self { store, cipher }
    }
}

#[async_trait]
impl CredentialResolver for DatabaseCredentialResolver {
    async fn resolve(
        &self,
        connection: &ProviderConnection,
    ) -> Result<ProviderApiKey, DiscoveryError> {
        let stored = self
            .store
            .provider_credential(connection.provider_id)
            .await
            .map_err(|_| DiscoveryError::StoreUnavailable)?
            .ok_or(DiscoveryError::CredentialUnavailable)?;
        let origin = connection.base_url.url().origin().ascii_serialization();
        if stored.credential.origin() != origin {
            return Err(DiscoveryError::CredentialUnavailable);
        }
        let api_key = self
            .cipher
            .open(&connection.provider_name, &origin, &stored.credential)
            .map_err(|_| DiscoveryError::CredentialUnavailable)?;
        if api_key.is_empty() || !api_key.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            return Err(DiscoveryError::CredentialUnavailable);
        }
        Ok(ProviderApiKey::new(api_key))
    }
}

#[cfg(test)]
mod tests {
    use time::OffsetDateTime;
    use uuid::Uuid;

    use super::*;
    use crate::{
        application::asset::{
            AssetApplicationError, AssetListQuery, AssetPage, AssetStore, StoredProviderCredential,
        },
        domain::asset::{AssetKind, ProviderBaseUrl, ProviderProtocol},
    };

    fn cipher() -> MasterKeyCipher {
        MasterKeyCipher::new(Some([7u8; MASTER_KEY_BYTES])).expect("master key")
    }

    #[test]
    fn provider_api_key_round_trips_with_provider_and_origin_binding() {
        let cipher = cipher();
        let sealed = cipher
            .seal("deepseek", "https://api.deepseek.com", "sk-test-123")
            .expect("seal");
        assert_ne!(sealed.ciphertext(), b"sk-test-123");
        assert_eq!(
            cipher
                .open("deepseek", "https://api.deepseek.com", &sealed)
                .expect("open"),
            "sk-test-123"
        );
    }

    #[test]
    fn provider_api_key_cannot_be_opened_under_another_provider_or_origin() {
        let cipher = cipher();
        let sealed = cipher
            .seal("deepseek", "https://api.deepseek.com", "sk-test-123")
            .expect("seal");
        assert_eq!(
            cipher
                .open("other", "https://api.deepseek.com", &sealed)
                .err(),
            Some(CredentialCipherError::OpenFailed)
        );
        assert_eq!(
            cipher
                .open("deepseek", "https://api.deepseek.com/", &sealed)
                .err(),
            Some(CredentialCipherError::OpenFailed)
        );
    }

    #[test]
    fn provider_api_key_ciphertext_tampering_is_rejected() {
        let cipher = cipher();
        let sealed = cipher
            .seal("deepseek", "https://api.deepseek.com", "sk-test-123")
            .expect("seal");
        let mut ciphertext = sealed.ciphertext().to_vec();
        ciphertext[0] ^= 0x01;
        let tampered = EncryptedProviderCredential::new(
            ciphertext,
            sealed.nonce().to_vec(),
            sealed.origin().to_owned(),
        );
        assert_eq!(
            cipher
                .open("deepseek", "https://api.deepseek.com", &tampered)
                .err(),
            Some(CredentialCipherError::OpenFailed)
        );
    }

    #[test]
    fn missing_master_key_fails_closed() {
        let cipher = MasterKeyCipher::new(None).expect("cipher");
        assert_eq!(
            cipher
                .seal("deepseek", "https://api.deepseek.com", "sk-test-123")
                .err(),
            Some(CredentialCipherError::Unavailable)
        );
    }

    struct FakeStore(Option<StoredProviderCredential>);

    #[async_trait]
    impl AssetStore for FakeStore {
        async fn list_assets(
            &self,
            _: AssetKind,
            _: AssetListQuery,
        ) -> Result<AssetPage, AssetApplicationError> {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn asset_detail(
            &self,
            _: AssetKind,
            _: Uuid,
        ) -> Result<Option<crate::domain::asset::Asset>, AssetApplicationError> {
            Ok(None)
        }

        async fn begin_asset_create(
            &self,
            _: AssetKind,
        ) -> Result<Box<dyn crate::application::asset::AssetWriteTransaction>, AssetApplicationError>
        {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn begin_asset_write(
            &self,
            _: AssetKind,
            _: Uuid,
        ) -> Result<Box<dyn crate::application::asset::AssetWriteTransaction>, AssetApplicationError>
        {
            Err(AssetApplicationError::StoreUnavailable)
        }

        async fn provider_credential(
            &self,
            _: Uuid,
        ) -> Result<Option<StoredProviderCredential>, AssetApplicationError> {
            Ok(self.0.clone())
        }
    }

    fn connection(name: &str, base_url: &str) -> ProviderConnection {
        ProviderConnection {
            provider_id: Uuid::new_v4(),
            provider_name: name.to_owned(),
            protocol: ProviderProtocol::AnthropicMessages,
            base_url: ProviderBaseUrl::parse(base_url).expect("valid provider URL"),
        }
    }

    fn stored(cipher: &MasterKeyCipher, name: &str, origin: &str) -> StoredProviderCredential {
        StoredProviderCredential {
            credential: cipher
                .seal(name, origin, "sk-test-123")
                .expect("seal provider key"),
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[tokio::test]
    async fn database_resolver_requires_the_current_provider_origin() {
        let cipher_impl = cipher();
        let sealed = stored(&cipher_impl, "deepseek", "https://api.deepseek.com");
        let cipher_arc: Arc<dyn ProviderCredentialCipher> = Arc::new(cipher_impl);
        let matching_connection = connection("deepseek", "https://api.deepseek.com/anthropic");
        let store = Arc::new(FakeStore(Some(sealed)));
        let resolver = DatabaseCredentialResolver::new(store, cipher_arc);
        let key = resolver
            .resolve(&matching_connection)
            .await
            .expect("resolved key");
        assert_eq!(key.as_str(), "sk-test-123");

        let changed_origin = connection("deepseek", "https://other.example.com/anthropic");
        let cipher_impl = cipher();
        let sealed = stored(&cipher_impl, "deepseek", "https://api.deepseek.com");
        let cipher_arc: Arc<dyn ProviderCredentialCipher> = Arc::new(cipher_impl);
        let store = Arc::new(FakeStore(Some(sealed)));
        let resolver = DatabaseCredentialResolver::new(store, cipher_arc);
        assert_eq!(
            resolver.resolve(&changed_origin).await.err(),
            Some(DiscoveryError::CredentialUnavailable)
        );
    }

    #[tokio::test]
    async fn database_resolver_fails_closed_without_a_credential() {
        let cipher: Arc<dyn ProviderCredentialCipher> = Arc::new(cipher());
        let resolver = DatabaseCredentialResolver::new(Arc::new(FakeStore(None)), cipher);
        assert_eq!(
            resolver
                .resolve(&connection(
                    "deepseek",
                    "https://api.deepseek.com/anthropic"
                ))
                .await
                .err(),
            Some(DiscoveryError::CredentialUnavailable)
        );
    }
}
