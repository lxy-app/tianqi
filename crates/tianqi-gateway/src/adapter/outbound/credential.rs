use std::sync::Arc;

use async_trait::async_trait;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};

use crate::application::asset::{
    AssetStore, ChannelApiKey, ChannelConnection, ChannelCredentialCipher, CredentialCipherError,
    CredentialResolver, DiscoveryError, EncryptedChannelCredential, StoredChannelCredential,
};
use crate::application::llm::{LlmError, MessageCredentialResolver, ResolvedMessageCredential};
use crate::domain::snapshot::RouteSelection;

const MASTER_KEY_BYTES: usize = 32;
const LEGACY_PROVIDER_AAD_PREFIX: &[u8] = b"tianqu:provider-credential:v1\0";
const LEGACY_CHANNEL_AAD_PREFIX: &[u8] = b"tianqu:channel-credential:v2\0";
const CHANNEL_AAD_PREFIX: &[u8] = b"tianqi:channel-credential:v2\0";

/// Server-side master key for channel API keys stored in PostgreSQL. The key
/// itself never enters the database; only AEAD ciphertext does. New
/// credentials authenticate the Channel name, credential label, and origin.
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

    fn open_with_associated_data(
        &self,
        nonce: [u8; NONCE_LEN],
        associated_data: Vec<u8>,
        ciphertext: &[u8],
    ) -> Result<String, CredentialCipherError> {
        let mut plaintext = ciphertext.to_vec();
        let plaintext = self
            .key()?
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(associated_data),
                &mut plaintext,
            )
            .map_err(|_| CredentialCipherError::OpenFailed)?;
        String::from_utf8(plaintext.to_vec()).map_err(|_| CredentialCipherError::OpenFailed)
    }
}

fn associated_data_with_prefix(
    prefix: &[u8],
    channel_name: &str,
    credential_label: Option<&str>,
    origin: &str,
) -> Vec<u8> {
    let mut aad = prefix.to_vec();
    aad.extend_from_slice(channel_name.as_bytes());
    aad.push(0);
    if let Some(label) = credential_label {
        aad.extend_from_slice(label.as_bytes());
        aad.push(0);
    }
    aad.extend_from_slice(origin.as_bytes());
    aad
}

fn associated_data(channel_name: &str, credential_label: Option<&str>, origin: &str) -> Vec<u8> {
    match credential_label {
        Some(label) => {
            associated_data_with_prefix(CHANNEL_AAD_PREFIX, channel_name, Some(label), origin)
        }
        None => associated_data_with_prefix(LEGACY_PROVIDER_AAD_PREFIX, channel_name, None, origin),
    }
}

impl ChannelCredentialCipher for MasterKeyCipher {
    fn seal(
        &self,
        channel_name: &str,
        credential_label: &str,
        origin: &str,
        api_key: &str,
    ) -> Result<EncryptedChannelCredential, CredentialCipherError> {
        let mut nonce_bytes = [0u8; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce_bytes)
            .map_err(|_| CredentialCipherError::SealFailed)?;
        let nonce = Nonce::assume_unique_for_key(nonce_bytes);
        let mut ciphertext = api_key.as_bytes().to_vec();
        self.key()?
            .seal_in_place_append_tag(
                nonce,
                Aad::from(associated_data(
                    channel_name,
                    Some(credential_label),
                    origin,
                )),
                &mut ciphertext,
            )
            .map_err(|_| CredentialCipherError::SealFailed)?;
        Ok(EncryptedChannelCredential::new(
            ciphertext,
            nonce_bytes.to_vec(),
            origin.to_owned(),
        ))
    }

    fn open(
        &self,
        channel_name: &str,
        credential_label: Option<&str>,
        origin: &str,
        credential: &EncryptedChannelCredential,
    ) -> Result<String, CredentialCipherError> {
        let nonce: [u8; NONCE_LEN] = credential
            .nonce()
            .try_into()
            .map_err(|_| CredentialCipherError::OpenFailed)?;
        let current = self.open_with_associated_data(
            nonce,
            associated_data(channel_name, credential_label, origin),
            credential.ciphertext(),
        );
        match (current, credential_label) {
            (Err(CredentialCipherError::OpenFailed), Some(label)) => self
                .open_with_associated_data(
                    nonce,
                    associated_data_with_prefix(
                        LEGACY_CHANNEL_AAD_PREFIX,
                        channel_name,
                        Some(label),
                        origin,
                    ),
                    credential.ciphertext(),
                ),
            (result, _) => result,
        }
    }
}

