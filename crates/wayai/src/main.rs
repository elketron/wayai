use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::Parser;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;
use wayai_compositor::CompositorConfig;
use wayai_core::{AnnotationStore, CommandSink, Resolution};

/// A Wayland compositor operated by an LLM over MCP.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Size of the virtual output in pixels, e.g. 1280x800.
    #[arg(long, default_value_t = Resolution::DEFAULT)]
    resolution: Resolution,

    /// Address the MCP server listens on. The endpoint is `/mcp`.
    #[arg(long, default_value = "127.0.0.1:7878")]
    listen: SocketAddr,

    /// Do not start Xwayland; only native Wayland apps can run.
    #[arg(long)]
    no_xwayland: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let args = Args::parse();
    let listener = TcpListener::bind(args.listen)
        .await
        .with_context(|| format!("could not listen on {}", args.listen))?;
    let compositor = wayai_compositor::spawn(CompositorConfig {
        resolution: args.resolution,
        socket_name: None,
        xwayland: !args.no_xwayland,
    })?;
    tracing::info!(
        resolution = %args.resolution,
        wayland_display = ?compositor.socket_name(),
        "wayai ready"
    );

    let shutdown = CancellationToken::new();
    tokio::spawn(cancel_on_signal(shutdown.clone()));
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let served = serve(sink, listener, shutdown).await;

    tracing::info!("shutting down");
    tokio::task::spawn_blocking(move || compositor.shutdown()).await??;
    served
}

/// Serves the MCP endpoint and the browser viewer together until `shutdown`.
async fn serve(
    sink: Arc<dyn CommandSink>,
    listener: TcpListener,
    shutdown: CancellationToken,
) -> Result<()> {
    let address = listener.local_addr()?;
    let loopback_only = address.ip().is_loopback();
    if !loopback_only {
        tracing::warn!(%address, "MCP and viewer are reachable from the network");
    }
    let annotations = Arc::new(AnnotationStore::default());
    let app = wayai_mcp::router(
        Arc::clone(&sink),
        Arc::clone(&annotations),
        loopback_only,
        &shutdown,
    )
    .merge(wayai_viewer::router(sink, annotations, loopback_only));
    tracing::info!(
        mcp = %format!("http://{address}/mcp"),
        viewer = %format!("http://{address}/view"),
        "serving"
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown.cancelled_owned())
        .await?;
    Ok(())
}

/// Cancels `shutdown` on Ctrl+C or SIGTERM.
async fn cancel_on_signal(shutdown: CancellationToken) {
    let terminate = async {
        match signal(SignalKind::terminate()) {
            Ok(mut terminate) => terminate.recv().await,
            Err(err) => {
                tracing::warn!(%err, "cannot listen for SIGTERM");
                std::future::pending().await
            }
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate => {}
    }
    shutdown.cancel();
}
