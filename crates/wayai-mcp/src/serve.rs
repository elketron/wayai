use std::sync::Arc;

use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wayai_core::CommandSink;

use crate::WayaiServer;

/// Serves the MCP endpoint at `/mcp` on `listener` until `shutdown` is cancelled.
///
/// # Errors
/// Returns an error if the listener's address cannot be read or the HTTP server fails.
pub async fn serve(
    sink: Arc<dyn CommandSink>,
    listener: TcpListener,
    shutdown: CancellationToken,
) -> anyhow::Result<()> {
    let address = listener.local_addr()?;
    let mut config =
        StreamableHttpServerConfig::default().with_cancellation_token(shutdown.child_token());
    if !address.ip().is_loopback() {
        // Host checks guard loopback servers against DNS rebinding. Listening elsewhere is an
        // explicit choice, and the host name clients use is not known in advance.
        tracing::warn!(%address, "MCP server is reachable from the network");
        config = config.disable_allowed_hosts();
    }

    let service: StreamableHttpService<WayaiServer, LocalSessionManager> =
        StreamableHttpService::new(
            move || Ok(WayaiServer::new(Arc::clone(&sink))),
            Arc::default(),
            config,
        );
    let router = axum::Router::new().nest_service("/mcp", service);
    tracing::info!(url = %format!("http://{address}/mcp"), "MCP server listening");
    axum::serve(listener, router)
        .with_graceful_shutdown(shutdown.cancelled_owned())
        .await?;
    Ok(())
}
