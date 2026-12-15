use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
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
use wayai_access::{Access, TokenFile};
use wayai_compositor::{CompositorConfig, CompositorSpawner, RendererChoice};
use wayai_core::{AnnotationStore, DriveControl, RecordingName, Resolution};
use wayai_find::A11yBus;
use wayai_mcp::{GoldenStore, Shared, TextFinder, WayaiServer};
use wayai_record::Recorder;
use wayai_sessions::{SessionRegistry, SessionRegistryConfig};

/// A Wayland compositor operated by an LLM over MCP.
#[derive(Debug, Parser)]
#[command(version, about)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "each bool is an independent command-line switch"
)]
struct Args {
    /// Size of the virtual output in pixels, e.g. 1280x800.
    #[arg(long, default_value_t = Resolution::DEFAULT)]
    resolution: Resolution,

    /// Address the MCP server listens on. The endpoint is `/mcp`.
    #[arg(long, default_value = "127.0.0.1:7878")]
    listen: SocketAddr,

    /// The file that holds the token MCP clients and the viewer must present. Created on
    /// first start, readable by its owner only. Defaults to wayai/token in the XDG data
    /// directory, usually ~/.local/share.
    #[arg(long)]
    token_file: Option<PathBuf>,

    /// Let any request that reaches the listening address in, without the token. Only for
    /// setups that isolate wayai some other way: MCP can run any command as this user.
    /// Requests from web pages of another origin are still refused.
    #[arg(long)]
    no_auth: bool,

    /// Print the viewer's address with the token for these options (--listen, --token-file,
    /// --no-auth) and exit. Open it in a browser to watch the session.
    #[arg(long, conflicts_with_all = ["replay", "record"])]
    print_url: bool,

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

    /// Do not let a person drive apps from the viewer: no Drive button, and the server
    /// ignores input from the page.
    #[arg(long)]
    no_drive: bool,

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
    if args.print_url {
        print_url(&args)?;
        return Ok(ExitCode::SUCCESS);
    }
    let renderer = renderer_choice(args.renderer, args.render_node.clone())?;
    let goldens = GoldenStore::new(
        args.goldens
            .clone()
            .map_or_else(|| data_dir("goldens", "goldens"), Ok)?,
    );
    let recorder = Recorder::new(
        args.recordings
            .clone()
            .map_or_else(|| data_dir("recordings", "recordings"), Ok)?,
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

/// The token file `--token-file` names, or `$XDG_DATA_HOME/wayai/token`.
fn token_file(args: &Args) -> Result<TokenFile> {
    let path = args
        .token_file
        .clone()
        .map_or_else(|| data_dir("token", "token-file"), Ok)?;
    Ok(TokenFile::new(path))
}

/// Who may use the listener: holders of the token in the token file (made on first start),
/// or with `--no-auth` anyone who reaches it. Logs where the token is, never the token.
fn access(args: &Args) -> Result<Access> {
    if args.no_auth {
        tracing::warn!(
            "--no-auth: anyone who can reach {} can run commands as this user through MCP \
             and drive apps through the viewer; only web pages of another origin are refused",
            args.listen
        );
        return Ok(Access::open());
    }
    let file = token_file(args)?;
    let token = file.load_or_create()?;
    tracing::info!(
        token_file = %file.path().display(),
        "token required: MCP clients send `Authorization: Bearer <contents of the token \
         file>`; `wayai --print-url` prints the viewer address to open in a browser"
    );
    Ok(Access::with_token(token, file.path())?)
}

/// `--print-url`: the viewer's address on stdout, with the token unless `--no-auth`.
fn print_url(args: &Args) -> Result<()> {
    let mut url = format!("http://{}/view", reachable(args.listen));
    if !args.no_auth {
        let token = token_file(args)?.load_or_create()?;
        url.push_str("?token=");
        url.push_str(token.expose());
    }
    writeln!(std::io::stdout().lock(), "{url}")?;
    Ok(())
}

/// The address a browser on this machine uses for `listen`: itself, or loopback when wayai
/// listens on every address.
fn reachable(listen: SocketAddr) -> SocketAddr {
    let ip = match listen.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(ip) if ip.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
        ip => ip,
    };
    SocketAddr::new(ip, listen.port())
}

/// The normal mode: multi-session MCP and viewer server until a signal. Each connecting
/// agent gets its own Wayland compositor (or attaches to a named session via `?session=NAME`).
async fn run(args: Args, session: Session) -> Result<()> {
    // First, so a token file that cannot be used stops wayai before anything starts.
    let access = access(&args)?;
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
            drive_enabled: !args.no_drive,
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
        access,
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
    access: Access,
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
    let routes = wayai_mcp::sessions_router(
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
    // The one check of origin and token, in front of MCP and the viewer alike.
    let app = access.protect(routes);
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
        drive: Arc::new(DriveControl::new(false)),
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

/// `$XDG_DATA_HOME/wayai/<sub>`, or `~/.local/share/wayai/<sub>`. `flag` is the option that
/// names the place instead.
fn data_dir(sub: &str, flag: &str) -> Result<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .with_context(|| format!("neither XDG_DATA_HOME nor HOME is set; pass --{flag}"))?;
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
