//! Helpers for end-to-end tests: a real compositor plus the real `test-client`.

#![allow(
    dead_code,
    unused_imports,
    reason = "each test binary uses a different subset"
)]

mod client_process;

use std::thread;
use std::time::{Duration, Instant};

pub use client_process::ClientProcess;
use rmcp::ServiceExt;
use rmcp::model::ClientConfig;
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::handshake::client::Request as SocketRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use wayai_access::{Access, Token};
use wayai_compositor::{CompositorConfig, CompositorHandle, RendererChoice, RunningCompositor};
use wayai_core::{
    AppId, AppInfo, AppLogs, Command, CommandError, InputAction, LaunchSpec, Resolution,
    Screenshot, request_blocking,
};

/// What the MCP server shares, with goldens and recordings in a fresh temporary directory
/// per call.
pub fn shared(
    sink: std::sync::Arc<dyn wayai_core::CommandSink>,
    annotations: std::sync::Arc<wayai_core::AnnotationStore>,
) -> wayai_mcp::Shared {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "wayai-test-data-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    wayai_mcp::Shared {
        sink,
        annotations,
        goldens: std::sync::Arc::new(wayai_mcp::GoldenStore::new(dir.join("goldens"))),
        recorder: wayai_record::Recorder::new(dir.join("recordings")),
        drive: std::sync::Arc::new(wayai_core::DriveControl::new(true)),
        finder: wayai_mcp::TextFinder::new(None, "eng"),
    }
}

/// The token every test server asks for, made once per test binary.
pub fn token() -> &'static Token {
    static TOKEN: std::sync::OnceLock<Token> = std::sync::OnceLock::new();
    TOKEN.get_or_init(|| Token::generate().expect("the system has random bytes"))
}

/// The access rule test servers run under: as the binary by default, with [`token`].
pub fn access() -> Access {
    Access::with_token(token().clone(), "/nonexistent/wayai-test-token")
        .expect("the system has random bytes")
}

/// The `Authorization` header value that presents [`token`].
pub fn bearer() -> String {
    format!("Bearer {}", token().expose())
}

pub type McpClient = RunningService<RoleClient, ClientConfig>;

/// An MCP client for the endpoint at `url` that presents [`token`].
pub async fn mcp_client(url: impl Into<String>) -> McpClient {
    let config = StreamableHttpClientTransportConfig::with_uri(url.into())
        .auth_header(token().expose().to_owned());
    ClientConfig::default()
        .serve(StreamableHttpClientTransport::from_config(config))
        .await
        .expect("the MCP client connects")
}

pub type ViewerSocket = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;

/// A WebSocket handshake for `/view/ws` at `address` that presents [`token`].
pub fn viewer_socket_request(address: std::net::SocketAddr) -> SocketRequest {
    let mut request = format!("ws://{address}/view/ws")
        .into_client_request()
        .expect("the address makes a valid URL");
    let bearer = bearer().parse().expect("a token is a valid header value");
    request.headers_mut().insert("authorization", bearer);
    request
}

/// The viewer's frame and input socket at `address`, opened with [`token`].
pub async fn viewer_socket(address: std::net::SocketAddr) -> ViewerSocket {
    let (socket, _) = tokio_tungstenite::connect_async(viewer_socket_request(address))
        .await
        .expect("the viewer socket opens");
    socket
}

pub const TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(20);

/// A compositor without Xwayland, which most tests do not need.
pub fn compositor(width: u32, height: u32) -> RunningCompositor {
    spawn_compositor(width, height, false)
}

pub fn compositor_with_xwayland(width: u32, height: u32) -> RunningCompositor {
    spawn_compositor(width, height, true)
}

fn spawn_compositor(width: u32, height: u32, xwayland: bool) -> RunningCompositor {
    spawn_with(width, height, xwayland, test_renderer(), Vec::new())
}

/// A compositor without Xwayland whose launched apps get `app_env`.
pub fn compositor_with_app_env(
    width: u32,
    height: u32,
    app_env: Vec<(String, String)>,
) -> RunningCompositor {
    spawn_with(width, height, false, test_renderer(), app_env)
}

/// A compositor without Xwayland on a specific renderer.
pub fn compositor_with_renderer(
    width: u32,
    height: u32,
    renderer: RendererChoice,
) -> RunningCompositor {
    spawn_with(width, height, false, renderer, Vec::new())
}

fn spawn_with(
    width: u32,
    height: u32,
    xwayland: bool,
    renderer: RendererChoice,
    app_env: Vec<(String, String)>,
) -> RunningCompositor {
    wayai_compositor::spawn(CompositorConfig {
        resolution: Resolution::new(width, height).expect("test resolutions are in range"),
        socket_name: None,
        xwayland,
        renderer,
        app_env,
    })
    .expect("compositor starts")
}

/// Whether this machine has a GPU render node. Tests that need a GPU pass trivially
/// without one, so the suite still runs on machines without a GPU.
pub fn has_render_node() -> bool {
    std::fs::read_dir("/dev/dri").is_ok_and(|entries| {
        entries
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().starts_with("renderD"))
    })
}

