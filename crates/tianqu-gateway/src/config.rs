use std::{
    collections::BTreeMap,
    fmt, fs,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    time::Duration,
};

use config::{Config, ConfigError, File, FileFormat};
use serde::Deserialize;
use tracing_subscriber::EnvFilter;
use url::Url;

const CONFIG_FILE_PATH: &str = "config.toml";

/// Runtime settings loaded from the TOML configuration file.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    server: ServerConfig,
    logging: LoggingConfig,
    #[serde(default)]
    docs: DocsConfig,
    #[serde(default)]
    database: Option<DatabaseConfig>,
    #[serde(default)]
    auth: Option<AuthConfig>,
    #[serde(default)]
    assets: AssetsConfig,
    #[serde(default)]
    provider_credentials: BTreeMap<String, ProviderCredentialFileConfig>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct ProviderCredentialFileConfig {
    api_key_file: PathBuf,
    provider: String,
    allowed_origin: Url,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ProviderCredentialSettings {
    pub(crate) api_key_file: PathBuf,
    pub(crate) provider: String,
    pub(crate) allowed_origin: Url,
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
#[serde(transparent)]
struct Secret(String);

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[REDACTED]")
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct DatabaseConfig {
    url: Option<Secret>,
    url_file: Option<PathBuf>,
    #[serde(default = "default_database_connections")]
    max_connections: u32,
}

const fn default_database_connections() -> u32 {
    10
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct AssetsConfig {
    #[serde(default = "default_snapshot_refresh_seconds")]
    refresh_interval_seconds: u64,
    #[serde(default = "default_snapshot_staleness_seconds")]
    max_staleness_seconds: u64,
}

impl Default for AssetsConfig {
    fn default() -> Self {
        Self {
            refresh_interval_seconds: default_snapshot_refresh_seconds(),
            max_staleness_seconds: default_snapshot_staleness_seconds(),
        }
    }
}

const fn default_snapshot_refresh_seconds() -> u64 {
    30
}

const fn default_snapshot_staleness_seconds() -> u64 {
    120
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct AssetSettings {
    pub(crate) refresh_interval: Duration,
    pub(crate) max_staleness: Duration,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct AuthConfig {
    issuer: Url,
    client_id: String,
    client_secret: Option<Secret>,
    client_secret_file: Option<PathBuf>,
    public_origin: Url,
    #[serde(default)]
    trusted_proxies: Vec<IpAddr>,
    bootstrap_subject: Option<String>,
    #[serde(default = "default_idle_minutes")]
    session_idle_minutes: u64,
    #[serde(default = "default_absolute_hours")]
    session_absolute_hours: u64,
    #[serde(default = "default_cookie_secure")]
    cookie_secure: bool,
}

const fn default_idle_minutes() -> u64 {
    30
}

const fn default_absolute_hours() -> u64 {
    8
}

const fn default_cookie_secure() -> bool {
    true
}

#[derive(Clone)]
pub(crate) struct IdentityConfig {
    pub(crate) database_url: String,
    pub(crate) database_max_connections: u32,
    pub(crate) issuer: String,
    pub(crate) client_id: String,
    pub(crate) client_secret: String,
    pub(crate) public_origin: String,
    pub(crate) trusted_proxies: std::collections::BTreeSet<IpAddr>,
    pub(crate) redirect_url: String,
    pub(crate) bootstrap_subject: Option<String>,
    pub(crate) idle_timeout: Duration,
    pub(crate) absolute_timeout: Duration,
    pub(crate) cookie_secure: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct ServerConfig {
    listen_addr: SocketAddr,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct LoggingConfig {
    filter: String,
    #[serde(default)]
    format: LogFormat,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    #[default]
    Pretty,
    Json,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct DocsConfig {
    #[serde(default)]
    enabled: bool,
}

impl AppConfig {
    /// Loads and validates `./config.toml` without environment-variable overrides.
    pub fn load() -> Result<Self, ConfigError> {
        Self::from_file(Path::new(CONFIG_FILE_PATH))
    }

    fn from_file(path: &Path) -> Result<Self, ConfigError> {
        Config::builder()
            .add_source(File::from(path).format(FileFormat::Toml).required(true))
            .build()?
            .try_deserialize::<Self>()?
            .validate()
    }

    #[cfg(test)]
    fn from_toml(source: &str) -> Result<Self, ConfigError> {
        Config::builder()
            .add_source(File::from_str(source, FileFormat::Toml))
            .build()?
            .try_deserialize::<Self>()?
            .validate()
    }

    fn validate(self) -> Result<Self, ConfigError> {
        if self.logging.filter.trim().is_empty() {
            return Err(ConfigError::Message(
                "logging.filter must not be empty".to_owned(),
            ));
        }

        EnvFilter::try_new(&self.logging.filter)
            .map_err(|error| ConfigError::Message(format!("invalid logging.filter: {error}")))?;
        self.validate_identity()?;
        self.validate_assets()?;
        self.validate_provider_credentials()?;
        Ok(self)
    }

    fn validate_provider_credentials(&self) -> Result<(), ConfigError> {
        for (reference, credential) in &self.provider_credentials {
            if reference.is_empty()
                || reference.len() > 200
                || reference.trim() != reference
                || !reference.bytes().all(|byte| (0x21..=0x7e).contains(&byte))
            {
                return Err(ConfigError::Message(
                    "provider_credentials keys must be non-empty visible ASCII references"
                        .to_owned(),
                ));
            }
            if credential.api_key_file.as_os_str().is_empty() {
                return Err(ConfigError::Message(
                    "provider_credentials.api_key_file must not be empty".to_owned(),
                ));
            }
            if credential.provider.is_empty()
                || credential.provider.len() > 100
                || !credential
                    .provider
                    .bytes()
                    .all(|byte| byte.is_ascii_graphic())
            {
                return Err(ConfigError::Message(
                    "provider_credentials.provider must be a stable provider name".to_owned(),
                ));
            }
            let origin = &credential.allowed_origin;
            if !matches!(origin.scheme(), "http" | "https")
                || !origin.username().is_empty()
                || origin.password().is_some()
                || origin.query().is_some()
                || origin.fragment().is_some()
                || !matches!(origin.path(), "" | "/")
            {
                return Err(ConfigError::Message(
                    "provider_credentials.allowed_origin must contain only a scheme, host, and optional port"
                        .to_owned(),
                ));
            }
            if !is_loopback_url(origin)
                && (origin.scheme() != "https" || origin.port_or_known_default() != Some(443))
            {
                return Err(ConfigError::Message(
                    "non-loopback provider credential origins must use HTTPS port 443".to_owned(),
                ));
            }
        }
        Ok(())
    }

    fn validate_assets(&self) -> Result<(), ConfigError> {
        if self.assets.refresh_interval_seconds == 0 || self.assets.max_staleness_seconds == 0 {
            return Err(ConfigError::Message(
                "asset snapshot intervals must be greater than zero".to_owned(),
            ));
        }
        if self.assets.refresh_interval_seconds > self.assets.max_staleness_seconds {
            return Err(ConfigError::Message(
                "assets.refresh_interval_seconds must not exceed assets.max_staleness_seconds"
                    .to_owned(),
            ));
        }
        if self.assets.max_staleness_seconds > 24 * 60 * 60 {
            return Err(ConfigError::Message(
                "assets.max_staleness_seconds must not exceed 24 hours".to_owned(),
            ));
        }
        Ok(())
    }

    fn validate_identity(&self) -> Result<(), ConfigError> {
        let Some(auth) = &self.auth else {
            return Ok(());
        };
        if auth.client_id.trim().is_empty() {
            return Err(ConfigError::Message(
                "auth.client_id must not be empty".to_owned(),
            ));
        }
        validate_secret_source(
            auth.client_secret.as_ref(),
            auth.client_secret_file.as_deref(),
            "auth.client_secret",
            "auth.client_secret_file",
        )?;
        if auth
            .bootstrap_subject
            .as_ref()
            .is_some_and(|subject| subject.trim().is_empty())
        {
            return Err(ConfigError::Message(
                "auth.bootstrap_subject must not be empty when configured".to_owned(),
            ));
        }
        if auth.issuer.query().is_some() || auth.issuer.fragment().is_some() {
            return Err(ConfigError::Message(
                "auth.issuer must not contain a query or fragment".to_owned(),
            ));
        }
        if !auth.issuer.username().is_empty()
            || auth.issuer.password().is_some()
            || !auth.public_origin.username().is_empty()
            || auth.public_origin.password().is_some()
        {
            return Err(ConfigError::Message(
                "auth URLs must not contain user information".to_owned(),
            ));
        }
        if (!is_loopback_url(&auth.issuer) && auth.issuer.scheme() != "https")
            || (!is_loopback_url(&auth.public_origin) && auth.public_origin.scheme() != "https")
        {
            return Err(ConfigError::Message(
                "non-loopback auth.issuer and auth.public_origin must use HTTPS".to_owned(),
            ));
        }
        if auth.public_origin.path() != "/" && !auth.public_origin.path().is_empty()
            || auth.public_origin.query().is_some()
            || auth.public_origin.fragment().is_some()
            || auth.public_origin.cannot_be_a_base()
        {
            return Err(ConfigError::Message(
                "auth.public_origin must contain only a scheme, host and optional port".to_owned(),
            ));
        }
        if auth.session_idle_minutes == 0 || auth.session_absolute_hours == 0 {
            return Err(ConfigError::Message(
                "auth session timeouts must be greater than zero".to_owned(),
            ));
        }
        let idle_seconds = auth.session_idle_minutes.saturating_mul(60);
        let absolute_seconds = auth.session_absolute_hours.saturating_mul(60 * 60);
        if idle_seconds > absolute_seconds {
            return Err(ConfigError::Message(
                "auth.session_idle_minutes must not exceed the absolute timeout".to_owned(),
            ));
        }
        const MAX_IDLE_SECONDS: u64 = 7 * 24 * 60 * 60;
        const MAX_ABSOLUTE_SECONDS: u64 = 30 * 24 * 60 * 60;
        if idle_seconds > MAX_IDLE_SECONDS || absolute_seconds > MAX_ABSOLUTE_SECONDS {
            return Err(ConfigError::Message(
                "auth session timeouts exceed the allowed 7-day idle or 30-day absolute maximum"
                    .to_owned(),
            ));
        }
        if !auth.cookie_secure
            && (!is_loopback_url(&auth.public_origin) || !self.listen_addr().ip().is_loopback())
        {
            return Err(ConfigError::Message(
                "auth.cookie_secure=false is only allowed for loopback development".to_owned(),
            ));
        }
        if let Some(database) = &self.database {
            validate_secret_source(
                database.url.as_ref(),
                database.url_file.as_deref(),
                "database.url",
                "database.url_file",
            )?;
            if database.max_connections == 0 {
                return Err(ConfigError::Message(
                    "database.max_connections must be positive".to_owned(),
                ));
            }
        }
        let loopback_deployment =
            self.listen_addr().ip().is_loopback() && is_loopback_url(&auth.public_origin);
        if !loopback_deployment
            && (auth.client_secret_file.is_none()
                || self
                    .database
                    .as_ref()
                    .is_none_or(|db| db.url_file.is_none()))
        {
            return Err(ConfigError::Message(
                "non-loopback deployments require database.url_file and auth.client_secret_file"
                    .to_owned(),
            ));
        }
        Ok(())
    }

    pub(crate) fn identity_config(&self) -> Result<IdentityConfig, ConfigError> {
        self.validate_identity()?;
        let auth = self.auth.as_ref().ok_or_else(|| {
            ConfigError::Message(
                "[auth] is required; anonymous admin access is disabled".to_owned(),
            )
        })?;
        let database = self.database.as_ref().ok_or_else(|| {
            ConfigError::Message("[database] is required for identity storage".to_owned())
        })?;
        let public_origin = auth.public_origin.origin().ascii_serialization();
        let database_url = resolve_secret(database.url.as_ref(), database.url_file.as_deref())?;
        let client_secret = resolve_secret(
            auth.client_secret.as_ref(),
            auth.client_secret_file.as_deref(),
        )?;

        Ok(IdentityConfig {
            database_url,
            database_max_connections: database.max_connections,
            issuer: auth.issuer.as_str().to_owned(),
            client_id: auth.client_id.clone(),
            client_secret,
            redirect_url: format!("{public_origin}/auth/callback"),
            public_origin,
            trusted_proxies: auth.trusted_proxies.iter().copied().collect(),
            bootstrap_subject: auth.bootstrap_subject.clone(),
            idle_timeout: Duration::from_secs(auth.session_idle_minutes.saturating_mul(60)),
            absolute_timeout: Duration::from_secs(
                auth.session_absolute_hours.saturating_mul(60 * 60),
            ),
            cookie_secure: auth.cookie_secure,
        })
    }

    #[must_use]
    pub const fn listen_addr(&self) -> SocketAddr {
        self.server.listen_addr
    }

    #[must_use]
    pub fn log_filter(&self) -> &str {
        &self.logging.filter
    }

    #[must_use]
    pub const fn log_format(&self) -> LogFormat {
        self.logging.format
    }

    #[must_use]
    pub const fn docs_enabled(&self) -> bool {
        self.docs.enabled
    }

    #[must_use]
    pub(crate) fn provider_credential_settings(
        &self,
    ) -> BTreeMap<String, ProviderCredentialSettings> {
        self.provider_credentials
            .iter()
            .map(|(reference, config)| {
                (
                    reference.clone(),
                    ProviderCredentialSettings {
                        api_key_file: config.api_key_file.clone(),
                        provider: config.provider.clone(),
                        allowed_origin: config.allowed_origin.clone(),
                    },
                )
            })
            .collect()
    }

    #[must_use]
    pub(crate) const fn asset_settings(&self) -> AssetSettings {
        AssetSettings {
            refresh_interval: Duration::from_secs(self.assets.refresh_interval_seconds),
            max_staleness: Duration::from_secs(self.assets.max_staleness_seconds),
        }
    }
}

fn validate_secret_source(
    inline: Option<&Secret>,
    file: Option<&Path>,
    inline_name: &str,
    file_name: &str,
) -> Result<(), ConfigError> {
    match (inline, file) {
        (Some(secret), None) if !secret.0.is_empty() => Ok(()),
        (None, Some(path)) if !path.as_os_str().is_empty() => Ok(()),
        _ => Err(ConfigError::Message(format!(
            "configure exactly one non-empty {inline_name} or {file_name}"
        ))),
    }
}

fn resolve_secret(inline: Option<&Secret>, file: Option<&Path>) -> Result<String, ConfigError> {
    let value = match (inline, file) {
        (Some(secret), None) => secret.0.clone(),
        (None, Some(path)) => fs::read_to_string(path).map_err(|_| {
            ConfigError::Message("failed to read a configured identity secret file".to_owned())
        })?,
        _ => {
            return Err(ConfigError::Message(
                "identity secret source is ambiguous or missing".to_owned(),
            ));
        }
    };
    let value = value.trim_end_matches(['\r', '\n']).to_owned();
    if value.is_empty() {
        return Err(ConfigError::Message(
            "identity secret must not be empty".to_owned(),
        ));
    }
    Ok(value)
}

fn is_loopback_url(url: &Url) -> bool {
    let loopback_host = url.host_str().is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|address| address.is_loopback())
    });
    loopback_host && matches!(url.scheme(), "http" | "https")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_config_is_valid_for_local_development() {
        let config = AppConfig::from_toml(include_str!("../../../config.example.toml"))
            .expect("example configuration should load");

        assert_eq!(
            config.listen_addr(),
            SocketAddr::from(([127, 0, 0, 1], 9090))
        );
        assert_eq!(config.log_filter(), "tianqu_gateway=info,tower_http=info");
        assert_eq!(config.log_format(), LogFormat::Pretty);
        assert!(config.docs_enabled());
        let identity = config
            .identity_config()
            .expect("example identity configuration should be valid");
        assert_eq!(identity.issuer, "http://127.0.0.1:5556/dex");
        assert_eq!(identity.public_origin, "http://127.0.0.1:5173");
        assert_eq!(identity.redirect_url, "http://127.0.0.1:5173/auth/callback");
        assert!(!identity.cookie_secure);
        assert!(!format!("{config:?}").contains("local-dex-client-secret"));
        assert!(!format!("{config:?}").contains("postgres://tianqu:tianqu"));
    }

    #[test]
    fn explicit_toml_values_are_loaded() {
        let config = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "0.0.0.0:3000"

            [logging]
            filter = "debug"
            "#,
        )
        .expect("explicit configuration should load");

        assert_eq!(config.listen_addr(), SocketAddr::from(([0, 0, 0, 0], 3000)));
        assert_eq!(config.log_filter(), "debug");
        assert_eq!(config.log_format(), LogFormat::Pretty);
        assert!(!config.docs_enabled());
    }

    #[test]
    fn explicit_json_log_format_is_loaded() {
        let config = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"

            [logging]
            filter = "info"
            format = "json"
            "#,
        )
        .expect("json log format should load");

        assert_eq!(config.log_format(), LogFormat::Json);
    }

    #[test]
    fn provider_credential_files_are_mapped_without_exposing_key_material() {
        let config = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"

            [logging]
            filter = "info"

            [provider_credentials."providers/deepseek"]
            api_key_file = "/run/secrets/deepseek-api-key"
            provider = "deepseek"
            allowed_origin = "https://api.deepseek.com"
            "#,
        )
        .expect("provider credential mapping should load");

        let settings = config.provider_credential_settings();
        let credential = settings.get("providers/deepseek").expect("credential");
        assert_eq!(
            credential.api_key_file,
            PathBuf::from("/run/secrets/deepseek-api-key")
        );
        assert_eq!(credential.provider, "deepseek");
        assert_eq!(
            credential.allowed_origin.as_str(),
            "https://api.deepseek.com/"
        );
    }

    #[test]
    fn invalid_provider_credential_reference_is_rejected() {
        let error = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"

            [logging]
            filter = "info"

            [provider_credentials."providers/with space"]
            api_key_file = "/run/secrets/provider-key"
            provider = "deepseek"
            allowed_origin = "https://api.deepseek.com"
            "#,
        )
        .expect_err("invalid credential reference should be rejected");

        assert!(error.to_string().contains("provider_credentials"));
    }

    #[test]
    fn provider_credential_origin_must_be_explicitly_safe() {
        let error = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"

            [logging]
            filter = "info"

            [provider_credentials."providers/deepseek"]
            api_key_file = "/run/secrets/deepseek-api-key"
            provider = "deepseek"
            allowed_origin = "http://api.deepseek.com"
            "#,
        )
        .expect_err("insecure credential origin should be rejected");

        assert!(error.to_string().contains("HTTPS port 443"));
    }

    #[test]
    fn invalid_log_format_is_rejected() {
        let error = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"

            [logging]
            filter = "info"
            format = "xml"
            "#,
        )
        .expect_err("invalid log format should be rejected");

        assert!(error.to_string().contains("format"));
    }

    #[test]
    fn missing_required_sections_are_rejected() {
        let result = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"
            "#,
        );

        assert!(result.is_err());
    }

    #[test]
    fn unknown_fields_are_rejected() {
        let result = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"
            port = 8080

            [logging]
            filter = "info"
            "#,
        );

        assert!(result.is_err());
    }

    #[test]
    fn malformed_toml_is_rejected() {
        let result = AppConfig::from_toml("[server\nlisten_addr = 8080");

        assert!(result.is_err());
    }

    #[test]
    fn invalid_listen_address_is_rejected() {
        let result = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "not-a-socket-address"

            [logging]
            filter = "info"
            "#,
        );

        assert!(result.is_err());
    }

    #[test]
    fn blank_log_filter_is_rejected() {
        let result = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"

            [logging]
            filter = "  "
            "#,
        );

        assert!(result.is_err());
    }

    #[test]
    fn invalid_log_filter_is_rejected_with_its_config_key() {
        let error = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"

            [logging]
            filter = "tianqu_gateway=not-a-level"
            "#,
        )
        .expect_err("invalid log filter should be rejected");

        assert!(error.to_string().contains("logging.filter"));
    }

    #[test]
    fn missing_explicit_file_is_rejected() {
        let result =
            AppConfig::from_file(Path::new("target/test-data/definitely-missing-config.toml"));

        assert!(result.is_err());
    }

    #[test]
    fn identity_configuration_is_required_before_startup() {
        let config = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"
            [logging]
            filter = "info"
            "#,
        )
        .expect("baseline sections should parse");

        assert!(config.identity_config().is_err());
    }

    #[test]
    fn non_loopback_deployments_require_secret_files() {
        let result = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "0.0.0.0:8080"
            [logging]
            filter = "info"
            [database]
            url = "postgres://user:password@database.internal/tianqu"
            [auth]
            issuer = "https://dex.example.com"
            client_id = "tianqu"
            client_secret = "inline-secret"
            public_origin = "https://tianqu.example.com"
            "#,
        )
        .expect_err("inline production secrets should be rejected");

        assert!(result.to_string().contains("url_file"));
    }

    #[test]
    fn secret_files_are_resolved_without_retaining_newlines() {
        let directory = Path::new("target/test-data/identity-secrets");
        fs::create_dir_all(directory).expect("test secret directory should be created");
        let database_file = directory.join("database-url");
        let client_file = directory.join("dex-client-secret");
        fs::write(&database_file, "postgres://secret-db/tianqu\n")
            .expect("database secret should be written");
        fs::write(&client_file, "file-client-secret\r\n").expect("client secret should be written");
        let source = format!(
            r#"
            [server]
            listen_addr = "0.0.0.0:8080"
            [logging]
            filter = "info"
            [database]
            url_file = "{}"
            [auth]
            issuer = "https://dex.example.com"
            client_id = "tianqu"
            client_secret_file = "{}"
            public_origin = "https://tianqu.example.com"
            "#,
            database_file.display(),
            client_file.display()
        );
        let config = AppConfig::from_toml(&source).expect("secret-file configuration should load");
        let identity = config.identity_config().expect("secrets should resolve");

        assert_eq!(identity.database_url, "postgres://secret-db/tianqu");
        assert_eq!(identity.client_secret, "file-client-secret");
    }

    #[test]
    fn snapshot_reconciliation_must_be_more_frequent_than_the_stale_limit() {
        let result = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"
            [logging]
            filter = "info"
            [assets]
            refresh_interval_seconds = 120
            max_staleness_seconds = 30
            "#,
        )
        .expect_err("an always-stale refresh policy should be rejected");

        assert!(result.to_string().contains("refresh_interval_seconds"));
    }

    #[test]
    fn excessive_session_timeouts_are_rejected_at_startup() {
        let result = AppConfig::from_toml(
            r#"
            [server]
            listen_addr = "127.0.0.1:8080"
            [logging]
            filter = "info"
            [database]
            url = "postgres://localhost/tianqu"
            [auth]
            issuer = "http://127.0.0.1:5556/dex"
            client_id = "tianqu"
            client_secret = "local"
            public_origin = "http://127.0.0.1:5173"
            cookie_secure = false
            session_absolute_hours = 1000000
            "#,
        )
        .expect_err("excessive timeout should be rejected");

        assert!(result.to_string().contains("30-day"));
    }
}
