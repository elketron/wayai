//! End-to-end: frame telemetry and waiting for the screen to settle, with `test-client`
//! animating (`--animate`).

mod support;

use std::sync::Arc;
use std::time::Duration;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult, ClientConfig};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use serde_json::{Value, json};
use test_client::event::ClientEvent;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wayai_core::{AppId, Command, CommandSink, request_blocking};

type Client = RunningService<RoleClient, ClientConfig>;

fn animated_client(frames: u32, side: u32) -> wayai_core::LaunchSpec {
    let (frames, side) = (frames.to_string(), side.to_string());
    support::spec(
        env!("CARGO_BIN_EXE_test-client"),
        &["--animate", &frames, "--damage-side", &side],
    )
}

/// An MCP client connected to a fresh compositor's MCP server.
async fn connect(compositor: &wayai_compositor::RunningCompositor) -> (Client, CancellationToken) {
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port is free");
    let url = format!(
        "http://{}/mcp",
        listener
            .local_addr()
            .expect("a bound listener has an address")
    );
    let shutdown = CancellationToken::new();
    let annotations = Arc::new(wayai_core::AnnotationStore::default());
    tokio::spawn(wayai_mcp::serve(
        support::shared(sink, annotations),
        listener,
        shutdown.clone(),
    ));
    let transport = StreamableHttpClientTransport::from_uri(url);
    let client = ClientConfig::default()
        .serve(transport)
        .await
        .expect("the MCP client connects");
    (client, shutdown)
}

async fn call(client: &Client, tool: &'static str, args: Value) -> String {
    let Value::Object(args) = args else {
        panic!("tool arguments must be a JSON object");
    };
    let result: CallToolResult = client
        .call_tool(CallToolRequestParams::new(tool).with_arguments(args))
        .await
        .expect("the tool call reaches the server");
    result
        .content
        .iter()
        .filter_map(|block| block.as_text())
        .map(|text| text.text.as_str())
        .collect()
}

fn launched_id(output: &str) -> AppId {
    let info: Value = serde_json::from_str(output).expect("launch returns JSON");
    let id = info["id"].as_u64().expect("launch reports an id");
    AppId::new(u32::try_from(id).expect("ids are small"))
}

#[test]
fn frame_stats_measure_an_animation() {
    let compositor = support::compositor(320, 200);
    let handle = compositor.handle();
    let app = support::launch(handle, animated_client(60, 40)).unwrap();

    support::app_events_until(handle, app.id, |e| {
        matches!(e, ClientEvent::AnimationDone { .. })
    });
    let stats = request_blocking(handle, |reply| Command::FrameStats(None, reply)).unwrap();

    assert_eq!(stats.app, app.id);
    assert!(stats.total_frames >= 61, "{stats:#?}");
    assert!(stats.time_to_first_frame.is_some(), "{stats:#?}");
    let median = stats.median_interval.expect("the animation has intervals");
    // Paced by wayai's frame callbacks, every 16 ms.
    assert!(
        (Duration::from_millis(8)..Duration::from_millis(40)).contains(&median),
        "{stats:#?}"
    );
    assert!(stats.fps > 10.0, "{stats:#?}");
}

#[test]
fn frame_stats_need_a_visible_app_or_an_id() {
    let compositor = support::compositor(64, 48);

    let none = request_blocking(compositor.handle(), |reply| {
        Command::FrameStats(None, reply)
    });

    assert_eq!(none, Err(wayai_core::CommandError::NoVisibleApp));
}

#[tokio::test(flavor = "multi_thread")]
async fn settles_only_after_a_launched_app_stops_animating() {
    let compositor = support::compositor(320, 200);
    let (client, shutdown) = connect(&compositor).await;
    let command = env!("CARGO_BIN_EXE_test-client");
    // A screen that has been still for a while: launching must not count as settled.
    tokio::time::sleep(Duration::from_millis(500)).await;

    let launched = call(
        &client,
        "launch",
        json!({"command": command, "args": ["--animate", "60"]}),
    )
    .await;
    let settled = call(&client, "wait_until_settled", json!({"quiet_ms": 300})).await;

    assert!(settled.starts_with("Settled"), "{settled}");
    let id = launched_id(&launched);
    let logs = support::logs(compositor.handle(), id).unwrap();
    assert!(
        logs.stdout.contains("animation_done"),
        "settled before the animation ended: {}",
        logs.stdout
    );
    let stats = call(&client, "frame_stats", json!({})).await;
    assert!(stats.contains(r#""total_frames": 6"#), "{stats}");

    let _ = client.cancel().await;
    shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn small_changes_do_not_keep_the_screen_from_settling() {
    let compositor = support::compositor(320, 200);
    let (client, shutdown) = connect(&compositor).await;
    // A 4x4 square moving forever: 32 damaged pixels a frame, like a blinking cursor.
    let app = support::launch(compositor.handle(), animated_client(100_000, 4)).unwrap();
    support::app_events_until(compositor.handle(), app.id, |e| {
        matches!(e, ClientEvent::Drew { .. })
    });

    let settled = call(&client, "wait_until_settled", json!({"timeout_ms": 3000})).await;
    let busy = call(
        &client,
        "wait_until_settled",
        json!({"min_changed_pixels": 1, "timeout_ms": 500}),
    )
    .await;

    assert!(settled.starts_with("Settled"), "{settled}");
    assert!(busy.starts_with("Still changing after 500 ms"), "{busy}");
    assert!(busy.contains("frames/s"), "{busy}");
    let _ = client.cancel().await;
    shutdown.cancel();
}
