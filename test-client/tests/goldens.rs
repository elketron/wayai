//! End-to-end: visual assertions against golden screenshots, over MCP.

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
use wayai_compositor::RunningCompositor;
use wayai_core::CommandSink;

type Client = RunningService<RoleClient, ClientConfig>;

/// A 320x200 compositor showing `test-client`, and an MCP client for it.
async fn session() -> (RunningCompositor, Client, CancellationToken) {
    let compositor = support::compositor(320, 200);
    let app = support::launch(compositor.handle(), support::test_client_spec())
        .expect("test-client launches");
    support::app_events_until(compositor.handle(), app.id, |e| {
        matches!(e, ClientEvent::KeyboardEnter)
    });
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
    let client = ClientConfig::default()
        .serve(StreamableHttpClientTransport::from_uri(url))
        .await
        .expect("the MCP client connects");
    (compositor, client, shutdown)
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

fn has_image(result: &CallToolResult) -> bool {
    result
        .content
        .iter()
        .any(|block| block.as_image().is_some())
}

/// Right-clicks at (50, 40): `test-client` opens its 40x30 popup there.
async fn open_popup(client: &Client) {
    call(
        client,
        "click",
        json!({"x": 50, "y": 40, "button": "right"}),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_screen_fails_with_where_it_changed() {
    let (_compositor, client, shutdown) = session().await;

    let saved = call(&client, "save_golden", json!({"name": "pattern"})).await;
    assert!(
        text_of(&saved).starts_with("Saved golden \"pattern\""),
        "{}",
        text_of(&saved)
    );
    assert!(has_image(&saved));
    let same = call(&client, "assert_screen", json!({"name": "pattern"})).await;
    assert_ne!(same.is_error, Some(true), "{}", text_of(&same));
    assert!(
        text_of(&same).starts_with("Matches golden"),
        "{}",
        text_of(&same)
    );

    open_popup(&client).await;
    let changed = call(
        &client,
        "assert_screen",
        json!({"name": "pattern", "timeout_ms": 0}),
    )
    .await;

    assert_eq!(changed.is_error, Some(true));
    let report = text_of(&changed);
    // Exactly the popup: the agent cursor, also near there, is never compared.
    assert!(
        report.contains("1200 of 64000 compared pixels differ"),
        "{report}"
    );
    assert!(report.contains("all within 40x30 at"), "{report}");
    assert!(
        has_image(&changed),
        "a failure shows golden | current | diff"
    );

    let ignored = call(
        &client,
        "assert_screen",
        json!({"name": "pattern", "ignore": [{"x": 40, "y": 30, "width": 60, "height": 50}]}),
    )
    .await;
    assert!(
        text_of(&ignored).starts_with("Matches golden"),
        "{}",
        text_of(&ignored)
    );
    shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn region_goldens_can_wait_for_the_screen_to_match() {
    let (_compositor, client, shutdown) = session().await;
    open_popup(&client).await;
    let region = json!({"x": 40, "y": 30, "width": 60, "height": 50});
    let saved = call(
        &client,
        "save_golden",
        json!({"name": "menu", "region": region}),
    )
    .await;
    assert!(
        text_of(&saved).contains("region 60x50"),
        "{}",
        text_of(&saved)
    );
    call(&client, "key", json!({"key": "Escape"})).await;

    let waiting = call(
        &client,
        "assert_screen",
        json!({"name": "menu", "timeout_ms": 5000}),
    );
    let reopening = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        open_popup(&client).await;
    };
    let (matched, ()) = tokio::join!(waiting, reopening);

    assert!(
        text_of(&matched).starts_with("Matches golden \"menu\""),
        "{}",
        text_of(&matched)
    );
    let listed = text_of(&call(&client, "list_goldens", json!({})).await);
    assert!(listed.contains(r#""name": "menu""#), "{listed}");
    shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn golden_names_cannot_escape_the_directory() {
    let (_compositor, client, shutdown) = session().await;

    let escaping = call(&client, "save_golden", json!({"name": "a/../x"})).await;
    let hidden = call(&client, "save_golden", json!({"name": "../x"})).await;
    let missing = call(&client, "assert_screen", json!({"name": "never-saved"})).await;

    assert_eq!(escaping.is_error, Some(true));
    assert!(
        text_of(&escaping).contains("may only use letters"),
        "{}",
        text_of(&escaping)
    );
    assert!(
        text_of(&hidden).contains("must not start with '.'"),
        "{}",
        text_of(&hidden)
    );
    assert_eq!(missing.is_error, Some(true));
    assert!(
        text_of(&missing).contains("save one with save_golden"),
        "{}",
        text_of(&missing)
    );
    shutdown.cancel();
}
