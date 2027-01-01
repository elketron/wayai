//! End-to-end: a person annotates in the viewer, the agent reads it over MCP.

mod support;

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use wayai_core::{AnnotationStore, CommandSink};

type Client = support::McpClient;

/// Serves MCP and the viewer together, sharing one annotation store, like the binary.
async fn serve(sink: Arc<dyn CommandSink>, shutdown: &CancellationToken) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port is free");
    let address = listener
        .local_addr()
        .expect("a bound listener has an address");
    let store = Arc::new(AnnotationStore::default());
    let shared = support::shared(Arc::clone(&sink), Arc::clone(&store));
    let recorder = shared.recorder.clone();
    let drive = Arc::clone(&shared.drive);
    let app = wayai_mcp::router(shared, true, shutdown).merge(wayai_viewer::router(
        sink, store, recorder, drive, "eng", true,
    ));
    let app = support::access().protect(app);
    let shutdown = shutdown.clone();
    tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown.cancelled_owned())
            .await
    });
    address
}

/// Posts a batch the way the viewer page does; returns the HTTP status line and body.
async fn post_batch(address: std::net::SocketAddr, body: &Value) -> (String, String) {
    let body = body.to_string();
    let request = format!(
        "POST /view/annotations HTTP/1.1\r\nHost: {address}\r\nAuthorization: {}\r\n\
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
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .await
        .expect("the response is UTF-8");
    let status = response.lines().next().unwrap_or_default().to_owned();
    let body = response
        .split("\r\n\r\n")
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    (status, body)
}

/// What the viewer page polls: the sent batches with the agent's replies.
async fn statuses(address: std::net::SocketAddr) -> Value {
    let request = format!(
        "GET /view/annotations HTTP/1.1\r\nHost: {address}\r\nAuthorization: {}\r\n\
         Connection: close\r\n\r\n",
        support::bearer()
    );
    let mut stream = tokio::net::TcpStream::connect(address)
        .await
        .expect("the viewer accepts connections");
    stream
        .write_all(request.as_bytes())
        .await
        .expect("the request is sent");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .await
        .expect("the response is UTF-8");
    let body = response.split("\r\n\r\n").nth(1).unwrap_or_default();
    serde_json::from_str(body).expect("the viewer answers with JSON")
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

fn texts(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|block| block.as_text())
        .map(|text| text.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// RGB of pixel `(x, y)` in the first PNG of a result.
fn png_pixel(result: &CallToolResult, x: usize, y: usize) -> [u8; 3] {
    let image = result
        .content
        .iter()
        .find_map(|block| block.as_image())
        .expect("the result has an image");
    let bytes = STANDARD.decode(&image.data).expect("image data is base64");
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .expect("image is a PNG");
    let size = reader
        .output_buffer_size()
        .expect("PNG size fits in memory");
    let mut rgb = vec![0; size];
    let info = reader.next_frame(&mut rgb).expect("PNG decodes");
    let index = (y * info.width as usize + x) * 3;
    [rgb[index], rgb[index + 1], rgb[index + 2]]
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_reads_what_a_person_annotated() {
    let compositor = support::compositor(320, 200);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let shutdown = CancellationToken::new();
    let address = serve(sink, &shutdown).await;
    let client = support::mcp_client(format!("http://{address}/mcp")).await;

    let batch = json!({"frame": 0, "annotations": [
        {"kind": "box", "x": 20, "y": 20, "width": 60, "height": 40, "text": "move this up"},
        {"kind": "comment", "x": 200, "y": 100, "text": "this should be blue"}
    ]});
    let (status, body) = post_batch(address, &batch).await;
    assert!(status.contains("200"), "{status} {body}");
    assert_eq!(body, r#"{"id":1}"#);
    let status = &statuses(address).await[0];
    assert_eq!(status["marks"], 2);
    assert_eq!(
        status["comments"],
        json!(["move this up", "this should be blue"])
    );

    // Any tool result now says annotations are waiting.
    let waited = call(&client, "wait", json!({"ms": 1})).await;
    assert!(
        texts(&waited).contains("annotation batch(es) #1"),
        "{}",
        texts(&waited)
    );

    // Screenshots show the unread markup unless asked not to.
    let marked = call(&client, "screenshot", json!({})).await;
    let clean = call(&client, "screenshot", json!({"annotations": false})).await;
    assert!(png_pixel(&marked, 20, 40)[0] > 200, "box edge drawn in red");
    assert_eq!(png_pixel(&clean, 20, 40), [0, 0, 0]);

    let read = call(&client, "annotations", json!({})).await;
    let listed = texts(&read);
    assert!(listed.contains(r#""kind": "box""#), "{listed}");
    assert!(listed.contains(r#""text": "move this up""#), "{listed}");
    assert!(listed.contains("this should be blue"), "{listed}");
    assert!(listed.contains(r#""frame": "320x200""#), "{listed}");
    assert!(
        png_pixel(&read, 20, 40)[0] > 200,
        "the batch's frame shows the markup"
    );

    // Read now: no more notes, clean screenshots, history still available.
    let after = call(&client, "wait", json!({"ms": 1})).await;
    assert!(!texts(&after).contains("annotation"), "{}", texts(&after));
    let unmarked = call(&client, "screenshot", json!({})).await;
    assert_eq!(png_pixel(&unmarked, 20, 40), [0, 0, 0]);
    let none = call(&client, "annotations", json!({})).await;
    assert_eq!(texts(&none), "No unread annotations.");
    let history = call(&client, "annotations", json!({"history": 5})).await;
    assert!(texts(&history).contains(r#""batch": 1"#));

    let _ = client.cancel().await;
    shutdown.cancel();
    tokio::task::spawn_blocking(move || compositor.shutdown())
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn viewer_rejects_marks_outside_the_frame() {
    let compositor = support::compositor(64, 48);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let shutdown = CancellationToken::new();
    let address = serve(sink, &shutdown).await;

    let batch = json!({"frame": 0, "annotations": [
        {"kind": "comment", "x": 64, "y": 0, "text": "off screen"}
    ]});
    let (status, body) = post_batch(address, &batch).await;

    assert!(status.contains("422"), "{status} {body}");
    assert!(body.contains("outside the 64x48 frame"), "{body}");
    let missing = json!({"frame": 999_999, "annotations": [
        {"kind": "comment", "x": 1, "y": 2, "text": "missing"}
    ]});
    let (status, body) = post_batch(address, &missing).await;
    assert!(status.contains("409") && body.contains("expired"));
    shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_batch_keeps_the_frame_it_was_drawn_on() {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;

    let compositor = support::compositor(320, 200);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let shutdown = CancellationToken::new();
    let address = serve(sink, &shutdown).await;
    let mut stream = support::viewer_socket(address).await;
    let Some(Ok(Message::Binary(first))) = stream.next().await else {
        panic!("the viewer streams a first frame");
    };
    let seq = u64::from_be_bytes(first[..8].try_into().unwrap());

    // The screen changes (an app appears) before the person sends what they drew.
    let handle = compositor.handle().clone();
    tokio::task::spawn_blocking(move || {
        support::launch(&handle, support::test_client_spec()).unwrap();
        support::wait_for_screenshot(&handle, |shot| {
            shot.pixel(0, 0) == Some(test_client::pattern::TOP_LEFT)
        });
    })
    .await
    .unwrap();
    let batch = json!({"frame": seq, "annotations": [
        {"kind": "comment", "x": 300, "y": 180, "text": "drawn on the empty screen"}
    ]});
    let (status, _) = post_batch(address, &batch).await;
    assert!(status.contains("200"), "{status}");

    let client = support::mcp_client(format!("http://{address}/mcp")).await;
    let live = call(&client, "screenshot", json!({})).await;
    assert!(
        !texts(&live).contains("drawn on it in red"),
        "unrelated app"
    );
    let read = call(&client, "annotations", json!({})).await;
    assert_eq!(
        png_pixel(&read, 0, 0),
        [0, 0, 0],
        "the frame is the one drawn on"
    );

    let _ = client.cancel().await;
    shutdown.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn agent_replies_and_resolutions_reach_the_viewer() {
    let compositor = support::compositor(64, 48);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let shutdown = CancellationToken::new();
    let address = serve(sink, &shutdown).await;
    let client = support::mcp_client(format!("http://{address}/mcp")).await;
    let batch = json!({"frame": 0, "annotations": [
        {"kind": "comment", "x": 10, "y": 10, "text": "make this bigger"}
    ]});
    post_batch(address, &batch).await;

    let sent = statuses(address).await;
    assert_eq!(sent[0]["comments"], json!(["make this bigger"]));
    assert_eq!(sent[0]["read"], json!(false));

    let replied = call(
        &client,
        "reply_annotation",
        json!({"id": 1, "message": "Doubled the font size.", "resolve": true}),
    )
    .await;
    assert!(
        texts(&replied).contains("Replied to batch #1 and marked it resolved"),
        "{}",
        texts(&replied)
    );

    let answered = statuses(address).await;
    assert_eq!(answered[0]["read"], json!(true));
    assert_eq!(answered[0]["resolved"], json!(true));
    assert_eq!(
        answered[0]["replies"][0]["text"],
        json!("Doubled the font size.")
    );
    // Replying counts as reading: no more notes about it.
    let after = call(&client, "wait", json!({"ms": 1})).await;
    assert!(!texts(&after).contains("annotation"), "{}", texts(&after));
    let history = call(&client, "annotations", json!({"history": 1})).await;
    assert!(
        texts(&history).contains(r#""resolved": true"#),
        "{}",
        texts(&history)
    );
    assert!(texts(&history).contains("Doubled the font size."));

    let unknown = call(
        &client,
        "reply_annotation",
        json!({"id": 9, "resolve": true}),
    )
    .await;
    assert_eq!(unknown.is_error, Some(true));
    assert!(texts(&unknown).contains("batch 9 is not in the history"));

    let _ = client.cancel().await;
    shutdown.cancel();
    tokio::task::spawn_blocking(move || compositor.shutdown())
        .await
        .unwrap()
        .unwrap();
}
