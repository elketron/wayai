//! End-to-end: multiple MCP agents connecting to one server each get their own isolated
//! Wayland compositor, with optional named reconnectable sessions, caps, idle reaping and
//! multi-session viewer streams/annotations.

mod support;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use futures_util::{SinkExt, StreamExt};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult, ClientConfig};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Value, json};
use test_client::pattern;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use wayai_compositor::{CompositorConfig, CompositorSpawner};
use wayai_core::Resolution;
use wayai_sessions::{SessionRegistry, SessionRegistryConfig};

type Client = RunningService<RoleClient, ClientConfig>;

async fn start_server(
    max_sessions: usize,
    idle_timeout: Option<Duration>,
) -> (
    SocketAddr,
    Arc<SessionRegistry>,
    CancellationToken,
    tokio::task::JoinHandle<()>,
) {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "wayai-test-sessions-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let resolution = Resolution::new(320, 200).expect("test resolution is valid");
    let spawner = CompositorSpawner::new(CompositorConfig {
        resolution,
        socket_name: None,
        xwayland: false,
        renderer: support::test_renderer(),
        app_env: Vec::new(),
    });
    let registry = SessionRegistry::new(
        Arc::new(spawner),
        SessionRegistryConfig {
            drive_enabled: true,
            recordings_root: dir.join("recordings"),
            max_sessions,
            idle_timeout,
            auto_record: None,
            default_resolution: resolution,
        },
    );
    let shutdown = CancellationToken::new();
    registry.start_reaper(shutdown.clone());
    let goldens = Arc::new(wayai_mcp::GoldenStore::new(dir.join("goldens")));
    let finder = wayai_mcp::TextFinder::new(None, "eng");
    let app =
        wayai_mcp::sessions_router(Arc::clone(&registry), goldens, finder, true, &shutdown).merge(
            wayai_viewer::sessions_router(Arc::clone(&registry), "eng", true),
        );
    let app = support::access().protect(app);
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("loopback port binds");
    let address = listener.local_addr().expect("bound listener has address");
    let token = shutdown.clone();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(token.cancelled_owned())
            .await;
    });
    (address, registry, shutdown, task)
}

async fn connect(address: SocketAddr, query: &str) -> Result<Client, String> {
    let url = if query.is_empty() {
        format!("http://{address}/mcp")
    } else {
        format!("http://{address}/mcp?{query}")
    };
    let config = StreamableHttpClientTransportConfig::with_uri(url)
        .auth_header(support::token().expose().to_owned());
    let transport = StreamableHttpClientTransport::from_config(config);
    ClientConfig::default()
        .serve(transport)
        .await
        .map_err(|err| err.to_string())
}

async fn call(client: &Client, tool: &'static str, args: Value) -> CallToolResult {
    let Value::Object(args) = args else {
        panic!("tool arguments must be a JSON object");
    };
    client
        .call_tool(CallToolRequestParams::new(tool).with_arguments(args))
        .await
        .expect("the tool call reaches the server")
}

fn text_of(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|block| block.as_text())
        .map(|text| text.text.as_str())
        .collect()
}

fn image_of(result: &CallToolResult) -> (u32, u32, Vec<u8>) {
    let image = result
        .content
        .iter()
        .find_map(|block| block.as_image())
        .expect("screenshot returns an image");
    let bytes = STANDARD.decode(&image.data).expect("image is base64");
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .expect("image is PNG");
    let size = reader.output_buffer_size().expect("PNG size fits");
    let mut rgb = vec![0; size];
    let info = reader.next_frame(&mut rgb).expect("PNG decodes");
    rgb.truncate(info.buffer_size());
    (info.width, info.height, rgb)
}

