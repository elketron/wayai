use std::net::SocketAddr;

use anyhow::Result;
use clap::Parser;
use tracing_subscriber::EnvFilter;
use wayai_compositor::CompositorConfig;
use wayai_core::Resolution;

/// A Wayland compositor operated by an LLM over MCP.
#[derive(Debug, Parser)]
#[command(version, about)]
struct Args {
    /// Size of the virtual output in pixels, e.g. 1280x800.
    #[arg(long, default_value_t = Resolution::DEFAULT)]
    resolution: Resolution,

    /// Address the MCP server listens on.
    #[arg(long, default_value = "127.0.0.1:7878")]
    listen: SocketAddr,
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let args = Args::parse();
    tracing::info!(resolution = %args.resolution, listen = %args.listen, "starting wayai");
    let compositor = wayai_compositor::spawn(CompositorConfig {
        resolution: args.resolution,
        socket_name: None,
    })?;
    tracing::info!(socket = ?compositor.socket_name(), "compositor listening");
    tracing::warn!("MCP server is not implemented yet; the compositor runs until killed");
    // Holding the handle keeps the compositor alive until the process is killed.
    let handle = compositor.handle().clone();
    compositor.join()?;
    drop(handle);
    Ok(())
}
