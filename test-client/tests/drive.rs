//! End-to-end: a person drives the app from the viewer socket, and the agent waits.

mod support;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::SinkExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use serde_json::{Value, json};
use support::ClientProcess;
use test_client::event::ClientEvent;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;
use tokio_util::sync::CancellationToken;
use wayai_compositor::RunningCompositor;
use wayai_core::{AnnotationStore, CommandSink, DriveControl, RecordingName, Resolution};
use wayai_record::{Recorder, TimelineEvent};

type Client = support::McpClient;
type Socket = support::ViewerSocket;

const BTN_LEFT: u32 = 0x110;
const KEY_A: u32 = 30;

/// A compositor with MCP and the viewer served together, as the binary does.
struct Session {
    compositor: RunningCompositor,
    address: SocketAddr,
    drive: Arc<DriveControl>,
    recorder: Recorder,
    shutdown: CancellationToken,
}

impl Session {
    async fn start(drive_enabled: bool) -> Self {
        let compositor = support::compositor(320, 200);
        let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
        let store = Arc::new(AnnotationStore::default());
        let mut shared = support::shared(Arc::clone(&sink), Arc::clone(&store));
        shared.drive = Arc::new(DriveControl::new(drive_enabled));
        let drive = Arc::clone(&shared.drive);
        let recorder = shared.recorder.clone();
        let shutdown = CancellationToken::new();
        let app = wayai_mcp::router(shared, true, &shutdown).merge(wayai_viewer::router(
            sink,
            store,
            recorder.clone(),
            Arc::clone(&drive),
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
        Self {
            compositor,
            address,
            drive,
            recorder,
            shutdown,
        }
    }

    async fn agent(&self) -> Client {
        support::mcp_client(format!("http://{}/mcp", self.address)).await
    }

    async fn viewer(&self) -> Socket {
        support::viewer_socket(self.address).await
    }

    fn client(&self) -> ClientProcess {
        let client = ClientProcess::launch(self.compositor.socket_name());
        client.wait_until_ready();
        client
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

async fn say(socket: &mut Socket, message: Value) {
    socket
        .send(Message::text(message.to_string()))
        .await
        .expect("the viewer socket takes the message");
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + support::TIMEOUT;
    while !done() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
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
        .collect::<Vec<_>>()
        .join("\n")
}

fn is_button(event: &ClientEvent, pressed: bool) -> bool {
    matches!(event, ClientEvent::Button { pressed: p, .. } if *p == pressed)
}

fn is_key(event: &ClientEvent, pressed: bool) -> bool {
    matches!(event, ClientEvent::Key { raw_code: KEY_A, pressed: p, .. } if *p == pressed)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "local latency benchmark; run with --ignored --nocapture"]
async fn drive_motion_latency() {
    let session = Session::start(true).await;
    let client = session.client();
    let mut socket = session.viewer().await;
    socket.get_ref().get_ref().set_nodelay(true).unwrap();
    say(&mut socket, json!({"t": "drive", "on": true})).await;
    say(&mut socket, json!({"t": "move", "x": 10, "y": 50})).await;
    client.wait_for(|e| matches!(e, ClientEvent::PointerEnter { .. }));
    let mut samples = Vec::new();
    for x in 20..220 {
        tokio::time::sleep(Duration::from_millis(7)).await;
        let start = Instant::now();
        say(&mut socket, json!({"t": "move", "x": x, "y": 50})).await;
        client.wait_for(
            |e| matches!(e, ClientEvent::PointerMotion { x: px, .. } if (*px - f64::from(x)).abs() < 0.5),
        );
        samples.push(start.elapsed());
    }
    samples.sort();
    let subscriber = tracing_subscriber::fmt().with_test_writer().finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    tracing::info!(
        "loopback WebSocket to app event: p50 {:?}, p95 {:?}, p99 {:?}",
        samples[99],
        samples[189],
        samples[197]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn input_sent_through_the_socket_reaches_the_app() {
    let session = Session::start(true).await;
    let client = session.client();
    let mut socket = session.viewer().await;

    say(&mut socket, json!({"t": "drive", "on": true})).await;
    say(&mut socket, json!({"t": "move", "x": 100, "y": 50})).await;
    say(
        &mut socket,
        json!({"t": "button", "button": "left", "down": true}),
    )
    .await;
    say(&mut socket, json!({"t": "move", "x": 180, "y": 120})).await;
    say(
        &mut socket,
        json!({"t": "button", "button": "left", "down": false}),
    )
    .await;
    say(
        &mut socket,
        json!({"t": "key", "code": "KeyA", "down": true}),
    )
    .await;
    say(
        &mut socket,
        json!({"t": "key", "code": "KeyA", "down": false}),
    )
    .await;
    say(&mut socket, json!({"t": "wheel", "dx": 0, "dy": 2})).await;

    let events = client.events_until(|e| matches!(e, ClientEvent::Axis { .. }));
    let find = |wanted: &dyn Fn(&ClientEvent) -> bool| events.iter().position(wanted);
    // The first motion onto the surface is reported as the pointer entering it.
    let motion = find(&|e| matches!(e, ClientEvent::PointerEnter { x: 100.0, y: 50.0 }));
    let press = find(&|e| is_button(e, true));
    let drag = find(&|e| matches!(e, ClientEvent::PointerMotion { x: 180.0, y: 120.0 }));
    let release = find(&|e| is_button(e, false));
    let key_down = find(&|e| is_key(e, true));
    let key_up = find(&|e| is_key(e, false));
    let order = [motion, press, drag, release, key_down, key_up];
    assert!(
        order.iter().all(Option::is_some) && order.is_sorted(),
        "pointer, button and key events arrive in the order sent: {events:#?}"
    );
    assert_eq!(
        events[press.unwrap()],
        ClientEvent::Button {
            code: BTN_LEFT,
            pressed: true,
            x: 100.0,
            y: 50.0
        },
        "the press happens where the pointer was moved"
    );
    assert!(matches!(
        events.last(),
        Some(ClientEvent::Axis { dy_v120: 240, .. })
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn input_is_ignored_unless_drive_is_on() {
    let session = Session::start(true).await;
    let client = session.client();
    let mut socket = session.viewer().await;

    say(&mut socket, json!({"t": "move", "x": 100, "y": 50})).await;
    say(
        &mut socket,
        json!({"t": "key", "code": "KeyA", "down": true}),
    )
    .await;
    let agent = session.agent().await;
    let clicked = call(&agent, "click", json!({"x": 200, "y": 150})).await;

    assert_ne!(clicked.is_error, Some(true), "{}", text_of(&clicked));
    let events = client.events_until(|e| is_button(e, true));
    assert!(
        events.iter().all(|e| !matches!(e, ClientEvent::Key { .. }))
            && !events.contains(&ClientEvent::PointerMotion { x: 100.0, y: 50.0 }),
        "nothing the page sent before Drive was turned on reached the app: {events:#?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_drive_disabled_the_server_ignores_input_and_the_page_has_no_button() {
    let session = Session::start(false).await;
    let client = session.client();
    let mut socket = session.viewer().await;

    say(&mut socket, json!({"t": "drive", "on": true})).await;
    say(&mut socket, json!({"t": "move", "x": 100, "y": 50})).await;
    say(
        &mut socket,
        json!({"t": "button", "button": "left", "down": true}),
    )
    .await;
    say(
        &mut socket,
        json!({"t": "key", "code": "KeyA", "down": true}),
    )
    .await;
    let agent = session.agent().await;
    let clicked = call(&agent, "click", json!({"x": 200, "y": 150})).await;

    assert!(!session.drive.is_driven(), "Drive never starts");
    assert_ne!(clicked.is_error, Some(true), "{}", text_of(&clicked));
    let events = client.events_until(|e| is_button(e, true));
    assert!(
        events.iter().all(|e| !matches!(e, ClientEvent::Key { .. }))
            && !events.contains(&ClientEvent::PointerMotion { x: 100.0, y: 50.0 }),
        "{events:#?}"
    );
    let page = reqwest_free_get(session.address, "/view").await;
    assert!(!page.contains(r#"id="drive""#), "no Drive button");
    assert!(
        !page.contains(r#"id="fit""#),
        "no Fit either: it needs the right to drive"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_agent_waits_while_a_person_drives_and_is_told_once_afterwards() {
    let session = Session::start(true).await;
    let agent = session.agent().await;
    let mut socket = session.viewer().await;

    say(&mut socket, json!({"t": "drive", "on": true})).await;
    say(&mut socket, json!({"t": "move", "x": 10, "y": 10})).await;
    until("Drive starts", || session.drive.is_driven()).await;

    let refused = call(&agent, "click", json!({"x": 5, "y": 5})).await;
    let by_label = call(&agent, "click_text", json!({"text": "Save"})).await;
    let typed = call(&agent, "type_text", json!({"text": "hi"})).await;
    let tapped = call(&agent, "tap", json!({"x": 5, "y": 5})).await;
    let message = text_of(&refused);
    assert_eq!(refused.is_error, Some(true));
    assert_eq!(by_label.is_error, Some(true));
    assert_eq!(text_of(&by_label), message, "refuse before looking up text");
    assert_eq!(typed.is_error, Some(true));
    assert_eq!(tapped.is_error, Some(true));
    assert!(
        message.contains("person") && message.contains("wait_until_settled"),
        "{message}"
    );
    let apps = call(&agent, "list_apps", json!({})).await;
    let shot = call(&agent, "screenshot", json!({})).await;
    assert_ne!(apps.is_error, Some(true));
    assert_ne!(shot.is_error, Some(true));
    assert!(!text_of(&shot).contains("drove"), "no notice while driving");

    say(&mut socket, json!({"t": "drive", "on": false})).await;
    until("Drive ends", || !session.drive.is_driven()).await;

    let first = call(&agent, "list_apps", json!({})).await;
    let second = call(&agent, "list_apps", json!({})).await;
    assert!(
        text_of(&first).contains("A person drove the app"),
        "{}",
        text_of(&first)
    );
    assert!(!text_of(&second).contains("drove"), "the notice comes once");
    let clicked = call(&agent, "click", json!({"x": 5, "y": 5})).await;
    assert_ne!(clicked.is_error, Some(true), "{}", text_of(&clicked));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_disconnect_releases_held_keys_and_buttons_and_ends_drive() {
    let session = Session::start(true).await;
    let client = session.client();
    let mut socket = session.viewer().await;

    say(&mut socket, json!({"t": "drive", "on": true})).await;
    say(&mut socket, json!({"t": "move", "x": 60, "y": 40})).await;
    say(
        &mut socket,
        json!({"t": "button", "button": "left", "down": true}),
    )
    .await;
    say(
        &mut socket,
        json!({"t": "key", "code": "KeyA", "down": true}),
    )
    .await;
    client.wait_for(|e| is_button(e, true));
    client.wait_for(|e| is_key(e, true));
    drop(socket);

    client.wait_for(|e| is_key(e, false));
    client.wait_for(|e| is_button(e, false));
    until("Drive ends", || !session.drive.is_driven()).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn driving_is_marked_on_the_recording() {
    let session = Session::start(true).await;
    let sink: Arc<dyn CommandSink> = Arc::new(session.compositor.handle().clone());
    let mut socket = session.viewer().await;
    let name = RecordingName::new("driven").unwrap();
    session
        .recorder
        .start(
            name.clone(),
            sink,
            Resolution::new(320, 200).unwrap(),
            Vec::new(),
            None,
        )
        .unwrap();

    say(&mut socket, json!({"t": "drive", "on": true})).await;
    say(
        &mut socket,
        json!({"t": "key", "code": "KeyA", "down": true}),
    )
    .await;
    say(
        &mut socket,
        json!({"t": "key", "code": "KeyA", "down": false}),
    )
    .await;
    until("Drive starts", || session.drive.is_driven()).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    session.recorder.stop().unwrap();

    let timeline = wayai_record::load(session.recorder.root(), &name).unwrap();
    let marks = timeline
        .events
        .iter()
        .filter(|e| matches!(e, TimelineEvent::PersonDrove { .. }))
        .count();
    assert_eq!(marks, 1, "once per recording, not per event");
}

/// Launches the test client as an app and waits until it is on screen.
fn launch_app(session: &Session) -> wayai_core::AppId {
    let handle = session.compositor.handle();
    let app = support::launch(handle, support::test_client_spec()).expect("the client launches");
    support::app_events_until(handle, app.id, |e| matches!(e, ClientEvent::KeyboardEnter));
    app.id
}

fn screen_size(session: &Session) -> Resolution {
    support::screenshot(session.compositor.handle()).resolution()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_applied_viewer_resizes_reach_the_recording() {
    let session = Session::start(true).await;
    let agent = session.agent().await;
    let mut viewer = session.viewer().await;
    call(&agent, "start_recording", json!({"name":"resizes"})).await;
    call(
        &agent,
        "launch",
        json!({"command":env!("CARGO_BIN_EXE_test-client")}),
    )
    .await;
    call(&agent, "wait_until_settled", json!({})).await;
    say(&mut viewer, json!({"t":"lock_size","locked":true})).await;
    say(&mut viewer, json!({"t":"resize","width":800,"height":600})).await;
    say(&mut viewer, json!({"t":"lock_size","locked":false})).await;
    say(&mut viewer, json!({"t":"resize","width":420,"height":840})).await;
    until("portrait applied", || screen_size(&session).height() == 840).await;
    call(&agent, "wait_until_settled", json!({})).await;
    call(&agent, "screenshot", json!({})).await;
    session.recorder.stop().unwrap();
    let timeline = wayai_record::load(
        session.recorder.root(),
        &RecordingName::new("resizes").unwrap(),
    )
    .unwrap();
    assert_eq!(
        timeline
            .events
            .iter()
            .filter(|e| matches!(e, TimelineEvent::ToolCall {tool,..} if tool=="set_resolution"))
            .count(),
        1
    );
    let replay = call(
        &agent,
        "replay",
        json!({"name":"resizes","kill_running":true}),
    )
    .await;
    assert_ne!(replay.is_error, Some(true), "{}", text_of(&replay));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resize_message_resizes_the_visible_app_and_the_agent_is_told_once() {
    let session = Session::start(true).await;
    let app = launch_app(&session);
    let agent = session.agent().await;
    let mut socket = session.viewer().await;
    let wanted = Resolution::new(640, 400).unwrap();

    // Odd sides are rounded down; Drive need not be on.
    say(
        &mut socket,
        json!({"t": "resize", "width": 641, "height": 401}),
    )
    .await;
    until("the screen is resized", || screen_size(&session) == wanted).await;

    let handle = session.compositor.handle();
    support::app_events_until(handle, app, |e| {
        matches!(
            e,
            ClientEvent::Drew {
                width: 640,
                height: 400
            }
        )
    });
    assert!(!session.drive.is_driven(), "resizing is not driving");
    let first = call(&agent, "list_apps", json!({})).await;
    let second = call(&agent, "list_apps", json!({})).await;
    let first = text_of(&first);
    assert!(first.contains("resized the screen to 640x400"), "{first}");
    assert!(!first.contains("drove"), "no drive notice: {first}");
    assert!(
        !text_of(&second).contains("resized"),
        "the notice comes once"
    );
    let clicked = call(&agent, "click", json!({"x": 630, "y": 390})).await;
    assert_ne!(clicked.is_error, Some(true), "{}", text_of(&clicked));

    // Asking for the size the app already has changes nothing and tells nobody.
    say(
        &mut socket,
        json!({"t": "resize", "width": 640, "height": 400}),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let third = call(&agent, "list_apps", json!({})).await;
    assert!(!text_of(&third).contains("resized"), "{}", text_of(&third));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_drive_disabled_a_resize_message_is_refused() {
    let session = Session::start(false).await;
    launch_app(&session);
    let agent = session.agent().await;
    let mut socket = session.viewer().await;

    say(
        &mut socket,
        json!({"t": "resize", "width": 640, "height": 400}),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    assert_eq!(screen_size(&session), Resolution::new(320, 200).unwrap());
    let listed = call(&agent, "list_apps", json!({})).await;
    assert!(
        !text_of(&listed).contains("resized"),
        "{}",
        text_of(&listed)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_agent_resizes_with_set_resolution() {
    let session = Session::start(true).await;
    let app = launch_app(&session);
    let agent = session.agent().await;

    let resized = call(&agent, "set_resolution", json!({"resolution": "640x400"})).await;
    let text = text_of(&resized);
    assert_ne!(resized.is_error, Some(true), "{text}");
    assert!(text.contains(r#""resolution": "640x400""#), "{text}");
    assert!(
        !text.contains("resized the screen"),
        "no notice for its own resize: {text}"
    );
    let shot = call(&agent, "screenshot", json!({})).await;
    assert!(
        text_of(&shot).contains("640x400 screenshot"),
        "{}",
        text_of(&shot)
    );

    let odd = call(
        &agent,
        "set_resolution",
        json!({"resolution": "641x400", "app": app.get()}),
    )
    .await;
    assert_eq!(odd.is_error, Some(true));
    assert!(text_of(&odd).contains("even sides"), "{}", text_of(&odd));
    let huge = call(&agent, "set_resolution", json!({"resolution": "8000x4000"})).await;
    assert_eq!(huge.is_error, Some(true));
    assert!(text_of(&huge).contains("3840x2160"), "{}", text_of(&huge));
    assert_eq!(screen_size(&session), Resolution::new(640, 400).unwrap());
}

/// A plain HTTP/1.1 GET; returns the whole response.
async fn reqwest_free_get(address: SocketAddr, path: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = TcpStream::connect(address)
        .await
        .expect("the viewer accepts connections");
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: {}\r\nConnection: close\r\n\r\n",
        support::bearer()
    );
    stream
        .write_all(request.as_bytes())
        .await
        .expect("the request is sent");
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .await
        .expect("the response is UTF-8");
    response
}
