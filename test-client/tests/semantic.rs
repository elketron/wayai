//! End-to-end: finding and clicking UI by its text through the accessibility tree, with
//! `test-client --a11y` publishing named buttons over its colored quadrants. Needs
//! at-spi2-core; passes trivially without it.

mod support;

use std::sync::Arc;

use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult, ClientConfig};
use rmcp::service::{RoleClient, RunningService};
use rmcp::transport::StreamableHttpClientTransport;
use serde_json::{Value, json};
use test_client::event::ClientEvent;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wayai_core::{AppId, CommandSink};
use wayai_find::A11yBus;
use wayai_mcp::TextFinder;

type Client = RunningService<RoleClient, ClientConfig>;

const BTN_LEFT: u32 = 0x110;

struct Session {
    compositor: wayai_compositor::RunningCompositor,
    client: Client,
    app: AppId,
    shutdown: CancellationToken,
    // Last, so the bus outlives the apps on it.
    _bus: A11yBus,
}

/// A 320x200 compositor on a private accessibility bus, `test-client --a11y` drawn and
/// focused, and an MCP client whose finder reads that bus. `None` without at-spi2-core.
async fn session() -> Option<Session> {
    let bus = A11yBus::start().ok()?;
    let compositor = support::compositor_with_app_env(320, 200, bus.app_env());
    let spec = support::spec(env!("CARGO_BIN_EXE_test-client"), &["--a11y"]);
    let app = support::launch(compositor.handle(), spec).expect("test-client launches");
    support::app_events_until(compositor.handle(), app.id, |e| {
        matches!(e, ClientEvent::KeyboardEnter)
    });
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let mut shared = support::shared(sink, Arc::default());
    shared.finder = TextFinder::new(Some(bus.address().to_owned()), "eng");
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
    tokio::spawn(wayai_mcp::serve(shared, listener, shutdown.clone()));
    let client = ClientConfig::default()
        .serve(StreamableHttpClientTransport::from_uri(url))
        .await
        .expect("the MCP client connects");
    Some(Session {
        compositor,
        client,
        app: app.id,
        shutdown,
        _bus: bus,
    })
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

#[tokio::test(flavor = "multi_thread")]
async fn click_text_presses_the_named_element() {
    let Some(session) = session().await else {
        return;
    };

    let clicked = call(&session.client, "click_text", json!({"text": "green"})).await;

    assert_eq!(
        text_of(&clicked),
        "Clicked push button \"Green\" at (240, 50)."
    );
    let events = support::app_events_until(session.compositor.handle(), session.app, |e| {
        matches!(e, ClientEvent::Button { pressed: true, .. })
    });
    assert_eq!(
        events.last(),
        Some(&ClientEvent::Button {
            code: BTN_LEFT,
            pressed: true,
            x: 240.0,
            y: 50.0
        })
    );
    session.shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn find_text_lists_only_showing_elements_with_their_boxes() {
    let Some(session) = session().await else {
        return;
    };

    let found = call(
        &session.client,
        "find_text",
        json!({"text": "blue", "source": "accessibility"}),
    )
    .await;
    let hidden = call(
        &session.client,
        "find_text",
        json!({"text": "hidden", "source": "accessibility"}),
    )
    .await;

    let found: Value = serde_json::from_str(&text_of(&found)).expect("find_text returns JSON");
    assert_eq!(found["source"], "accessibility");
    let blue = &found["matches"][0];
    assert_eq!(
        (
            &blue["role"],
            &blue["x"],
            &blue["y"],
            &blue["width"],
            &blue["height"]
        ),
        (
            &json!("push button"),
            &json!(0),
            &json!(100),
            &json!(160),
            &json!(100)
        )
    );
    let hidden: Value = serde_json::from_str(&text_of(&hidden)).expect("find_text returns JSON");
    assert_eq!(
        hidden["matches"],
        json!([]),
        "elements that are not showing are skipped"
    );
    let missing = call(
        &session.client,
        "click_text",
        json!({"text": "purple", "source": "accessibility"}),
    )
    .await;
    assert_eq!(missing.is_error, Some(true));
    assert!(text_of(&missing).contains("no element with the text \"purple\""));
    session.shutdown.cancel();
}