async fn poll_tool(client: &Client, tool: &'static str, args: Value, ready: impl Fn(&str) -> bool) {
    let deadline = Instant::now() + support::TIMEOUT;
    loop {
        let output = text_of(&call(client, tool, args.clone()).await);
        if ready(&output) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{tool} never became ready: {output}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn http_request(
    address: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> (u16, String) {
    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("server accepts TCP");
    let payload = body.unwrap_or("");
    let content_headers = if body.is_some() {
        format!(
            "Content-Type: application/json\r\nContent-Length: {}\r\n",
            payload.len()
        )
    } else {
        String::new()
    };
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: {}\r\n{content_headers}Connection: close\r\n\r\n{payload}",
        support::bearer()
    );
    stream
        .write_all(request.as_bytes())
        .await
        .expect("HTTP request writes");
    let mut raw = String::new();
    stream
        .read_to_string(&mut raw)
        .await
        .expect("HTTP response is UTF-8");
    let (head, body) = raw.split_once("\r\n\r\n").unwrap_or((&raw, ""));
    let status = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    (status, body.to_owned())
}

async fn sessions_json(address: SocketAddr) -> Vec<Value> {
    let (status, body) = http_request(address, "GET", "/view/sessions", None).await;
    assert_eq!(status, 200, "GET /view/sessions: {body}");
    serde_json::from_str(&body).expect("sessions list is JSON")
}

async fn wait_for_session_count(address: SocketAddr, expected: usize) -> Vec<Value> {
    let deadline = Instant::now() + support::TIMEOUT;
    loop {
        let sessions = sessions_json(address).await;
        if sessions.len() == expected {
            return sessions;
        }
        assert!(
            Instant::now() < deadline,
            "expected {expected} sessions, got {sessions:#?}"
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn session_socket(address: SocketAddr, path: &str) -> support::ViewerSocket {
    let mut request = support::viewer_socket_request(address);
    *request.uri_mut() = format!("ws://{address}{path}")
        .parse()
        .expect("valid session stream URL");
    tokio_tungstenite::connect_async(request)
        .await
        .expect("viewer websocket connects")
        .0
}

async fn next_ws_frame(address: SocketAddr, path: &str) -> (u16, u16, Vec<u8>) {
    let mut socket = session_socket(address, path).await;
    loop {
        let msg = tokio::time::timeout(support::TIMEOUT, socket.next())
            .await
            .expect("frame arrives")
            .expect("stream open")
            .expect("no ws error");
        if let Message::Binary(frame) = msg {
            let mut decoder = jpeg_decoder::Decoder::new(&frame[8..]);
            let pixels = decoder.decode().expect("frame is valid JPEG");
            let info = decoder.info().expect("JPEG has info");
            return (info.width, info.height, pixels);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn drive_blocks_only_agents_in_the_viewed_session() {
    let (address, registry, shutdown, server) = start_server(4, None).await;
    let a = connect(address, "session=alpha").await.unwrap();
    let b = connect(address, "session=beta").await.unwrap();
    let mut viewer = session_socket(address, "/view/sessions/alpha/ws").await;
    viewer
        .send(Message::Text(r#"{"t":"drive","on":true}"#.into()))
        .await
        .unwrap();
    let control = registry.get(&"alpha".parse().unwrap()).unwrap().drive();
    tokio::time::timeout(support::TIMEOUT, async {
        while !control.is_driven() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let key = json!({"key":"space"});
    let refused = call(&a, "key", key.clone()).await;
    assert_eq!(refused.is_error, Some(true));
    assert!(
        text_of(&refused).contains("person"),
        "{}",
        text_of(&refused)
    );
    assert_ne!(call(&b, "key", key.clone()).await.is_error, Some(true));
    drop(viewer);
    tokio::time::timeout(support::TIMEOUT, async {
        while control.is_driven() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_ne!(call(&a, "key", key).await.is_error, Some(true));
    let _ = a.cancel().await;
    let _ = b.cancel().await;
    shutdown.cancel();
    server.await.unwrap();
    registry.shutdown_all().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "requires uv, Playwright and a local chromium executable"]
async fn browser_viewer_controls() {
    let (address, registry, shutdown, server) = start_server(4, None).await;
    let phone = connect(address, "session=phone").await.unwrap();
    let desktop = connect(address, "session=desktop").await.unwrap();
    let launch = json!({"command":env!("CARGO_BIN_EXE_test-client"), "resolution":"420x840"});
    let started = call(&phone, "launch", launch).await;
    assert_ne!(started.is_error, Some(true), "{}", text_of(&started));
    call(&phone, "wait_until_settled", json!({})).await;
    let status = std::process::Command::new("uv")
        .args(["run", "--no-project", "tests/viewer_browser.py"])
        .arg(format!("http://{address}/view/sessions/phone"))
        .env("WAYAI_TEST_TOKEN", support::token().expose())
        .status()
        .expect("uv starts");
    let _ = phone.cancel().await;
    let _ = desktop.cancel().await;
    shutdown.cancel();
    server.await.unwrap();
    registry.shutdown_all().await;
    assert!(status.success());
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_a_watched_session_releases_its_frames_without_polling_the_switcher() {
    let (address, registry, shutdown, server) = start_server(4, None).await;
    let lease = registry.open(None, None).await.unwrap();
    let session = Arc::downgrade(lease.session());
    let path = format!("/view/sessions/{}/ws", lease.session().id());
    next_ws_frame(address, &path).await;
    drop(lease);

    // Bare viewers never fetch /view/sessions, even after the agent disconnects.
    tokio::time::timeout(support::TIMEOUT, async {
        while session.upgrade().is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the media cache releases the closed session");
    shutdown.cancel();
    server.await.unwrap();
    registry.shutdown_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_lease_cannot_close_a_reused_session_id() {
    let (_, registry, shutdown, server) = start_server(4, None).await;
    let old = registry.open(None, None).await.unwrap();
    let id = old.session().id().clone();
    registry.close(&id).await.unwrap();
    let replacement = registry.open(Some(id.as_str()), None).await.unwrap();
    drop(old);
    assert!(registry.get(&id).is_some());
    assert!(!replacement.session().is_closed());
    shutdown.cancel();
    server.await.unwrap();
    registry.shutdown_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn two_agents_get_isolated_compositors_and_ephemeral_cleanup() {
    let (address, registry, shutdown, server) = start_server(4, None).await;
    assert!(sessions_json(address).await.is_empty());

    let client_a = connect(address, "").await.unwrap();
    let client_b = connect(address, "").await.unwrap();
    assert_eq!(sessions_json(address).await.len(), 2);

    // Launch an app only in session A.
    let launched = call(
        &client_a,
        "launch",
        json!({"command": env!("CARGO_BIN_EXE_test-client")}),
    )
    .await;
    assert_ne!(launched.is_error, Some(true), "{}", text_of(&launched));
    poll_tool(&client_a, "list_apps", json!({}), |out| {
        out.contains(r#""visible": true"#)
    })
    .await;

    // Session A sees the red quadrant; session B sees an empty black screen and no apps.
    let (_, _, rgb_a) = image_of(&call(&client_a, "screenshot", json!({})).await);
    assert_eq!(rgb_a[..3], pattern::TOP_LEFT[..3]);

    let apps_b = text_of(&call(&client_b, "list_apps", json!({})).await);
    assert_eq!(apps_b.trim(), "[]");
    let (_, _, rgb_b) = image_of(&call(&client_b, "screenshot", json!({})).await);
    assert_eq!(rgb_b[..3], [0, 0, 0]);

    // Closing ephemeral client A tears down only its compositor; client B stays alive.
    let _ = client_a.cancel().await;
    let remaining = wait_for_session_count(address, 1).await;
    assert_eq!(remaining.len(), 1);
    let (_, _, rgb_b_after) = image_of(&call(&client_b, "screenshot", json!({})).await);
    assert_eq!(rgb_b_after[..3], [0, 0, 0]);

    let _ = client_b.cancel().await;
    wait_for_session_count(address, 0).await;

    shutdown.cancel();
    server.await.unwrap();
    registry.shutdown_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn named_session_persists_across_reconnect_and_closes_from_viewer() {
    let (address, registry, shutdown, server) = start_server(4, None).await;

    let client_1 = connect(address, "session=dev-phone").await.unwrap();
    call(
        &client_1,
        "launch",
        json!({"command": env!("CARGO_BIN_EXE_test-client")}),
    )
    .await;
    poll_tool(&client_1, "list_apps", json!({}), |out| {
        out.contains(r#""visible": true"#)
    })
    .await;

    // Disconnecting from a named session keeps its compositor alive.
    let _ = client_1.cancel().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let sessions = sessions_json(address).await;
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0]["id"], "dev-phone");
    assert_eq!(sessions[0]["named"], true);
    assert_eq!(sessions[0]["clients"], 0);

    // Reconnecting to the same name sees the still-running app and screen.
    let client_2 = connect(address, "session=dev-phone").await.unwrap();
    let apps = text_of(&call(&client_2, "list_apps", json!({})).await);
    assert!(apps.contains(r#""visible": true"#), "{apps}");
    let (_, _, rgb) = image_of(&call(&client_2, "screenshot", json!({})).await);
    assert_eq!(rgb[..3], pattern::TOP_LEFT[..3]);

    // Closing the session via the viewer's DELETE endpoint stops it and informs the agent.
    let (status, _) = http_request(address, "DELETE", "/view/sessions/dev-phone", None).await;
    assert_eq!(status, 200);
    wait_for_session_count(address, 0).await;

    let after_close = call(&client_2, "screenshot", json!({})).await;
    assert_eq!(after_close.is_error, Some(true));
    assert!(
        text_of(&after_close).contains("was closed"),
        "{}",
        text_of(&after_close)
    );

    let _ = client_2.cancel().await;
    shutdown.cancel();
    server.await.unwrap();
    registry.shutdown_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn max_sessions_cap_and_invalid_session_name_are_enforced() {
    let (address, registry, shutdown, server) = start_server(2, None).await;

    let invalid = connect(address, "session=../bad").await;
    assert!(invalid.is_err(), "invalid session name must be rejected");

    let c1 = connect(address, "").await.unwrap();
    let c2 = connect(address, "").await.unwrap();
    assert_eq!(sessions_json(address).await.len(), 2);

    let third = connect(address, "").await;
    assert!(third.is_err(), "third session beyond cap must fail");

    let _ = c1.cancel().await;
    wait_for_session_count(address, 1).await;

    let c3 = connect(address, "").await.unwrap();
    assert_eq!(sessions_json(address).await.len(), 2);

    let _ = c2.cancel().await;
    let _ = c3.cancel().await;
    shutdown.cancel();
    server.await.unwrap();
    registry.shutdown_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn idle_reaper_closes_inactive_sessions() {
    let (address, registry, shutdown, server) =
        start_server(4, Some(Duration::from_millis(250))).await;

    let client = connect(address, "session=idle-test").await.unwrap();
    assert_eq!(sessions_json(address).await.len(), 1);

    // Do not call any tools; the reaper closes the idle session automatically.
    wait_for_session_count(address, 0).await;

    let res = call(&client, "list_apps", json!({})).await;
    assert_eq!(res.is_error, Some(true));

    let _ = client.cancel().await;
    shutdown.cancel();
    server.await.unwrap();
    registry.shutdown_all().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn viewer_streams_and_isolates_annotations_per_session() {
    let (address, registry, shutdown, server) = start_server(4, None).await;

    let (page_status, page) = http_request(address, "GET", "/view", None).await;
    assert_eq!(page_status, 200);
    assert!(page.contains("sessionSelect"));

    let alpha = connect(address, "session=alpha").await.unwrap();
    let beta = connect(address, "session=beta").await.unwrap();

    call(
        &alpha,
        "launch",
        json!({"command": env!("CARGO_BIN_EXE_test-client")}),
    )
    .await;
    poll_tool(&alpha, "list_apps", json!({}), |out| {
        out.contains(r#""visible": true"#)
    })
    .await;

    // Each session's WebSocket streams its own screen.
    let (wa, ha, pixels_a) = next_ws_frame(address, "/view/sessions/alpha/ws").await;
    assert_eq!((wa, ha), (320, 200));
    assert!(
        pixels_a[0] > 200 && pixels_a[1] < 60 && pixels_a[2] < 60,
        "alpha should stream red top-left, got {:?}",
        &pixels_a[..3]
    );
    let (wb, hb, pixels_b) = next_ws_frame(address, "/view/sessions/beta/ws").await;
    assert_eq!((wb, hb), (320, 200));
    assert!(
        pixels_b.iter().all(|&v| v < 8),
        "beta should stream a black screen"
    );

    // Annotations posted to alpha reach only alpha, never beta.
    let body = json!({
        "frame": 0,
        "annotations": [{"kind": "comment", "x": 10, "y": 10, "text": "check alpha"}]
    })
    .to_string();
    let (post_status, _) = http_request(
        address,
        "POST",
        "/view/sessions/alpha/annotations",
        Some(&body),
    )
    .await;
    assert_eq!(post_status, 200);

    let alpha_notes = text_of(&call(&alpha, "annotations", json!({})).await);
    assert!(alpha_notes.contains("check alpha"), "{alpha_notes}");
    let beta_notes = text_of(&call(&beta, "annotations", json!({})).await);
    assert_eq!(beta_notes, "No unread annotations.");

    let _ = alpha.cancel().await;
    let _ = beta.cancel().await;
    shutdown.cancel();
    server.await.unwrap();
    registry.shutdown_all().await;
}
