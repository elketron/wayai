use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::{Parser, ValueEnum};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;
use wayai_compositor::{CompositorConfig, RendererChoice};
use wayai_core::{AnnotationStore, CommandSink, Resolution};
use wayai_mcp::{GoldenStore, Shared};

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

    /// What composites the screen. With a GPU, apps can render on it and hand their frames
    /// over without copies.
    #[arg(long, value_enum, default_value_t = RendererArg::Auto)]
    renderer: RendererArg,

    /// The GPU to composite on, as a DRM node such as /dev/dri/renderD128. Implies a GPU
    /// renderer.
    #[arg(long)]
    render_node: Option<PathBuf>,

    /// Where golden screenshots for visual assertions are kept. Defaults to wayai/goldens
    /// in the XDG data directory, usually ~/.local/share.
    #[arg(long)]
    goldens: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum RendererArg {
    /// The first GPU that works, else software.
    Auto,
    /// GLES on a GPU; fail if none works.
    Gpu,
    /// Pixman on the CPU.
    Software,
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
    let renderer = renderer_choice(args.renderer, args.render_node.clone())?;
    let goldens = GoldenStore::new(match args.goldens {
        Some(dir) => dir,
        None => default_goldens_dir()?,
    });
    let listener = TcpListener::bind(args.listen)
        .await
        .with_context(|| format!("could not listen on {}", args.listen))?;
    let compositor = wayai_compositor::spawn(CompositorConfig {
        resolution: args.resolution,
        socket_name: None,
        xwayland: !args.no_xwayland,
        renderer,
    })?;
    tracing::info!(
        resolution = %args.resolution,
        wayland_display = ?compositor.socket_name(),
        "wayai ready"
    );

    let shutdown = CancellationToken::new();
    tokio::spawn(cancel_on_signal(shutdown.clone()));
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let served = serve(sink, goldens, listener, shutdown).await;

    tracing::info!("shutting down");
    tokio::task::spawn_blocking(move || compositor.shutdown()).await??;
    served
}

fn renderer_choice(renderer: RendererArg, node: Option<PathBuf>) -> Result<RendererChoice> {
    match (renderer, node) {
        (RendererArg::Software, Some(_)) => {
            anyhow::bail!("--render-node picks a GPU; it cannot be used with --renderer software")
        }
        (RendererArg::Software, None) => Ok(RendererChoice::Software),
        (RendererArg::Auto, None) => Ok(RendererChoice::Auto),
        (RendererArg::Gpu | RendererArg::Auto, node) => Ok(RendererChoice::Gpu(node)),
    }
}

/// Serves the MCP endpoint and the browser viewer together until `shutdown`.
async fn serve(
    sink: Arc<dyn CommandSink>,
    goldens: GoldenStore,
    listener: TcpListener,
    shutdown: CancellationToken,
) -> Result<()> {
    let address = listener.local_addr()?;
    let loopback_only = address.ip().is_loopback();
    if !loopback_only {
        tracing::warn!(%address, "MCP and viewer are reachable from the network");
    }
    let annotations = Arc::new(AnnotationStore::default());
    tracing::info!(dir = %goldens.dir().display(), "golden screenshots");
    let shared = Shared {
        sink: Arc::clone(&sink),
        annotations: Arc::clone(&annotations),
        goldens: Arc::new(goldens),
    };
    let app = wayai_mcp::router(shared, loopback_only, &shutdown).merge(wayai_viewer::router(
        sink,
        annotations,
        loopback_only,
    ));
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

/// `$XDG_DATA_HOME/wayai/goldens`, or `~/.local/share/wayai/goldens`.
fn default_goldens_dir() -> Result<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .context("neither XDG_DATA_HOME nor HOME is set; pass --goldens")?;
    Ok(data.join("wayai").join("goldens"))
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
