//! End-to-end: recording a session over MCP, watching it through the viewer, and
//! replaying it as a regression test.

mod support;

use std::net::SocketAddr;
use std::sync::Arc;

use rmcp::model::{CallToolRequestParams, CallToolResult};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wayai_compositor::RunningCompositor;
use wayai_core::{AnnotationStore, CommandSink};
use wayai_record::Recorder;

type Client = support::McpClient;

struct Session {
    compositor: RunningCompositor,
    client: Client,
    address: SocketAddr,
    recorder: Recorder,
    shutdown: CancellationToken,
}

/// A compositor with MCP and the viewer served together, as the binary does.
async fn session() -> Session {
    let compositor = support::compositor(320, 200);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let store = Arc::new(AnnotationStore::default());
    let shared = support::shared(Arc::clone(&sink), Arc::clone(&store));
    let recorder = shared.recorder.clone();
    let drive = Arc::clone(&shared.drive);
    let shutdown = CancellationToken::new();
    let app = wayai_mcp::router(shared, true, &shutdown).merge(wayai_viewer::router(
        sink,
        store,
        recorder.clone(),
        drive,
        "eng",
        true,
    ));
    let app = support::access().protect(app);
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port is free");
    let address = listener
        .local_addr()
        .expect("a bound listener has an address");
    let stop = shutdown.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(stop.cancelled_owned())
            .await
    });
    let client = support::mcp_client(format!("http://{address}/mcp")).await;
    Session {
        compositor,
        client,
        address,
        recorder,
        shutdown,
    }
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

/// A plain HTTP/1.1 request to the viewer; returns the status line and the body bytes.
async fn http(address: SocketAddr, method: &str, path: &str, body: &str) -> (String, Vec<u8>) {
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: {}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        support::bearer(),
        body.len()
    );
    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("the viewer accepts connections");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("the request is sent");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .await
        .expect("the response arrives");
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("the response has headers");
    let status = String::from_utf8_lossy(&response[..split])
        .lines()
        .next()
        .unwrap_or_default()
        .to_owned();
    (status, response[split + 4..].to_vec())
}