/// Resolves a channel's encrypted credentials from PostgreSQL, preferring an
/// enabled one, and opens it only for the currently published channel name and
/// origin. Migrated credentials retain their legacy provider-name binding.
pub(crate) struct DatabaseCredentialResolver {
    store: Arc<dyn AssetStore>,
    cipher: Arc<dyn ChannelCredentialCipher>,
}

impl DatabaseCredentialResolver {
    pub(crate) fn new(
        store: Arc<dyn AssetStore>,
        cipher: Arc<dyn ChannelCredentialCipher>,
    ) -> Self {
        Self { store, cipher }
    }

    async fn resolve_one(
        &self,
        connection: &ChannelConnection,
    ) -> Result<(StoredChannelCredential, ChannelApiKey), DiscoveryError> {
        let stored = self
            .store
            .channel_credentials(connection.channel_id)
            .await
            .map_err(|_| DiscoveryError::StoreUnavailable)?
            .into_iter()
            .find(StoredChannelCredential::enabled)
            .ok_or(DiscoveryError::CredentialUnavailable)?;
        let origin = connection.base_url.url().origin().ascii_serialization();
        if stored.credential.origin() != origin {
            return Err(DiscoveryError::CredentialUnavailable);
        }
        let api_key = self
            .cipher
            .open(
                &connection.channel_name,
                stored.binding_label(),
                &origin,
                &stored.credential,
            )
            .map_err(|_| DiscoveryError::CredentialUnavailable)?;
        if api_key.is_empty() || !api_key.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            return Err(DiscoveryError::CredentialUnavailable);
        }
        Ok((stored, ChannelApiKey::new(api_key)))
    }
}

#[async_trait]
impl CredentialResolver for DatabaseCredentialResolver {
    async fn resolve(
        &self,
        connection: &ChannelConnection,
    ) -> Result<ChannelApiKey, DiscoveryError> {
        self.resolve_one(connection).await.map(|(_, key)| key)
    }
}

#[async_trait]
impl MessageCredentialResolver for DatabaseCredentialResolver {
    async fn resolve_message(
        &self,
        target: &RouteSelection,
    ) -> Result<ResolvedMessageCredential, LlmError> {
        let connection = ChannelConnection {
            channel_id: target.channel_id,
            channel_name: target.channel_name.clone(),
            protocol: target.protocol,
            base_url: target.base_url.clone(),
        };
        let (stored, api_key) =
            self.resolve_one(&connection)
                .await
                .map_err(|error| match error {
                    DiscoveryError::StoreUnavailable => LlmError::StoreUnavailable,
                    _ => LlmError::CredentialUnavailable,
                })?;
        Ok(ResolvedMessageCredential {
            credential_id: stored.id,
            api_key,
        })
    }
}

#[cfg(test)]
mod tests {
    use time::OffsetDateTime;
    use uuid::Uuid;

    use super::*;
    use crate::{
        application::asset::{
            AssetApplicationError, AssetListQuery, AssetPage, AssetStore,
            CHANNEL_LABEL_AAD_VERSION, StoredChannelCredential,
        },
        domain::asset::{AssetKind, ProviderBaseUrl, ProviderProtocol},
    };

    fn cipher() -> MasterKeyCipher {
        MasterKeyCipher::new(Some([7u8; MASTER_KEY_BYTES])).expect("master key")
    }

