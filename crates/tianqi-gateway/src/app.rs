use std::{error::Error, io, sync::Arc, time::Duration};

use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

use crate::{
    adapter::{
        inbound::http::router::build_router_with_docs,
        outbound::{
            credential::{DatabaseCredentialResolver, MasterKeyCipher},
            oidc::{DexOidcClient, DexOidcConfig},
            postgres::PostgresStore,
            provider::{HttpChannelModelDiscovery, HttpMessagesProvider},
            provider_target::DnsChannelTargetValidator,
            rest::HttpMcpRestExecutor,
        },
    },
    application::{
        asset::{
            AssetChangeNotifier, AssetService, AssetSnapshotService, AssetSnapshotStore,
            AssetStore, ChannelCredentialCipher, DiscoverChannelModels, DiscoveryAuditStore,
            LocalAssetChangeNotifier, run_snapshot_worker,
        },
        identity::{AuthSettings, AuthStore, DirectoryStore, OidcProvider, tenant::TenantService},
        llm::{
            AccessTokenVerifier, AnthropicProvider, ApiKeyService, ApiKeyStore,
            DataPlaneAuthenticator, DataPlaneIdentityStore, GovernanceService, GovernanceStore,
            MessageCredentialResolver, MessageStore, MessagesService, MessagesTimeouts,
        },
        mcp::{
            McpControlService, McpDataPlaneService, McpExecutionStore, McpRestExecutor,
            McpTargetValidator,
        },
    },
    config::AppConfig,
    state::{AppState, HttpAuthSettings, LlmServices},
};

/// Binds the HTTP listener and serves requests until Ctrl-C or SIGTERM.
pub async fn run(config: &AppConfig) -> Result<(), Box<dyn Error + Send + Sync>> {
    let identity = config.identity_config()?;
    let pool = PgPoolOptions::new()
        .max_connections(identity.database_max_connections)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&identity.database_url)
        .await
        .map_err(|_| io::Error::other("failed to connect to the identity database"))?;
    let store = Arc::new(PostgresStore::new(pool));
    store.migrate().await.map_err(identity_migration_error)?;
    let oidc = Arc::new(
        DexOidcClient::discover(DexOidcConfig {
            issuer: identity.issuer.clone(),
            client_id: identity.client_id,
            client_secret: identity.client_secret,
            redirect_url: identity.redirect_url,
        })
        .await
        .map_err(|_| io::Error::other("failed to initialize Dex OIDC discovery"))?,
    );
    let auth_store: Arc<dyn AuthStore> = store.clone();
    let directory_store: Arc<dyn DirectoryStore> = store.clone();
    let provider: Arc<dyn OidcProvider> = oidc.clone();
    let asset_settings = config.asset_settings();
    let target_validator = Arc::new(DnsChannelTargetValidator);
    let credential_cipher: Arc<dyn ChannelCredentialCipher> = Arc::new(
        MasterKeyCipher::new(
            config
                .provider_credential_master_key()
                .map_err(|_| io::Error::other("failed to load the credential master key"))?,
        )
        .map_err(|_| io::Error::other("failed to initialize the credential cipher"))?,
    );
    let snapshot_store: Arc<dyn AssetSnapshotStore> = store.clone();
    let asset_snapshot = Arc::new(AssetSnapshotService::new(
        snapshot_store,
        target_validator.clone(),
        asset_settings.max_staleness,
    ));
    asset_snapshot
        .refresh()
        .await
        .map_err(|_| io::Error::other("failed to load the initial asset snapshot"))?;
    let (notifier, notifications) = LocalAssetChangeNotifier::new();
    let notifier: Arc<dyn AssetChangeNotifier> = Arc::new(notifier);
    let asset_store: Arc<dyn AssetStore> = store.clone();
    let discovery_backend = Arc::new(
        HttpChannelModelDiscovery::new()
            .map_err(|_| io::Error::other("failed to initialize provider model discovery"))?,
    );
    let credential_resolver = Arc::new(DatabaseCredentialResolver::new(
        asset_store.clone(),
        credential_cipher.clone(),
    ));
    let discovery_audit: Arc<dyn DiscoveryAuditStore> = store.clone();
    let model_discovery = DiscoverChannelModels::new(
        asset_store.clone(),
        credential_resolver.clone(),
        discovery_backend,
        target_validator.clone(),
        discovery_audit,
    );
    let mcp_target_validator: Arc<dyn McpTargetValidator> = target_validator.clone();
    let mcp_control = McpControlService::new(store.clone(), mcp_target_validator, notifier.clone());
    let mcp_execution_store: Arc<dyn McpExecutionStore> = store.clone();
    let mcp_executor: Arc<dyn McpRestExecutor> = Arc::new(
        HttpMcpRestExecutor::new()
            .map_err(|_| io::Error::other("failed to initialize MCP REST executor"))?,
    );
    let mcp_data_plane =
        McpDataPlaneService::new(asset_snapshot.clone(), mcp_execution_store, mcp_executor);
    let assets = AssetService::new(
        asset_store,
        notifier.clone(),
        target_validator,
        credential_cipher,
    );
    let messages_provider: Arc<dyn AnthropicProvider> = Arc::new(
        HttpMessagesProvider::new()
            .map_err(|_| io::Error::other("failed to initialize Messages provider"))?,
    );
    let access_tokens: Arc<dyn AccessTokenVerifier> = oidc;
    let data_plane_identities: Arc<dyn DataPlaneIdentityStore> = store.clone();
    let message_store: Arc<dyn MessageStore> = store.clone();
    let message_credentials: Arc<dyn MessageCredentialResolver> = credential_resolver;
    let api_key_store: Arc<dyn ApiKeyStore> = store.clone();
    let tenants = TenantService::new(store.clone()).with_change_notifier(notifier);
    let governance_store: Arc<dyn GovernanceStore> = store;
    let llm = LlmServices {
        authenticator: DataPlaneAuthenticator::new(access_tokens, data_plane_identities),
        messages: MessagesService::new(
            asset_snapshot.clone(),
            message_store,
            message_credentials,
            messages_provider,
            64,
            MessagesTimeouts {
                idle: Duration::from_secs(60),
                total: Duration::from_secs(15 * 60),
            },
        ),
        api_keys: ApiKeyService::new(api_key_store),
        governance: GovernanceService::new(governance_store),
    };
    let state = AppState::with_identity_services(
        provider,
        auth_store,
        directory_store,
        AuthSettings {
            issuer: identity.issuer,
            bootstrap_subject: identity.bootstrap_subject,
            idle_timeout: identity.idle_timeout,
            absolute_timeout: identity.absolute_timeout,
        },
        HttpAuthSettings {
            public_origin: identity.public_origin,
            cookie_secure: identity.cookie_secure,
            trusted_proxies: identity.trusted_proxies,
        },
    )
    .with_tenant_service(tenants)
    .with_asset_services(assets, asset_snapshot.clone())
    .with_model_discovery(model_discovery)
    .with_mcp_control(mcp_control)
    .with_mcp_data_plane(mcp_data_plane)
    .with_llm_services(llm);

    let listener = TcpListener::bind(config.listen_addr()).await?;
    let local_addr = listener.local_addr()?;
    let (shutdown_sender, shutdown_receiver) = tokio::sync::watch::channel(false);
    let mut snapshot_worker = tokio::spawn(run_snapshot_worker(
        asset_snapshot,
        notifications,
        shutdown_receiver,
        asset_settings.refresh_interval,
    ));

    tracing::info!(%local_addr, "Tianqi AI Gateway is listening");

    let serve_result = axum::serve(
        listener,
        build_router_with_docs(state.clone(), config.docs_enabled())
            .into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal(state))
    .await;
    let _ = shutdown_sender.send(true);
    if tokio::time::timeout(Duration::from_secs(5), &mut snapshot_worker)
        .await
        .is_err()
    {
        snapshot_worker.abort();
    }
    serve_result?;
    Ok(())
}

