use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use clap::{Parser, ValueEnum};
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;
use wayai_compositor::{CompositorConfig, CompositorSpawner, RendererChoice};
use wayai_core::{AnnotationStore, RecordingName, Resolution};
use wayai_find::A11yBus;
use wayai_mcp::{GoldenStore, Shared, TextFinder, WayaiServer};
use wayai_record::Recorder;
use wayai_sessions::{SessionRegistry, SessionRegistryConfig};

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

    /// Where session recordings are kept. Defaults to wayai/recordings in the XDG data
    /// directory. Watch them at /view/recordings.
    #[arg(long)]
    recordings: Option<PathBuf>,

    /// Record the session from the start under this name.
    #[arg(long, conflicts_with = "replay")]
    record: Option<String>,

    /// Do not run the private accessibility bus; finding text on screen then uses OCR
    /// only.
    #[arg(long)]
    no_a11y: bool,

    /// Tesseract language for finding text by OCR.
    #[arg(long, default_value = "eng")]
    ocr_lang: String,

    /// Replay this recording in a fresh session as a regression test, print the report and
    /// exit: status 0 if every check passed, 1 if not. Serves no MCP or viewer.
    #[arg(long)]
    replay: Option<String>,

    /// Maximum number of concurrent compositor sessions.
    #[arg(long, default_value_t = 8)]
    max_sessions: usize,

    /// Close sessions with no MCP activity for this many seconds (0 disables idle cleanup).
    #[arg(long, default_value_t = 1800)]
    session_timeout: u64,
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
async fn main() -> Result<ExitCode> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .with_writer(std::io::stderr)
        .init();

    let args = Args::parse();
    let renderer = renderer_choice(args.renderer, args.render_node.clone())?;
    let goldens = GoldenStore::new(
        args.goldens
            .clone()
            .map_or_else(|| data_dir("goldens"), Ok)?,
    );
    let recorder = Recorder::new(
        args.recordings
            .clone()
            .map_or_else(|| data_dir("recordings"), Ok)?,
    );
    // Kept alive until wayai exits; apps launched in it publish their accessibility trees
    // there.
    let a11y = start_a11y(args.no_a11y);
    let session = Session {
        renderer,
        goldens,
        recorder,
        app_env: a11y.as_ref().map(A11yBus::app_env).unwrap_or_default(),
        finder: TextFinder::new(
            a11y.as_ref().map(|bus| bus.address().to_owned()),
            args.ocr_lang.clone(),
        ),
    };
    if let Some(name) = &args.replay {
        return replay(&args, session, name).await;
    }
    run(args, session).await?;
    Ok(ExitCode::SUCCESS)
}

/// What both modes need besides the arguments.
struct Session {
    renderer: RendererChoice,
    goldens: GoldenStore,
    recorder: Recorder,
    app_env: Vec<(String, String)>,
    finder: TextFinder,
}

fn start_a11y(disabled: bool) -> Option<A11yBus> {
    if disabled {
        return None;
    }
    match A11yBus::start() {
        Ok(bus) => {
            tracing::info!(address = bus.address(), "accessibility bus ready");
            Some(bus)
        }
        Err(err) => {
            tracing::warn!(%err, "no accessibility bus; find_text and click_text use OCR only");
            None
        }
    }
}

