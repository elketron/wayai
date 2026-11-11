use std::sync::Arc;

use axum::Router;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wayai_access::Access;

use crate::{Shared, WayaiServer};

/// The MCP endpoint at `/mcp`. With `loopback_only`, requests must name a loopback host,
/// which guards a local server against DNS rebinding. Sessions end when `shutdown` is
/// cancelled. The router itself lets every such request in: whoever serves it puts
/// [`Access::protect`] in front, as [`serve`] and the binary do.
pub fn router(shared: Shared, loopback_only: bool, shutdown: &CancellationToken) -> Router {
    let mut config =
        StreamableHttpServerConfig::default().with_cancellation_token(shutdown.child_token());
    if !loopback_only {
        config = config.disable_allowed_hosts();
    }
    let service: StreamableHttpService<WayaiServer, LocalSessionManager> =
        StreamableHttpService::new(
            move || Ok(WayaiServer::new(shared.clone())),
            Arc::default(),
            config,
        );
    Router::new().nest_service("/mcp", service)
}

/// Serves only the MCP endpoint on `listener`, behind `access`, until `shutdown` is cancelled.
///
/// # Errors
/// Returns an error if the listener's address cannot be read or the HTTP server fails.
pub async fn serve(
    shared: Shared,
    access: Access,
    listener: TcpListener,
    shutdown: CancellationToken,
) -> anyhow::Result<()> {
    let loopback_only = listener.local_addr()?.ip().is_loopback();
    let app = access.protect(router(shared, loopback_only, &shutdown));
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown.cancelled_owned())
        .await?;
    Ok(())
}
