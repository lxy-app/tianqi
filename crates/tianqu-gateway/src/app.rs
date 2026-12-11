use tokio::net::TcpListener;

use crate::{
    adapter::inbound::http::router::build_router_with_docs, config::AppConfig, state::AppState,
};

/// Binds the HTTP listener and serves requests until Ctrl-C or SIGTERM.
pub async fn run(config: &AppConfig) -> std::io::Result<()> {
    let state = AppState::new();
    let listener = TcpListener::bind(config.listen_addr()).await?;
    let local_addr = listener.local_addr()?;
    tracing::info!(%local_addr, "Tianqu AI Gateway is listening");

    axum::serve(
        listener,
        build_router_with_docs(state.clone(), config.docs_enabled()),
    )
    .with_graceful_shutdown(shutdown_signal(state))
    .await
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
