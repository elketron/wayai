use std::net::SocketAddr;

use clap::Parser;
use tracing_subscriber::EnvFilter;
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

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let args = Args::parse();
    tracing::info!(resolution = %args.resolution, listen = %args.listen, "starting wayai");
    tracing::warn!("compositor and MCP server are not implemented yet");
}
