use std::{
    collections::BTreeSet,
    net::IpAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::application::{
    control::ServiceMetadata,
    identity::{
        AuthService, AuthSettings, AuthStore, DirectoryService, DirectoryStore,
        IdentityApplicationError, OidcProvider,
    },
};

#[derive(Clone, Debug)]
pub(crate) struct HttpAuthSettings {
    pub(crate) public_origin: String,
    pub(crate) cookie_secure: bool,
    pub(crate) trusted_proxies: BTreeSet<IpAddr>,
}

/// Shared process state with explicit application services, never a generic
/// service locator. The dependency-free constructor fails closed and is used by
/// system-route tests; production services are injected by `app::run`.
#[derive(Clone)]
pub struct AppState {
    ready: Arc<AtomicBool>,
    service_metadata: ServiceMetadata,
    auth: Option<AuthService>,
    directory: Option<DirectoryService>,
    http_auth: HttpAuthSettings,
}

impl AppState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub(crate) fn with_identity_services(
        provider: Arc<dyn OidcProvider>,
        auth_store: Arc<dyn AuthStore>,
        directory_store: Arc<dyn DirectoryStore>,
        auth_settings: AuthSettings,
        http_auth: HttpAuthSettings,
    ) -> Self {
        Self {
            auth: Some(AuthService::new(provider, auth_store, auth_settings)),
            directory: Some(DirectoryService::new(directory_store)),
            http_auth,
            ..Self::default()
        }
    }

    #[must_use]
    pub(crate) const fn service_metadata(&self) -> ServiceMetadata {
        self.service_metadata
    }

    pub(crate) fn auth(&self) -> Result<&AuthService, IdentityApplicationError> {
        self.auth
            .as_ref()
            .ok_or(IdentityApplicationError::StoreUnavailable)
    }

    pub(crate) fn directory(&self) -> Result<&DirectoryService, IdentityApplicationError> {
        self.directory
            .as_ref()
            .ok_or(IdentityApplicationError::StoreUnavailable)
    }

    #[must_use]
    pub(crate) const fn http_auth(&self) -> &HttpAuthSettings {
        &self.http_auth
    }

    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    pub fn begin_shutdown(&self) {
        self.ready.store(false, Ordering::Release);
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            ready: Arc::new(AtomicBool::new(true)),
            service_metadata: ServiceMetadata::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ),
            auth: None,
            directory: None,
            http_auth: HttpAuthSettings {
                public_origin: "http://127.0.0.1:8080".to_owned(),
                cookie_secure: false,
                trusted_proxies: BTreeSet::new(),
            },
        }
    }
}