/// Software by default, so results do not depend on the machine's GPU.
/// `WAYAI_TEST_RENDERER=gpu` runs the suite on the GPU instead.
pub fn test_renderer() -> RendererChoice {
    match std::env::var("WAYAI_TEST_RENDERER").as_deref() {
        Ok("gpu") => RendererChoice::Gpu(None),
        _ => RendererChoice::Software,
    }
}

pub fn screenshot(handle: &CompositorHandle) -> Screenshot {
    request_blocking(handle, Command::Screenshot).expect("screenshot succeeds")
}

pub fn input(handle: &CompositorHandle, action: InputAction) -> Result<(), CommandError> {
    request_blocking(handle, |reply| Command::Input(action, reply))
}

/// Takes screenshots until `ready` accepts one, or panics after a timeout.
pub fn wait_for_screenshot(
    handle: &CompositorHandle,
    ready: impl Fn(&Screenshot) -> bool,
) -> Screenshot {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let shot = screenshot(handle);
        if ready(&shot) {
            return shot;
        }
        assert!(
            Instant::now() < deadline,
            "screenshot never became ready; top-left pixel is {:?}",
            shot.pixel(0, 0)
        );
        thread::sleep(POLL_INTERVAL);
    }
}

pub fn spec(command: &str, args: &[&str]) -> LaunchSpec {
    LaunchSpec {
        command: command.to_owned(),
        args: args.iter().map(|&arg| arg.to_owned()).collect(),
        env: Vec::new(),
        cwd: None,
        resolution: None,
        background: false,
    }
}

/// Runs a shell snippet as an app.
pub fn shell(script: &str) -> LaunchSpec {
    spec("sh", &["-c", script])
}

pub fn test_client_spec() -> LaunchSpec {
    spec(env!("CARGO_BIN_EXE_test-client"), &[])
}

pub fn launch(handle: &CompositorHandle, spec: LaunchSpec) -> Result<AppInfo, CommandError> {
    request_blocking(handle, |reply| Command::Launch(spec, reply))
}

pub fn list_apps(handle: &CompositorHandle) -> Vec<AppInfo> {
    request_blocking(handle, Command::ListApps).expect("list_apps succeeds")
}

pub fn logs(handle: &CompositorHandle, id: AppId) -> Result<AppLogs, CommandError> {
    request_blocking(handle, |reply| Command::Logs {
        id,
        lines: None,
        reply,
    })
}

pub fn kill(handle: &CompositorHandle, id: AppId) -> Result<AppInfo, CommandError> {
    request_blocking(handle, |reply| Command::Kill(id, reply))
}

pub fn restart(handle: &CompositorHandle, id: AppId) -> Result<AppInfo, CommandError> {
    request_blocking(handle, |reply| Command::Restart(id, reply))
}

/// Polls `list_apps` until app `id` satisfies `ready`, or panics after a timeout.
pub fn wait_for_app(
    handle: &CompositorHandle,
    id: AppId,
    ready: impl Fn(&AppInfo) -> bool,
) -> AppInfo {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let apps = list_apps(handle);
        let app = apps.iter().find(|app| app.id == id).expect("app is listed");
        if ready(app) {
            return app.clone();
        }
        assert!(
            Instant::now() < deadline,
            "app never became ready: {app:#?}"
        );
        thread::sleep(POLL_INTERVAL);
    }
}

/// Polls `logs` until app `id` has exited, or panics after a timeout.
pub fn wait_for_exit(handle: &CompositorHandle, id: AppId) -> AppLogs {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let logs = logs(handle, id).expect("app is still known");
        if logs.status != wayai_core::AppStatus::Running {
            return logs;
        }
        assert!(Instant::now() < deadline, "app never exited: {logs:#?}");
        thread::sleep(POLL_INTERVAL);
    }
}

/// Polls `logs` until app `id` has been forgotten, returning the error that says so.
pub fn wait_for_logs_gone(handle: &CompositorHandle, id: AppId) -> CommandError {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match logs(handle, id) {
            Err(err) => return err,
            Ok(logs) => assert!(
                Instant::now() < deadline,
                "app was never forgotten: {logs:#?}"
            ),
        }
        thread::sleep(POLL_INTERVAL);
    }
}

/// Polls an app's stdout, where test clients report events, until an event matches
/// `wanted`. Returns every event up to and including that one.
pub fn app_events_until(
    handle: &CompositorHandle,
    id: AppId,
    wanted: impl Fn(&test_client::event::ClientEvent) -> bool,
) -> Vec<test_client::event::ClientEvent> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let stdout = logs(handle, id).expect("app is known").stdout;
        let mut events = Vec::new();
        for line in stdout.lines() {
            let event = serde_json::from_str(line).expect("test clients write valid events");
            let done = wanted(&event);
            events.push(event);
            if done {
                return events;
            }
        }
        assert!(
            Instant::now() < deadline,
            "expected event never arrived; saw {events:#?}"
        );
        thread::sleep(POLL_INTERVAL);
    }
}

pub fn switch_to(handle: &CompositorHandle, id: AppId) -> Result<AppInfo, CommandError> {
    request_blocking(handle, |reply| Command::SwitchTo(id, reply))
}
