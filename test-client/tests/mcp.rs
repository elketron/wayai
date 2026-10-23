//! End-to-end: an MCP client drives the real compositor and `test-client` over HTTP, the
//! way an agent does.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult, ClientConfig};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use serde_json::{Value, json};
use test_client::pattern;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wayai_core::CommandSink;

type Client = RunningService<RoleClient, ClientConfig>;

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

/// Decodes the PNG in a screenshot result into (width, height, RGB bytes).
fn image_of(result: &CallToolResult) -> (u32, u32, Vec<u8>) {
    let image = result
        .content
        .iter()
        .find_map(|block| block.as_image())
        .expect("screenshot returns an image");
    assert_eq!(image.mime_type, "image/png");
    let bytes = STANDARD.decode(&image.data).expect("image data is base64");
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .expect("image is a PNG");
    let size = reader
        .output_buffer_size()
        .expect("PNG size fits in memory");
    let mut rgb = vec![0; size];
    let info = reader.next_frame(&mut rgb).expect("PNG decodes");
    rgb.truncate(info.buffer_size());
    (info.width, info.height, rgb)
}

/// Calls `tool` until its text output satisfies `ready`.
async fn poll(client: &Client, tool: &'static str, args: Value, ready: impl Fn(&str) -> bool) {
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

#[tokio::test(flavor = "multi_thread")]
async fn agent_launches_sees_clicks_and_reads_logs_over_mcp() {
    let compositor = support::compositor(320, 200);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let shutdown = CancellationToken::new();
    let annotations = Arc::new(wayai_core::AnnotationStore::default());
    let server = tokio::spawn(wayai_mcp::serve(
        support::shared(sink, annotations),
        listener,
        shutdown.clone(),
    ));
    let transport = StreamableHttpClientTransport::from_uri(url);
    let client = ClientConfig::default().serve(transport).await.unwrap();

    let mut tools: Vec<String> = client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|tool| tool.name.to_string())
        .collect();
    tools.sort();
    let expected = [
        "annotations",
        "assert_screen",
        "click",
        "click_text",
        "double_click",
        "drag",
        "find_text",
        "frame_stats",
        "key",
        "kill",
        "launch",
        "list_apps",
        "list_goldens",
        "list_recordings",
        "logs",
        "move",
        "pinch",
        "replay",
        "reply_annotation",
        "restart",
        "save_golden",
        "screenshot",
        "scroll",
        "start_recording",
        "stop_recording",
        "swipe",
        "switch_to",
        "tap",
        "type_text",
        "wait",
        "wait_for_change",
        "wait_until_settled",
    ];
    assert_eq!(tools, expected);

    let launched = call(
        &client,
        "launch",
        json!({"command": env!("CARGO_BIN_EXE_test-client")}),
    )
    .await;
    assert_ne!(launched.is_error, Some(true), "{}", text_of(&launched));
    assert!(text_of(&launched).contains(r#""id": 1"#));
    poll(&client, "list_apps", json!({}), |out| {
        out.contains(r#""visible": true"#)
    })
    .await;

    let (width, height, rgb) = image_of(&call(&client, "screenshot", json!({})).await);
    assert_eq!((width, height), (320, 200));
    assert_eq!(rgb[..3], pattern::TOP_LEFT[..3]);

    let region = json!({"scale": 0.5, "region": {"x": 160, "y": 100, "width": 160, "height": 100}});
    let cropped = call(&client, "screenshot", region).await;
    let (width, height, rgb) = image_of(&cropped);
    assert_eq!((width, height), (80, 50));
    assert_eq!(rgb[..3], pattern::BOTTOM_RIGHT[..3]);
    assert!(text_of(&cropped).contains("add (160, 100)"));

    let clicked = call(&client, "click", json!({"x": 100, "y": 50})).await;
    assert_eq!(text_of(&clicked), "Clicked left at (100, 50).");
    // test-client reports input on stdout, so the click shows up in its logs.
    poll(&client, "logs", json!({"id": 1}), |out| {
        out.contains(r#""event":"button","code":272,"pressed":true,"x":100.0,"y":50.0"#)
    })
    .await;

    let outside = call(&client, "click", json!({"x": 320, "y": 0})).await;
    assert_eq!(outside.is_error, Some(true));
    assert!(text_of(&outside).contains("outside the 320x200 output"));
    let bad_key = call(&client, "key", json!({"key": "hyper+a"})).await;
    assert_eq!(bad_key.is_error, Some(true));

    let killed = call(&client, "kill", json!({"id": 1})).await;
    assert!(text_of(&killed).contains("killed by signal"));
    let unknown = call(&client, "logs", json!({"id": 9})).await;
    assert_eq!(unknown.is_error, Some(true));
    assert!(text_of(&unknown).contains("no app with id 9"));

    let _ = client.cancel().await;
    shutdown.cancel();
    server.await.unwrap().unwrap();
    tokio::task::spawn_blocking(move || compositor.shutdown())
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn wait_for_change_sees_an_app_appear_and_times_out_on_a_still_screen() {
    let compositor = support::compositor(320, 200);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let shutdown = CancellationToken::new();
    let annotations = Arc::new(wayai_core::AnnotationStore::default());
    let server = tokio::spawn(wayai_mcp::serve(
        support::shared(sink, annotations),
        listener,
        shutdown.clone(),
    ));
    let transport = StreamableHttpClientTransport::from_uri(url);
    let client = ClientConfig::default().serve(transport).await.unwrap();

    let still = call(&client, "wait_for_change", json!({"timeout_ms": 200})).await;
    assert!(
        text_of(&still).starts_with("No change within 200 ms"),
        "{}",
        text_of(&still)
    );

    let waiting = call(&client, "wait_for_change", json!({"timeout_ms": 10000}));
    let launching = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        call(
            &client,
            "launch",
            json!({"command": env!("CARGO_BIN_EXE_test-client")}),
        )
        .await
    };
    let (changed, launched) = tokio::join!(waiting, launching);
    assert_ne!(launched.is_error, Some(true), "{}", text_of(&launched));
    assert!(
        text_of(&changed).starts_with("Screen changed after"),
        "{}",
        text_of(&changed)
    );

    let waited = call(&client, "wait", json!({"ms": 10})).await;
    assert_eq!(text_of(&waited), "Waited 10 ms.");
    let too_long = call(&client, "wait", json!({"ms": 60001})).await;
    assert_eq!(too_long.is_error, Some(true));

    let _ = client.cancel().await;
    shutdown.cancel();
    server.await.unwrap().unwrap();
    tokio::task::spawn_blocking(move || compositor.shutdown())
        .await
        .unwrap()
        .unwrap();
}
