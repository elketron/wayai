use std::sync::Arc;

use axum::Router;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wayai_sessions::SessionRegistry;

use crate::{GoldenStore, Shared, TextFinder, WayaiServer};

/// The MCP endpoint at `/mcp` backed by a single fixed compositor. With `loopback_only`,
/// requests must name a loopback host, which guards a local server against DNS rebinding.
/// Sessions end when `shutdown` is cancelled.
pub fn router(shared: Shared, loopback_only: bool, shutdown: &CancellationToken) -> Router {
    mcp_router(
        move || Ok(WayaiServer::new(shared.clone())),
        loopback_only,
        shutdown,
    )
}

/// The MCP endpoint at `/mcp` where each connecting MCP client gets its own compositor
/// session from `registry` (or attaches to a named session via `?session=NAME`).
pub fn sessions_router(
    registry: Arc<SessionRegistry>,
    goldens: Arc<GoldenStore>,
    finder: TextFinder,
    loopback_only: bool,
    shutdown: &CancellationToken,
) -> Router {
    mcp_router(
        move || {
            Ok(WayaiServer::managed(
                Arc::clone(&registry),
                Arc::clone(&goldens),
                finder.clone(),
            ))
        },
        loopback_only,
        shutdown,
    )
}

fn mcp_router(
    factory: impl Fn() -> Result<WayaiServer, std::io::Error> + Send + Sync + 'static,
    loopback_only: bool,
    shutdown: &CancellationToken,
) -> Router {
    let mut config =
        StreamableHttpServerConfig::default().with_cancellation_token(shutdown.child_token());
    if !loopback_only {
        config = config.disable_allowed_hosts();
    }
    let service: StreamableHttpService<WayaiServer, LocalSessionManager> =
        StreamableHttpService::new(factory, Arc::default(), config);
    Router::new().nest_service("/mcp", service)
}

/// Serves only the MCP endpoint (fixed single compositor) on `listener` until `shutdown` is
/// cancelled.
///
/// # Errors
/// Returns an error if the listener's address cannot be read or the HTTP server fails.
pub async fn serve(
    shared: Shared,
    listener: TcpListener,
    shutdown: CancellationToken,
) -> anyhow::Result<()> {
    let loopback_only = listener.local_addr()?.ip().is_loopback();
    let app = router(shared, loopback_only, &shutdown);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown.cancelled_owned())
        .await?;
    Ok(())
}

/// Serves the multi-session MCP endpoint on `listener` until `shutdown` is cancelled.
///
/// # Errors
/// Returns an error if the listener's address cannot be read or the HTTP server fails.
pub async fn serve_sessions(
    registry: Arc<SessionRegistry>,
    goldens: Arc<GoldenStore>,
    finder: TextFinder,
    listener: TcpListener,
    shutdown: CancellationToken,
) -> anyhow::Result<()> {
    let loopback_only = listener.local_addr()?.ip().is_loopback();
    let app = sessions_router(registry, goldens, finder, loopback_only, &shutdown);
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown.cancelled_owned())
        .await?;
    Ok(())
}