/// The normal mode: multi-session MCP and viewer server until a signal. Each connecting
/// agent gets its own Wayland compositor (or attaches to a named session via `?session=NAME`).
async fn run(args: Args, session: Session) -> Result<()> {
    let Session {
        renderer,
        goldens,
        recorder,
        app_env,
        finder,
    } = session;
    if args.max_sessions == 0 {
        anyhow::bail!("--max-sessions must be at least 1");
    }
    let auto_record = args.record.as_deref().map(RecordingName::new).transpose()?;
    let idle_timeout =
        (args.session_timeout > 0).then(|| Duration::from_secs(args.session_timeout));
    let listener = TcpListener::bind(args.listen)
        .await
        .with_context(|| format!("could not listen on {}", args.listen))?;
    let spawner = CompositorSpawner::new(CompositorConfig {
        resolution: args.resolution,
        socket_name: None,
        xwayland: !args.no_xwayland,
        renderer,
        app_env,
    });
    let registry = SessionRegistry::new(
        Arc::new(spawner),
        SessionRegistryConfig {
            recordings_root: recorder.root().to_path_buf(),
            max_sessions: args.max_sessions,
            idle_timeout,
            auto_record,
            default_resolution: args.resolution,
        },
    );

    let shutdown = CancellationToken::new();
    tokio::spawn(cancel_on_signal(shutdown.clone()));
    registry.start_reaper(shutdown.clone());

    let served = serve(
        Arc::clone(&registry),
        goldens,
        finder,
        &args.ocr_lang,
        args.resolution,
        args.max_sessions,
        args.session_timeout,
        listener,
        shutdown,
    )
    .await;

    tracing::info!("shutting down");
    registry.shutdown_all().await;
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

/// Serves the multi-session MCP endpoint and browser viewer together until `shutdown`.
#[expect(
    clippy::too_many_arguments,
    reason = "single top-level wiring call in main"
)]
async fn serve(
    registry: Arc<SessionRegistry>,
    goldens: GoldenStore,
    finder: TextFinder,
    ocr_lang: &str,
    resolution: Resolution,
    max_sessions: usize,
    session_timeout: u64,
    listener: TcpListener,
    shutdown: CancellationToken,
) -> Result<()> {
    let address = listener.local_addr()?;
    let loopback_only = address.ip().is_loopback();
    if !loopback_only {
        tracing::warn!(%address, "MCP and viewer are reachable from the network");
    }
    tracing::info!(dir = %goldens.dir().display(), "golden screenshots");
    let app = wayai_mcp::sessions_router(
        Arc::clone(&registry),
        Arc::new(goldens),
        finder,
        loopback_only,
        &shutdown,
    )
    .merge(wayai_viewer::sessions_router(
        registry,
        ocr_lang,
        loopback_only,
    ));
    tracing::info!(
        mcp = %format!("http://{address}/mcp"),
        viewer = %format!("http://{address}/view"),
        %resolution,
        max_sessions,
        session_timeout_s = session_timeout,
        "serving"
    );
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown.cancelled_owned())
        .await?;
    Ok(())
}

/// `--replay`: replays a recording in a fresh compositor at its screen size and reports on
/// stdout. A failure's difference image is saved next to the recording.
async fn replay(args: &Args, session: Session, name: &str) -> Result<ExitCode> {
    let Session {
        renderer,
        goldens,
        recorder,
        app_env,
        finder,
    } = session;
    let name = RecordingName::new(name)?;
    let timeline = wayai_record::load(recorder.root(), &name)?;
    let resolution: Resolution = timeline.meta.screen.parse()?;
    let compositor = wayai_compositor::spawn(CompositorConfig {
        resolution,
        socket_name: None,
        xwayland: !args.no_xwayland,
        renderer,
        app_env,
    })?;
    let failure_image = recorder
        .root()
        .join(name.as_str())
        .join("replay-failure.png");
    let server = WayaiServer::new(Shared {
        sink: Arc::new(compositor.handle().clone()),
        annotations: Arc::new(AnnotationStore::default()),
        goldens: Arc::new(goldens),
        recorder,
        finder,
    });
    let result = server.run_replay(name.as_str()).await;
    drop(server);
    tokio::task::spawn_blocking(move || compositor.shutdown()).await??;
    let result = result.map_err(|err| anyhow::anyhow!("replay failed: {}", err.message))?;
    let mut stdout = std::io::stdout().lock();
    for text in result.content.iter().filter_map(|block| block.as_text()) {
        writeln!(stdout, "{}", text.text)?;
    }
    let passed = result.is_error != Some(true);
    if let Some(image) = result.content.iter().find_map(|block| block.as_image()) {
        std::fs::write(&failure_image, STANDARD.decode(&image.data)?)?;
        writeln!(stdout, "Difference image: {}", failure_image.display())?;
    }
    Ok(if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// `$XDG_DATA_HOME/wayai/<sub>`, or `~/.local/share/wayai/<sub>`.
fn data_dir(sub: &str) -> Result<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .with_context(|| format!("neither XDG_DATA_HOME nor HOME is set; pass --{sub}"))?;
    Ok(data.join("wayai").join(sub))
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