/// Records: launch `test-client`, screenshot, open its popup, screenshot, close it,
/// screenshot. The person sends an annotation along the way.
async fn record_popup_session(session: &Session, name: &str) {
    let client = &session.client;
    let started = call(client, "start_recording", json!({"name": name})).await;
    assert_ne!(started.is_error, Some(true), "{}", text_of(&started));
    let command = env!("CARGO_BIN_EXE_test-client");
    call(
        client,
        "launch",
        json!({"command": command, "screenshot_ms": 0}),
    )
    .await;
    call(client, "wait_until_settled", json!({})).await;
    call(client, "screenshot", json!({})).await;
    call(
        client,
        "click",
        json!({"x": 50, "y": 40, "button": "right"}),
    )
    .await;
    call(client, "wait_until_settled", json!({})).await;
    call(client, "screenshot", json!({})).await;
    let batch = json!({"frame": 0, "annotations": [
        {"kind": "comment", "x": 60, "y": 50, "text": "close this"}
    ]});
    let (status, _) = http(
        session.address,
        "POST",
        "/view/annotations",
        &batch.to_string(),
    )
    .await;
    assert!(status.contains("200"), "{status}");
    call(client, "key", json!({"key": "Escape"})).await;
    call(client, "wait_until_settled", json!({})).await;
    call(client, "screenshot", json!({})).await;
    let stopped = call(client, "stop_recording", json!({})).await;
    assert!(
        text_of(&stopped).starts_with("Stopped recording"),
        "{}",
        text_of(&stopped)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_recorded_session_can_be_watched_and_replays_cleanly() {
    let session = session().await;
    record_popup_session(&session, "popup").await;

    let (_, timeline) = http(
        session.address,
        "GET",
        "/view/recordings/popup/timeline",
        "",
    )
    .await;
    let timeline: Value = serde_json::from_slice(&timeline).expect("the timeline is JSON");
    let events = timeline["events"].as_array().expect("events are listed");
    let tools: Vec<&str> = events.iter().filter_map(|e| e["tool"].as_str()).collect();
    assert_eq!(
        tools.iter().filter(|tool| **tool == "screenshot").count(),
        3,
        "{tools:?}"
    );
    assert!(
        !tools.contains(&"stop_recording"),
        "recording control is not recorded"
    );
    let note = events
        .iter()
        .find(|e| e["kind"] == "annotation")
        .expect("annotation logged");
    assert_eq!(note["comments"], json!(["close this"]));
    assert!(
        !timeline["frames"]
            .as_array()
            .expect("frames listed")
            .is_empty()
    );
    let (status, jpeg) = http(
        session.address,
        "GET",
        "/view/recordings/popup/frames/1",
        "",
    )
    .await;
    assert!(
        status.contains("200") && jpeg.starts_with(&[0xFF, 0xD8]),
        "{status}"
    );
    let (_, page) = http(session.address, "GET", "/view/recordings", "").await;
    assert!(String::from_utf8_lossy(&page).contains("href=\"recordings/popup\""));

    let refused = call(&session.client, "replay", json!({"name": "popup"})).await;
    assert!(
        text_of(&refused).contains("apps are running"),
        "{}",
        text_of(&refused)
    );
    let replayed = call(
        &session.client,
        "replay",
        json!({"name": "popup", "kill_running": true}),
    )
    .await;

    let report = text_of(&replayed);
    assert_ne!(replayed.is_error, Some(true), "{report}");
    assert!(report.contains("3 checks, 0 failed"), "{report}");
    session.shutdown.cancel();
    drop(session.compositor);
}

#[tokio::test(flavor = "multi_thread")]
async fn animated_screenshot_matches_its_exact_checkpoint() {
    use base64::Engine;
    use base64::engine::general_purpose::STANDARD;
    let session = session().await;
    let agent = &session.client;
    let launched = call(
        agent,
        "launch",
        json!({
            "command": env!("CARGO_BIN_EXE_test-client"), "args":["--animate", "1000"]
        }),
    )
    .await;
    assert_ne!(launched.is_error, Some(true));
    call(agent, "wait_for_change", json!({"timeout_ms":500})).await;
    call(agent, "start_recording", json!({"name":"animated"})).await;
    for index in 1..=3 {
        let response = call(agent, "screenshot", json!({})).await;
        let image = response.content[0].as_image().unwrap();
        let expected = STANDARD.decode(&image.data).unwrap();
        let png = session
            .recorder
            .root()
            .join(format!("animated/checkpoints/{index:04}.png"));
        assert!(
            std::fs::read(png).unwrap() == expected,
            "frame {index} changed"
        );
    }
    session.recorder.stop().unwrap();
    session.shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn damaged_recordings_are_rejected_before_killing_running_apps() {
    let session = session().await;
    let agent = &session.client;
    call(agent, "start_recording", json!({"name":"damaged"})).await;
    call(agent, "screenshot", json!({})).await;
    session.recorder.stop().unwrap();
    let events = session.recorder.root().join("damaged/events.jsonl");
    let app = support::launch(session.compositor.handle(), support::test_client_spec()).unwrap();

    for content in [Some("{\"kind\":\"tool_call\"\n"), Some(""), None] {
        if let Some(line) = content {
            std::fs::write(&events, line).unwrap();
        } else {
            std::fs::remove_file(&events).unwrap();
        }
        let result = call(
            agent,
            "replay",
            json!({"name":"damaged","kill_running":true}),
        )
        .await;
        assert_eq!(result.is_error, Some(true), "{}", text_of(&result));
        assert!(
            text_of(&result).contains("events.jsonl"),
            "{}",
            text_of(&result)
        );
        let apps = wayai_core::request(session.compositor.handle(), wayai_core::Command::ListApps)
            .await
            .unwrap();
        assert!(apps.iter().any(|a| a.id == app.id));
    }
    session.shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_never_targets_an_unrelated_app_with_the_same_id() {
    let session = session().await;
    let agent = &session.client;
    let name = json!({"name":"app-ids"});
    call(agent, "start_recording", name.clone()).await;
    // App 1 predated the recording. The replay's first launch gets its number.
    let launch = json!({"command":env!("CARGO_BIN_EXE_test-client")});
    let long_result = format!("{{\"id\":2,\"command\":\"{}\"}}", "x".repeat(2200));
    for (tool, args, result) in [
        ("launch", launch, long_result.as_str()),
        (
            "set_resolution",
            json!({"app":2,"resolution":"640x480"}),
            "ok",
        ),
        (
            "set_resolution",
            json!({"resolution":"800x600"}),
            r#"{"id":1}"#,
        ),
        ("kill", json!({"id":1}), "ok"),
    ] {
        session
            .recorder
            .begin_call(tool, args)
            .unwrap()
            .finish(true, result, None);
    }
    session.recorder.stop().unwrap();

    let replayed = call(agent, "replay", name).await;
    assert_eq!(replayed.is_error, Some(true));
    let report = text_of(&replayed);
    assert_eq!(
        report
            .matches("no replayed launch for recorded app 1")
            .count(),
        2,
        "{report}"
    );
    let apps = support::list_apps(session.compositor.handle());
    assert_eq!(apps.len(), 1, "{report}");
    assert_eq!(apps[0].resolution.to_string(), "640x480", "{report}");
    session.shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_reports_a_successful_screenshot_without_its_checkpoint() {
    let session = session().await;
    let agent = &session.client;
    let name = json!({"name":"missing"});
    call(agent, "start_recording", name.clone()).await;
    session
        .recorder
        .begin_call("screenshot", json!({}))
        .unwrap()
        .finish(true, "screen", None);
    session.recorder.stop().unwrap();
    let replayed = call(agent, "replay", name).await;
    assert_eq!(replayed.is_error, Some(true));
    assert!(text_of(&replayed).contains("no checkpoint"));
    session.shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn replay_fails_a_recorded_failed_assertion_and_skips_rejected_input() {
    let session = session().await;
    let agent = &session.client;
    let golden = json!({"name":"empty.dark"});
    call(agent, "save_golden", golden.clone()).await;
    call(agent, "start_recording", json!({"name":"failed"})).await;
    call(
        agent,
        "launch",
        json!({"command": env!("CARGO_BIN_EXE_test-client")}),
    )
    .await;
    call(agent, "wait_until_settled", json!({})).await;
    let bad = call(agent, "assert_screen", golden).await;
    assert_eq!(bad.is_error, Some(true));
    let rejected = call(agent, "click", json!({"x": 321,"y":1})).await;
    assert_eq!(rejected.is_error, Some(true));
    session.recorder.stop().unwrap();
    let replayed = call(
        agent,
        "replay",
        json!({"name":"failed","kill_running":true}),
    )
    .await;
    assert_eq!(replayed.is_error, Some(true));
    let report = text_of(&replayed);
    assert!(
        report.contains("1 checks, 1 failed, 1 recorded calls skipped"),
        "{report}"
    );
    session.shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replay_catches_a_changed_screen() {
    let session = session().await;
    record_popup_session(&session, "regression").await;
    // As if the app changed: the same click now opens the popup elsewhere.
    let events = session.recorder.root().join("regression/events.jsonl");
    let recorded = std::fs::read_to_string(&events).expect("the events file exists");
    std::fs::write(&events, recorded.replace(r#""x":50"#, r#""x":150"#))
        .expect("the events file is writable");

    let replayed = call(
        &session.client,
        "replay",
        json!({"name": "regression", "kill_running": true, "checkpoint_timeout_ms": 1000}),
    )
    .await;

    let report = text_of(&replayed);
    assert_eq!(replayed.is_error, Some(true), "{report}");
    assert!(report.contains("1 failed"), "{report}");
    assert!(
        report.contains("differs from the recorded screenshot"),
        "{report}"
    );
    assert!(
        replayed
            .content
            .iter()
            .any(|block| block.as_image().is_some())
    );
    session.shutdown.cancel();
    drop(session.compositor);
}

#[tokio::test(flavor = "multi_thread")]
async fn recording_auto_stops_at_max_duration_and_stop_recording_reports_it() {
    let session = session().await;
    let client = &session.client;

    let bad = call(
        client,
        "start_recording",
        json!({"name": "zero", "max_duration_secs": 0}),
    )
    .await;
    assert_eq!(bad.is_error, Some(true));

    let started = call(
        client,
        "start_recording",
        json!({"name": "capped", "max_duration_secs": 1}),
    )
    .await;
    assert_ne!(started.is_error, Some(true), "{}", text_of(&started));
    assert!(
        text_of(&started).contains("auto-stops after 1 s"),
        "{}",
        text_of(&started)
    );

    tokio::time::sleep(std::time::Duration::from_millis(1300)).await;

    let listed = text_of(&call(client, "list_recordings", json!({})).await);
    let listed: Value = serde_json::from_str(&listed).expect("list_recordings returns JSON");
    assert!(listed["recording_now"].is_null(), "{listed}");

    let stopped = call(client, "stop_recording", json!({})).await;
    assert_ne!(stopped.is_error, Some(true), "{}", text_of(&stopped));
    assert!(
        text_of(&stopped).contains("already stopped automatically after reaching its 1 s limit"),
        "{}",
        text_of(&stopped)
    );

    let second_stop = call(client, "stop_recording", json!({})).await;
    assert_eq!(second_stop.is_error, Some(true));

    session.shutdown.cancel();
    drop(session.compositor);
}