fn identity_migration_error(error: sqlx::migrate::MigrateError) -> io::Error {
    io::Error::other(format!("failed to migrate the identity database: {error}"))
}

async fn shutdown_signal(state: AppState) {
    wait_for_shutdown_signal().await;
    state.begin_shutdown();
    tracing::info!("shutdown signal received; waiting for in-flight requests");
}

#[cfg(unix)]
async fn wait_for_shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};

    match signal(SignalKind::terminate()) {
        Ok(mut terminate) => {
            tokio::select! {
                result = tokio::signal::ctrl_c() => {
                    if let Err(error) = result {
                        tracing::warn!(%error, "failed to listen for Ctrl-C");
                    }
                }
                () = wait_for_sigterm(&mut terminate) => {}
            }
        }
        Err(error) => {
            tracing::warn!(%error, "failed to register SIGTERM handler");
            if let Err(error) = tokio::signal::ctrl_c().await {
                tracing::warn!(%error, "failed to listen for Ctrl-C");
            }
        }
    }
}

#[cfg(unix)]
async fn wait_for_sigterm(signal: &mut tokio::signal::unix::Signal) {
    signal.recv().await;
}

#[cfg(not(unix))]
async fn wait_for_shutdown_signal() {
    if let Err(error) = tokio::signal::ctrl_c().await {
        tracing::warn!(%error, "failed to listen for Ctrl-C");
    }
}

#[cfg(test)]
mod tests {
    use sqlx::migrate::MigrateError;

    use super::identity_migration_error;

    #[test]
    fn migration_startup_error_identifies_modified_migration() {
        let error = identity_migration_error(MigrateError::VersionMismatch(20261212000000));

        assert_eq!(
            error.to_string(),
            "failed to migrate the identity database: migration 20261212000000 was previously applied but has been modified"
        );
    }
}
