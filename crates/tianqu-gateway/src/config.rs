use std::{net::SocketAddr, path::Path};

use config::{Config, ConfigError, File, FileFormat};
use serde::Deserialize;
use tracing_subscriber::EnvFilter;

const CONFIG_FILE_PATH: &str = "config.toml";

/// Runtime settings loaded from the TOML configuration file.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AppConfig {
    server: ServerConfig,
    logging: LoggingConfig,
    #[serde(default)]
    docs: DocsConfig,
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
        Ok(self)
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
            SocketAddr::from(([127, 0, 0, 1], 8080))
        );
        assert_eq!(config.log_filter(), "tianqu_gateway=info,tower_http=info");
        assert_eq!(config.log_format(), LogFormat::Pretty);
        assert!(config.docs_enabled());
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
}