    fn legacy_credential(
        cipher: &MasterKeyCipher,
        channel_name: &str,
        origin: &str,
        api_key: &str,
    ) -> EncryptedChannelCredential {
        let mut nonce_bytes = [0u8; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce_bytes).expect("nonce");
        let mut ciphertext = api_key.as_bytes().to_vec();
        cipher
            .key()
            .expect("key")
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce_bytes),
                Aad::from(associated_data(channel_name, None, origin)),
                &mut ciphertext,
            )
            .expect("seal legacy");
        EncryptedChannelCredential::new(ciphertext, nonce_bytes.to_vec(), origin.to_owned())
    }

    fn legacy_channel_credential(
        cipher: &MasterKeyCipher,
        channel_name: &str,
        credential_label: &str,
        origin: &str,
        api_key: &str,
    ) -> EncryptedChannelCredential {
        let mut nonce_bytes = [0u8; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce_bytes).expect("nonce");
        let mut ciphertext = api_key.as_bytes().to_vec();
        cipher
            .key()
            .expect("key")
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce_bytes),
                Aad::from(associated_data_with_prefix(
                    LEGACY_CHANNEL_AAD_PREFIX,
                    channel_name,
                    Some(credential_label),
                    origin,
                )),
                &mut ciphertext,
            )
            .expect("seal legacy channel credential");
        EncryptedChannelCredential::new(ciphertext, nonce_bytes.to_vec(), origin.to_owned())
    }

    #[test]
    fn channel_api_key_round_trips_with_channel_label_and_origin_binding() {
        let cipher = cipher();
        let sealed = cipher
            .seal(
                "deepseek",
                "seat-01",
                "https://api.deepseek.com",
                "sk-test-123",
            )
            .expect("seal");
        assert_ne!(sealed.ciphertext(), b"sk-test-123");
        assert_eq!(
            cipher
                .open(
                    "deepseek",
                    Some("seat-01"),
                    "https://api.deepseek.com",
                    &sealed
                )
                .expect("open"),
            "sk-test-123"
        );
    }

    #[test]
    fn channel_api_key_cannot_be_opened_under_another_channel_label_or_origin() {
        let cipher = cipher();
        let sealed = cipher
            .seal(
                "deepseek",
                "seat-01",
                "https://api.deepseek.com",
                "sk-test-123",
            )
            .expect("seal");
        for (channel, label, origin) in [
            ("other", Some("seat-01"), "https://api.deepseek.com"),
            ("deepseek", Some("seat-02"), "https://api.deepseek.com"),
            ("deepseek", None, "https://api.deepseek.com"),
            ("deepseek", Some("seat-01"), "https://other.example.com"),
        ] {
            assert_eq!(
                cipher.open(channel, label, origin, &sealed).err(),
                Some(CredentialCipherError::OpenFailed)
            );
        }
    }

    #[test]
    fn legacy_provider_bound_ciphertext_opens_through_the_migrated_channel() {
        let cipher = cipher();
        let sealed =
            legacy_credential(&cipher, "deepseek", "https://api.deepseek.com", "sk-legacy");
        assert_eq!(
            cipher
                .open("deepseek", None, "https://api.deepseek.com", &sealed)
                .expect("legacy open"),
            "sk-legacy"
        );
    }

    #[test]
    fn legacy_tianqu_channel_ciphertext_remains_readable_after_the_rename() {
        let cipher = cipher();
        let sealed = legacy_channel_credential(
            &cipher,
            "deepseek",
            "seat-01",
            "https://api.deepseek.com",
            "sk-legacy-channel",
        );
        assert_eq!(
            cipher
                .open(
                    "deepseek",
                    Some("seat-01"),
                    "https://api.deepseek.com",
                    &sealed,
                )
                .expect("legacy channel open"),
            "sk-legacy-channel"
        );
    }

    #[test]
    fn provider_api_key_ciphertext_tampering_is_rejected() {
        let cipher = cipher();
        let sealed = cipher
            .seal(
                "deepseek",
                "seat-01",
                "https://api.deepseek.com",
                "sk-test-123",
            )
            .expect("seal");
        let mut ciphertext = sealed.ciphertext().to_vec();
        ciphertext[0] ^= 0x01;
        let tampered = EncryptedChannelCredential::new(
            ciphertext,
            sealed.nonce().to_vec(),
            sealed.origin().to_owned(),
        );
        assert_eq!(
            cipher
                .open(
                    "deepseek",
                    Some("seat-01"),
                    "https://api.deepseek.com",
                    &tampered
                )
                .err(),
            Some(CredentialCipherError::OpenFailed)
        );
    }

    #[test]
    fn missing_master_key_fails_closed() {
        let cipher = MasterKeyCipher::new(None).expect("cipher");
        assert_eq!(
            cipher
                .seal(
                    "deepseek",
                    "seat-01",
                    "https://api.deepseek.com",
                    "sk-test-123"
                )
                .err(),
            Some(CredentialCipherError::Unavailable)
        );
    }

    struct FakeStore(Vec<StoredChannelCredential>);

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

        async fn route_group_name(&self, _: Uuid) -> Result<Option<String>, AssetApplicationError> {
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

        async fn channel_credentials(
            &self,
            _: Uuid,
        ) -> Result<Vec<StoredChannelCredential>, AssetApplicationError> {
            Ok(self.0.clone())
        }

        async fn channel_credential(
            &self,
            channel_id: Uuid,
            credential_id: Uuid,
        ) -> Result<Option<StoredChannelCredential>, AssetApplicationError> {
            Ok(self
                .0
                .iter()
                .find(|credential| {
                    credential.channel_id == channel_id && credential.id == credential_id
                })
                .cloned())
        }
    }

    fn connection(name: &str, base_url: &str) -> ChannelConnection {
        ChannelConnection {
            channel_id: Uuid::new_v4(),
            channel_name: name.to_owned(),
            protocol: ProviderProtocol::AnthropicMessages,
            base_url: ProviderBaseUrl::parse(base_url).expect("valid channel URL"),
        }
    }

    fn stored(
        cipher: &MasterKeyCipher,
        channel_id: Uuid,
        label: &str,
        origin: &str,
        disabled: bool,
    ) -> StoredChannelCredential {
        StoredChannelCredential {
            id: Uuid::new_v4(),
            channel_id,
            label: label.to_owned(),
            disabled_at: disabled.then_some(OffsetDateTime::UNIX_EPOCH),
            aad_version: CHANNEL_LABEL_AAD_VERSION,
            credential: cipher
                .seal("deepseek", label, origin, "sk-test-123")
                .expect("seal channel key"),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[tokio::test]
    async fn database_resolver_requires_the_current_channel_origin() {
        let cipher_impl = cipher();
        let channel_id = Uuid::new_v4();
        let sealed = stored(
            &cipher_impl,
            channel_id,
            "seat-01",
            "https://api.deepseek.com",
            false,
        );
        let cipher_arc: Arc<dyn ChannelCredentialCipher> = Arc::new(cipher_impl);
        let mut matching_connection = connection("deepseek", "https://api.deepseek.com/anthropic");
        matching_connection.channel_id = channel_id;
        let store = Arc::new(FakeStore(vec![sealed]));
        let resolver = DatabaseCredentialResolver::new(store, cipher_arc);
        let key = resolver
            .resolve(&matching_connection)
            .await
            .expect("resolved key");
        assert_eq!(key.as_str(), "sk-test-123");

        let changed_origin = connection("deepseek", "https://other.example.com/anthropic");
        let cipher_impl = cipher();
        let sealed = stored(
            &cipher_impl,
            channel_id,
            "seat-01",
            "https://api.deepseek.com",
            false,
        );
        let cipher_arc: Arc<dyn ChannelCredentialCipher> = Arc::new(cipher_impl);
        let store = Arc::new(FakeStore(vec![sealed]));
        let resolver = DatabaseCredentialResolver::new(store, cipher_arc);
        assert_eq!(
            resolver.resolve(&changed_origin).await.err(),
            Some(DiscoveryError::CredentialUnavailable)
        );
    }

    #[tokio::test]
    async fn database_resolver_skips_disabled_credentials_and_fails_closed_when_all_are_disabled() {
        let cipher_impl = cipher();
        let channel_id = Uuid::new_v4();
        let disabled = stored(
            &cipher_impl,
            channel_id,
            "seat-01",
            "https://api.deepseek.com",
            true,
        );
        let enabled = stored(
            &cipher_impl,
            channel_id,
            "seat-02",
            "https://api.deepseek.com",
            false,
        );
        let cipher_arc: Arc<dyn ChannelCredentialCipher> = Arc::new(cipher_impl);
        let mut target = connection("deepseek", "https://api.deepseek.com");
        target.channel_id = channel_id;
        let resolver = DatabaseCredentialResolver::new(
            Arc::new(FakeStore(vec![disabled, enabled])),
            cipher_arc,
        );
        assert_eq!(
            resolver
                .resolve(&target)
                .await
                .expect("enabled key")
                .as_str(),
            "sk-test-123"
        );

        let cipher_impl = cipher();
        let disabled = stored(
            &cipher_impl,
            channel_id,
            "seat-01",
            "https://api.deepseek.com",
            true,
        );
        let cipher_arc: Arc<dyn ChannelCredentialCipher> = Arc::new(cipher_impl);
        let resolver =
            DatabaseCredentialResolver::new(Arc::new(FakeStore(vec![disabled])), cipher_arc);
        assert_eq!(
            resolver.resolve(&target).await.err(),
            Some(DiscoveryError::CredentialUnavailable)
        );
    }

    #[tokio::test]
    async fn database_resolver_fails_closed_without_a_credential() {
        let cipher: Arc<dyn ChannelCredentialCipher> = Arc::new(cipher());
        let resolver = DatabaseCredentialResolver::new(Arc::new(FakeStore(Vec::new())), cipher);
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
