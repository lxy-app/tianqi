use std::{collections::BTreeMap, path::Path, time::Duration};

use async_trait::async_trait;
use tokio::io::AsyncReadExt;

use crate::{
    application::asset::{CredentialResolver, DiscoveryError, ProviderApiKey, ProviderConnection},
    config::ProviderCredentialSettings,
};

const MAX_CREDENTIAL_BYTES: usize = 16 * 1024;
const CREDENTIAL_READ_TIMEOUT: Duration = Duration::from_secs(3);

/// Resolves opaque references only for their configured Provider and origin.
/// Files are deliberately reopened for every resolution so rotations take effect
/// without caching secret material in this adapter.
pub(crate) struct FileCredentialResolver {
    settings: BTreeMap<String, ProviderCredentialSettings>,
}

impl FileCredentialResolver {
    pub(crate) fn new(settings: BTreeMap<String, ProviderCredentialSettings>) -> Self {
        Self { settings }
    }

    fn settings_for<'a>(
        &'a self,
        connection: &ProviderConnection,
    ) -> Result<&'a ProviderCredentialSettings, DiscoveryError> {
        let settings = self
            .settings
            .get(&connection.credential_ref)
            .ok_or(DiscoveryError::CredentialUnavailable)?;
        let connection_origin = connection.base_url.url().origin().ascii_serialization();
        let allowed_origin = settings.allowed_origin.origin().ascii_serialization();
        if connection.provider_name != settings.provider || connection_origin != allowed_origin {
            return Err(DiscoveryError::CredentialUnavailable);
        }
        Ok(settings)
    }

    async fn read(
        &self,
        connection: &ProviderConnection,
    ) -> Result<ProviderApiKey, DiscoveryError> {
        // Binding checks deliberately precede every filesystem operation.
        let settings = self.settings_for(connection)?;
        let bytes = tokio::time::timeout(
            CREDENTIAL_READ_TIMEOUT,
            read_bounded(&settings.api_key_file),
        )
        .await
        .map_err(|_| DiscoveryError::CredentialUnavailable)??;
        parse_credential(bytes)
    }
}

async fn read_bounded(path: &Path) -> Result<Vec<u8>, DiscoveryError> {
    let file = tokio::fs::File::open(path)
        .await
        .map_err(|_| DiscoveryError::CredentialUnavailable)?;
    let mut bytes = Vec::with_capacity(MAX_CREDENTIAL_BYTES + 1);
    file.take((MAX_CREDENTIAL_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| DiscoveryError::CredentialUnavailable)?;
    if bytes.len() > MAX_CREDENTIAL_BYTES {
        return Err(DiscoveryError::CredentialUnavailable);
    }
    Ok(bytes)
}

fn parse_credential(mut bytes: Vec<u8>) -> Result<ProviderApiKey, DiscoveryError> {
    while matches!(bytes.last(), Some(b'\r' | b'\n')) {
        bytes.pop();
    }
    if bytes.is_empty() || !bytes.iter().all(|byte| (0x21..=0x7e).contains(byte)) {
        return Err(DiscoveryError::CredentialUnavailable);
    }
    let value = std::str::from_utf8(&bytes)
        .map_err(|_| DiscoveryError::CredentialUnavailable)?
        .to_owned();
    Ok(ProviderApiKey::new(value))
}

#[async_trait]
impl CredentialResolver for FileCredentialResolver {
    async fn resolve(
        &self,
        connection: &ProviderConnection,
    ) -> Result<ProviderApiKey, DiscoveryError> {
        self.read(connection).await
    }
}

#[cfg(test)]
mod tests {
    use std::{
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    use uuid::Uuid;

    use super::*;
    use crate::domain::asset::{ProviderBaseUrl, ProviderProtocol};

    static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

    struct CredentialFile {
        path: PathBuf,
    }

    impl CredentialFile {
        fn new(contents: &[u8]) -> Self {
            let sequence = NEXT_FILE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "tianqu-credential-{}-{sequence}",
                std::process::id()
            ));
            std::fs::write(&path, contents).expect("create test credential");
            Self { path }
        }

        fn resolver(&self) -> FileCredentialResolver {
            resolver_for_path(self.path.clone())
        }
    }

    impl Drop for CredentialFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    fn resolver_for_path(api_key_file: PathBuf) -> FileCredentialResolver {
        FileCredentialResolver::new(BTreeMap::from([(
            "providers/exact".to_owned(),
            ProviderCredentialSettings {
                api_key_file,
                provider: "deepseek".to_owned(),
                allowed_origin: "https://api.deepseek.com"
                    .parse()
                    .expect("valid allowed origin"),
            },
        )]))
    }

    fn connection(provider_name: &str, base_url: &str, credential_ref: &str) -> ProviderConnection {
        ProviderConnection {
            provider_id: Uuid::nil(),
            provider_name: provider_name.to_owned(),
            version: 1,
            protocol: ProviderProtocol::OpenAiCompatible,
            base_url: ProviderBaseUrl::parse(base_url).expect("valid test base URL"),
            credential_ref: credential_ref.to_owned(),
        }
    }

    fn exact_connection() -> ProviderConnection {
        connection("deepseek", "https://api.deepseek.com/v1", "providers/exact")
    }

    async fn resolve(
        resolver: &FileCredentialResolver,
        connection: &ProviderConnection,
    ) -> Result<ProviderApiKey, DiscoveryError> {
        resolver.resolve(connection).await
    }

    #[tokio::test]
    async fn exact_binding_rereads_files_and_strips_only_trailing_newlines() {
        let file = CredentialFile::new(b"first-secret\r\n");
        let resolver = file.resolver();
        let exact = exact_connection();
        let credential = resolve(&resolver, &exact)
            .await
            .expect("resolve first credential");
        assert_eq!(credential.as_str(), "first-secret");

        std::fs::write(&file.path, b"rotated-secret\n").expect("rotate test credential");
        let credential = resolve(&resolver, &exact)
            .await
            .expect("resolve rotated credential");
        assert_eq!(credential.as_str(), "rotated-secret");
        let unknown = connection("deepseek", "https://api.deepseek.com/v1", "providers/other");
        assert!(matches!(
            resolve(&resolver, &unknown).await,
            Err(DiscoveryError::CredentialUnavailable)
        ));
    }

    #[tokio::test]
    async fn credential_reference_cannot_be_reused_by_another_provider_or_origin() {
        let file = CredentialFile::new(b"bound-secret");
        let resolver = file.resolver();
        let wrong_provider = connection(
            "another-provider",
            "https://api.deepseek.com/v1",
            "providers/exact",
        );
        let attacker_origin =
            connection("deepseek", "https://attacker.example/v1", "providers/exact");

        for candidate in [wrong_provider, attacker_origin] {
            assert!(resolver.settings_for(&candidate).is_err());
            assert!(matches!(
                resolve(&resolver, &candidate).await,
                Err(DiscoveryError::CredentialUnavailable)
            ));
        }
    }

    #[tokio::test]
    async fn binding_mismatch_is_rejected_before_touching_a_deleted_file() {
        let file = CredentialFile::new(b"secret-that-must-not-be-read");
        std::fs::remove_file(&file.path).expect("delete credential before resolution");
        let resolver = file.resolver();
        let wrong_provider = connection(
            "another-provider",
            "https://api.deepseek.com/v1",
            "providers/exact",
        );
        let attacker_origin =
            connection("deepseek", "https://attacker.example/v1", "providers/exact");

        for candidate in [wrong_provider, attacker_origin] {
            // The pure binding check fails before read() can reach File::open;
            // the deleted path also guards against accidentally moving I/O earlier.
            assert!(resolver.settings_for(&candidate).is_err());
            assert!(matches!(
                resolve(&resolver, &candidate).await,
                Err(DiscoveryError::CredentialUnavailable)
            ));
        }
    }

    #[tokio::test]
    async fn invalid_empty_non_ascii_and_whitespace_credentials_are_rejected() {
        for contents in [
            &b""[..],
            &b"\r\n"[..],
            &b"has space"[..],
            &b"tab\tsecret"[..],
            &b"\xffsecret"[..],
            &b"secret\ninside"[..],
        ] {
            let file = CredentialFile::new(contents);
            assert!(matches!(
                resolve(&file.resolver(), &exact_connection()).await,
                Err(DiscoveryError::CredentialUnavailable)
            ));
        }
    }

    #[tokio::test]
    async fn oversized_and_missing_files_are_unavailable() {
        let contents = vec![b'a'; MAX_CREDENTIAL_BYTES + 1];
        let file = CredentialFile::new(&contents);
        assert!(matches!(
            resolve(&file.resolver(), &exact_connection()).await,
            Err(DiscoveryError::CredentialUnavailable)
        ));

        let missing = resolver_for_path(file.path.with_extension("missing"));
        assert!(matches!(
            resolve(&missing, &exact_connection()).await,
            Err(DiscoveryError::CredentialUnavailable)
        ));
    }

    #[test]
    fn maximum_length_visible_ascii_credential_is_accepted() {
        let credential =
            parse_credential(vec![b'x'; MAX_CREDENTIAL_BYTES]).expect("maximum length is valid");
        assert_eq!(credential.as_str().len(), MAX_CREDENTIAL_BYTES);
    }
}
