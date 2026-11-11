//! End-to-end: who may talk to the listener. Requests need the token (or the session cookie
//! a browser gets for it) and must be same-origin, for MCP and the viewer alike.

mod support;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::http::{HeaderName, HeaderValue};
use futures_util::{SinkExt, StreamExt};
use rmcp::ServiceExt;
use rmcp::model::ClientConfig;
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::json;
use support::{ClientProcess, McpClient, ViewerSocket};
use test_client::event::ClientEvent;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error as SocketError, Message};
use tokio_util::sync::CancellationToken;
use wayai_access::Access;
use wayai_compositor::RunningCompositor;
use wayai_core::{AnnotationStore, CommandSink};

const FOREIGN_ORIGIN: &str = "http://127.0.0.1:1";
const TOKEN_FILE: &str = "/nonexistent/wayai-test-token";
const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#;
const BATCH: &str =
    r#"{"frame":0,"annotations":[{"kind":"box","x":20,"y":20,"width":60,"height":40}]}"#;

/// A compositor with MCP and the viewer served together behind `access`, as the binary does.
struct Session {
    compositor: RunningCompositor,
    address: SocketAddr,
    shutdown: CancellationToken,
}

impl Session {
    /// As wayai runs by default: the token is required.
    async fn with_token() -> Self {
        Self::start(support::access()).await
    }

    /// As wayai runs with `--no-auth`.
    async fn open() -> Self {
        Self::start(Access::open()).await
    }

    async fn start(access: Access) -> Self {
        let compositor = support::compositor(320, 200);
        let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
        let store = Arc::new(AnnotationStore::default());
        let shared = support::shared(Arc::clone(&sink), Arc::clone(&store));
        let recorder = shared.recorder.clone();
        let drive = Arc::clone(&shared.drive);
        let shutdown = CancellationToken::new();
        let routes = wayai_mcp::router(shared, true, &shutdown).merge(wayai_viewer::router(
            sink, store, recorder, drive, "eng", true,
        ));
        let app = access.protect(routes);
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
            shutdown,
        }
    }

    fn own_origin(&self) -> String {
        format!("http://{}", self.address)
    }

    async fn get(&self, path: &str, headers: &[(&str, &str)]) -> Reply {
        self.request("GET", path, headers, "").await
    }

    async fn post(&self, path: &str, headers: &[(&str, &str)], body: &str) -> Reply {
        self.request("POST", path, headers, body).await
    }

    /// A plain HTTP/1.1 request with exactly these headers besides `Host`.
    async fn request(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> Reply {
        let lines: Vec<String> = headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}\r\n"))
            .collect();
        let extra = lines.concat();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\n{extra}Content-Length: {}\r\n\
             Connection: close\r\n\r\n{body}",
            self.address,
            body.len()
        );
        let mut stream = TcpStream::connect(self.address)
            .await
            .expect("the listener accepts connections");
        stream
            .write_all(request.as_bytes())
            .await
            .expect("the request is sent");
        let mut response = String::new();
        stream
            .read_to_string(&mut response)
            .await
            .expect("the response is UTF-8");
        Reply::parse(&response)
    }

    /// Posts an MCP `initialize` with these headers besides the ones MCP needs.
    async fn initialize(&self, headers: &[(&str, &str)]) -> Reply {
        let mut all = vec![
            ("Content-Type", "application/json"),
            ("Accept", "application/json, text/event-stream"),
        ];
        all.extend_from_slice(headers);
        self.post("/mcp", &all, INITIALIZE).await
    }

    /// Tries the WebSocket handshake at `/view/ws` with exactly these extra headers.
    async fn socket(&self, headers: &[(&str, &str)]) -> Result<ViewerSocket, u16> {
        let mut request = format!("ws://{}/view/ws", self.address)
            .into_client_request()
            .expect("the address makes a valid URL");
        for (name, value) in headers {
            request.headers_mut().insert(
                HeaderName::from_bytes(name.as_bytes()).expect("a valid header name"),
                value.parse().expect("a valid header value"),
            );
        }
        match tokio_tungstenite::connect_async(request).await {
            Ok((socket, _)) => Ok(socket),
            Err(SocketError::Http(response)) => Err(response.status().as_u16()),
            Err(other) => panic!("the handshake failed without an HTTP answer: {other}"),
        }
    }

    /// An MCP client that sends these headers with every request.
    async fn agent(&self, headers: &[(&str, &str)]) -> Result<McpClient, String> {
        let mut custom = HashMap::new();
        let mut config =
            StreamableHttpClientTransportConfig::with_uri(format!("http://{}/mcp", self.address));
        for &(name, value) in headers {
            if name.eq_ignore_ascii_case("authorization") {
                let token = value.strip_prefix("Bearer ").expect("a bearer value");
                config = config.auth_header(token.to_owned());
                continue;
            }
            custom.insert(
                HeaderName::from_bytes(name.as_bytes()).expect("a valid header name"),
                HeaderValue::from_str(value).expect("a valid header value"),
            );
        }
        ClientConfig::default()
            .serve(StreamableHttpClientTransport::from_config(
                config.custom_headers(custom),
            ))
            .await
            .map_err(|err| format!("{err:?}"))
    }

    /// Opens `/view` with the token as a browser would and returns the `Cookie` header value
    /// it then sends.
    async fn sign_in(&self) -> String {
        let path = format!("/view?token={}", support::token().expose());
        let reply = self.get(&path, &[("Accept", "text/html")]).await;
        assert_eq!(reply.status, 303, "{reply:?}");
        reply.cookie_pair()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

/// An HTTP response: status, headers (names in lower case) and body.
#[derive(Debug, PartialEq, Eq)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    fn parse(response: &str) -> Self {
        let (head, body) = response
            .split_once("\r\n\r\n")
            .expect("the response has headers");
        let mut lines = head.lines();
        let status = lines
            .next()
            .and_then(|line| line.split(' ').nth(1))
            .and_then(|code| code.parse().ok())
            .expect("the response has a status");
        let headers = lines
            .filter_map(|line| line.split_once(": "))
            .map(|(name, value)| (name.to_ascii_lowercase(), value.to_owned()))
            .collect();
        Self {
            status,
            headers,
            body: body.to_owned(),
        }
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }

    /// `name=value` of the cookie this response sets.
    fn cookie_pair(&self) -> String {
        let set = self.header("set-cookie").expect("a cookie is set");
        set.split(';').next().unwrap_or_default().to_owned()
    }

    /// The response without the headers that differ from one request to the next.
    fn without_date(mut self) -> Self {
        self.headers.retain(|(name, _)| name != "date");
        self
    }
}

async fn first_frame(socket: &mut ViewerSocket) -> usize {
    loop {
        let message = tokio::time::timeout(support::TIMEOUT, socket.next())
            .await
            .expect("a frame arrives in time")
            .expect("the stream stays open")
            .expect("the stream has no errors");
        if let Message::Binary(frame) = message {
            return frame.len();
        }
    }
}

/// The token with its last character changed: as close as a wrong token gets.
fn nearly_the_token() -> String {
    let mut token = support::token().expose().to_owned();
    let last = if token.ends_with('0') { '1' } else { '0' };
    token.pop();
    token.push(last);
    token
}

#[tokio::test(flavor = "multi_thread")]
async fn without_credentials_everything_is_refused() {
    let session = Session::with_token().await;
    let token = support::token().expose();

    let mcp = session.initialize(&[]).await;
    let mcp_stream = session.get("/mcp", &[]).await;
    let page = session.get("/view", &[]).await;
    let bare = session.get("/view?bare=1", &[]).await;
    let socket = session.socket(&[]).await;
    let annotate = session
        .post(
            "/view/annotations",
            &[("Content-Type", "application/json")],
            BATCH,
        )
        .await;
    let statuses = session.get("/view/annotations", &[]).await;
    let recordings = session.get("/view/recordings", &[]).await;
    let unknown = session.get("/elsewhere", &[]).await;

    assert_eq!(socket.err(), Some(401), "the WebSocket handshake");
    for reply in [
        &mcp,
        &mcp_stream,
        &page,
        &bare,
        &annotate,
        &statuses,
        &recordings,
        &unknown,
    ] {
        assert_eq!(reply.status, 401, "{reply:?}");
        assert!(reply.body.contains(TOKEN_FILE), "names the file: {reply:?}");
        assert!(!reply.body.contains(token), "never the token: {reply:?}");
        assert_eq!(reply.header("set-cookie"), None, "{reply:?}");
    }
    assert!(mcp.body.contains("Authorization: Bearer"), "{mcp:?}");
    assert!(!mcp.body.contains("<html"), "MCP gets plain text: {mcp:?}");
    let agent = session.agent(&[]).await;
    assert!(agent.is_err(), "an MCP client without the token");
    assert!(
        support::list_apps(session.compositor.handle()).is_empty(),
        "nothing reached the compositor"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_browser_without_the_token_is_told_how_to_open_the_viewer() {
    let session = Session::with_token().await;

    let page = session.get("/view", &[("Accept", "text/html,*/*")]).await;
    let script = session.get("/view/annotations", &[("Accept", "*/*")]).await;

    assert_eq!(page.status, 401);
    assert!(
        page.header("content-type")
            .is_some_and(|kind| kind.starts_with("text/html")),
        "{page:?}"
    );
    assert!(page.body.contains("<html"), "{page:?}");
    assert!(page.body.contains("wayai --print-url"), "{page:?}");
    assert!(page.body.contains("?token="), "{page:?}");
    assert!(page.body.contains(TOKEN_FILE), "{page:?}");
    assert!(!page.body.contains(support::token().expose()), "{page:?}");
    assert!(!script.body.contains("<html"), "{script:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bearer_alone_is_enough_everywhere_and_sets_no_cookie() {
    let session = Session::with_token().await;
    let bearer = support::bearer();
    let auth = [("Authorization", bearer.as_str())];
    let json = [
        ("Authorization", bearer.as_str()),
        ("Content-Type", "application/json"),
    ];
    let with_token = format!("/view?bare=1&token={}", support::token().expose());

    let page = session.get("/view", &auth).await;
    let browser_like = session
        .get("/view", &[auth[0], ("Accept", "text/html")])
        .await;
    let bare = session.get("/view?bare=1&drive=0", &auth).await;
    let both = session.get(&with_token, &auth).await;
    let recordings = session.get("/view/recordings", &auth).await;
    let annotate = session.post("/view/annotations", &json, BATCH).await;
    let statuses = session.get("/view/annotations", &auth).await;
    let mut socket = session
        .socket(&auth)
        .await
        .expect("the bearer opens the socket");
    let agent = session.agent(&auth).await.expect("the bearer opens MCP");
    let tools = agent.list_all_tools().await.expect("tools are listed");

    for reply in [
        &page,
        &browser_like,
        &bare,
        &both,
        &recordings,
        &annotate,
        &statuses,
    ] {
        assert_eq!(reply.status, 200, "{reply:?}");
        assert_eq!(reply.header("set-cookie"), None, "no cookie: {reply:?}");
        assert_eq!(reply.header("location"), None, "no redirect: {reply:?}");
    }
    assert!(page.body.contains(r#"id="drive""#), "the viewer page");
    assert!(bare.body.contains("window.wayaiBare"), "the bare page");
    assert!(
        both.body.contains("window.wayaiBare"),
        "served, not redirected"
    );
    assert_eq!(annotate.body, r#"{"id":1}"#);
    assert!(statuses.body.contains(r#""id":1"#), "{statuses:?}");
    assert!(first_frame(&mut socket).await > 8, "frames arrive");
    assert!(tools.iter().any(|tool| tool.name == "launch"));
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_the_viewer_with_the_token_gives_a_cookie_that_authenticates_the_page() {
    let session = Session::with_token().await;
    let token = support::token().expose();
    let origin = session.own_origin();

    let opened = session
        .get(
            &format!("/view?bare=1&token={token}&drive=0"),
            &[("Accept", "text/html")],
        )
        .await;
    let recordings = session
        .get(&format!("/view/recordings?token={token}"), &[])
        .await;

    assert_eq!(opened.status, 303, "{opened:?}");
    assert_eq!(opened.header("location"), Some("view?bare=1&drive=0"));
    assert_eq!(recordings.status, 303, "{recordings:?}");
    assert_eq!(recordings.header("location"), Some("recordings"));
    let set = opened.header("set-cookie").expect("a cookie is set");
    let mut parts = set.split("; ");
    let pair = parts.next().unwrap_or_default();
    let (name, value) = pair.split_once('=').expect("the cookie is name=value");
    let mut attributes: Vec<&str> = parts.collect();
    attributes.sort_unstable();
    assert_eq!(name, "wayai_token");
    assert_eq!(attributes, ["HttpOnly", "Path=/view", "SameSite=Strict"]);
    assert!(value.len() >= 43, "the session value is long: {value}");
    assert!(
        value != token && !set.contains(token) && !opened.body.contains(token),
        "the cookie is not the token"
    );
    assert_eq!(
        recordings.cookie_pair(),
        pair,
        "one session value per process"
    );

    let cookie = [("Cookie", pair)];
    let same_origin = [("Cookie", pair), ("Origin", origin.as_str())];
    let posting = [
        ("Cookie", pair),
        ("Origin", origin.as_str()),
        ("Content-Type", "application/json"),
    ];
    let page = session.get("/view?bare=1&drive=0", &cookie).await;
    let player = session.get("/view/recordings", &cookie).await;
    let annotate = session.post("/view/annotations", &posting, BATCH).await;
    let statuses = session.get("/view/annotations", &same_origin).await;
    let mut socket = session
        .socket(&same_origin)
        .await
        .expect("the cookie opens the socket");

    assert_eq!(page.status, 200, "{page:?}");
    assert!(page.body.contains("window.wayaiBare"), "the page asked for");
    assert_eq!(page.header("set-cookie"), None);
    assert_eq!(player.status, 200, "{player:?}");
    assert_eq!(
        (annotate.status, annotate.body.as_str()),
        (200, r#"{"id":1}"#)
    );
    assert_eq!(statuses.status, 200, "{statuses:?}");
    assert!(first_frame(&mut socket).await > 8, "frames arrive");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_cookie_and_the_token_do_not_stand_in_for_each_other() {
    let session = Session::with_token().await;
    let pair = session.sign_in().await;
    let value = pair.split_once('=').expect("name=value").1;
    let as_bearer = format!("Bearer {value}");
    let token_cookie = format!("wayai_token={}", support::token().expose());

    let cookie_as_bearer = session.get("/view", &[("Authorization", &as_bearer)]).await;
    let cookie_as_url_token = session.get(&format!("/view?token={value}"), &[]).await;
    let token_as_cookie = session.get("/view", &[("Cookie", &token_cookie)]).await;
    let cookie_on_mcp = session.initialize(&[("Cookie", &pair)]).await;

    assert_eq!(cookie_as_bearer.status, 401);
    assert_eq!(cookie_as_url_token.status, 401);
    assert_eq!(token_as_cookie.status, 401);
    assert_eq!(
        cookie_on_mcp.status, 401,
        "the cookie is the viewer's alone"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_token_is_refused_the_same_way_however_close_it_is() {
    let session = Session::with_token().await;
    let near = nearly_the_token();
    let far = "0".repeat(64);
    let pair = session.sign_in().await;
    let mut wrong_cookie = pair.clone();
    wrong_cookie.pop();
    wrong_cookie.push('!');

    let nothing = session.get("/view", &[]).await.without_date();
    for wrong in [&near, &far, &String::new(), &"short".to_owned()] {
        let bearer = format!("Bearer {wrong}");
        let by_bearer = session.get("/view", &[("Authorization", &bearer)]).await;
        let by_url = session.get(&format!("/view?token={wrong}"), &[]).await;
        let with_cookie = session
            .get(&format!("/view?token={wrong}"), &[("Cookie", &pair)])
            .await;
        let socket = session.socket(&[("Authorization", &bearer)]).await;
        let mcp = session.initialize(&[("Authorization", &bearer)]).await;

        assert_eq!(by_bearer.without_date(), nothing, "bearer {wrong:?}");
        assert_eq!(by_url.without_date(), nothing, "url token {wrong:?}");
        assert_eq!(with_cookie.status, 401, "a wrong url token, cookie or not");
        assert_eq!(socket.err(), Some(401), "socket {wrong:?}");
        assert_eq!(mcp.status, 401, "mcp {wrong:?}");
    }
    let by_cookie = session.get("/view", &[("Cookie", &wrong_cookie)]).await;
    let socket = session.socket(&[("Cookie", &wrong_cookie)]).await;
    assert_eq!(by_cookie.without_date(), nothing);
    assert_eq!(socket.err(), Some(401));
    let near_bearer = format!("Bearer {near}");
    let agent = session.agent(&[("Authorization", &near_bearer)]).await;
    assert!(agent.is_err(), "an MCP client with a wrong token");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_foreign_origin_is_refused_even_with_valid_credentials() {
    let session = Session::with_token().await;
    let bearer = support::bearer();
    let pair = session.sign_in().await;
    let own = session.own_origin();
    let json = ("Content-Type", "application/json");
    let token_url = format!("/view?token={}", support::token().expose());

    for credential in [
        ("Authorization", bearer.as_str()),
        ("Cookie", pair.as_str()),
    ] {
        for foreign in [
            FOREIGN_ORIGIN,
            "null",
            "http://evil.example",
            "https://127.0.0.1",
        ] {
            let origin = ("Origin", foreign);
            let page = session.get("/view", &[credential, origin]).await;
            let annotate = session
                .post("/view/annotations", &[credential, origin, json], BATCH)
                .await;
            let socket = session.socket(&[credential, origin]).await;
            let mcp = session.initialize(&[credential, origin]).await;

            assert_eq!(page.status, 403, "{foreign}: {page:?}");
            assert_eq!(annotate.status, 403, "{foreign}: {annotate:?}");
            assert_eq!(socket.err(), Some(403), "{foreign}: the handshake");
            assert_eq!(mcp.status, 403, "{foreign}: {mcp:?}");
        }
        let origin = ("Origin", own.as_str());
        let page = session.get("/view", &[credential, origin]).await;
        let annotate = session
            .post("/view/annotations", &[credential, origin, json], BATCH)
            .await;
        let socket = session.socket(&[credential, origin]).await;
        let mcp = session.initialize(&[credential, origin]).await;
        let without = session.get("/view", &[credential]).await;

        assert_eq!(page.status, 200, "the matching origin: {page:?}");
        assert_eq!(annotate.status, 200, "the matching origin: {annotate:?}");
        assert!(socket.is_ok(), "the matching origin opens the socket");
        // MCP takes only the bearer; the cookie is the viewer's.
        let mcp_expected = if credential.0 == "Cookie" { 401 } else { 200 };
        assert_eq!(mcp.status, mcp_expected, "the matching origin: {mcp:?}");
        assert_eq!(without.status, 200, "no origin at all: {without:?}");
    }
    let signing_in = session.get(&token_url, &[("Origin", FOREIGN_ORIGIN)]).await;
    assert_eq!(signing_in.status, 403, "{signing_in:?}");
    assert_eq!(signing_in.header("set-cookie"), None, "no cookie for it");
    let annotations = session
        .get("/view/annotations", &[("Authorization", &bearer)])
        .await;
    assert_eq!(
        annotations.body.matches(r#""id":"#).count(),
        2,
        "only the two same-origin batches were stored: {annotations:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_clients_pass_with_a_matching_origin_or_none_and_not_with_a_foreign_one() {
    let session = Session::with_token().await;
    let bearer = support::bearer();
    let own = session.own_origin();
    let auth = ("Authorization", bearer.as_str());

    let plain = session.agent(&[auth]).await;
    let same = session.agent(&[auth, ("Origin", &own)]).await;
    let foreign = session.agent(&[auth, ("Origin", FOREIGN_ORIGIN)]).await;

    let plain = plain.expect("no Origin passes");
    let same = same.expect("the matching Origin passes");
    assert!(plain.list_all_tools().await.is_ok());
    assert!(same.list_all_tools().await.is_ok());
    assert!(foreign.is_err(), "a foreign Origin is refused");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_auth_no_credentials_are_needed_but_foreign_origins_are_still_refused() {
    let session = Session::open().await;
    let own = session.own_origin();
    let json = ("Content-Type", "application/json");
    let foreign = ("Origin", FOREIGN_ORIGIN);
    let same = ("Origin", own.as_str());

    let page = session.get("/view", &[]).await;
    let with_token_parameter = session.get("/view?bare=1&token=anything", &[]).await;
    let annotate = session
        .post("/view/annotations", &[json, same], BATCH)
        .await;
    let mut socket = session.socket(&[same]).await.expect("the socket opens");
    let agent = session.agent(&[]).await.expect("MCP needs no token");
    assert_eq!(page.status, 200, "{page:?}");
    assert_eq!(with_token_parameter.status, 200, "no redirect, no cookie");
    assert_eq!(with_token_parameter.header("set-cookie"), None);
    assert_eq!(annotate.status, 200, "{annotate:?}");
    assert!(first_frame(&mut socket).await > 8);
    assert!(agent.list_all_tools().await.is_ok());

    let foreign_page = session.get("/view", &[foreign]).await;
    let foreign_annotate = session
        .post("/view/annotations", &[json, foreign], BATCH)
        .await;
    let foreign_socket = session.socket(&[foreign]).await;
    let null_socket = session.socket(&[("Origin", "null")]).await;
    let foreign_mcp = session.initialize(&[foreign]).await;
    let foreign_agent = session.agent(&[foreign]).await;
    assert_eq!(foreign_page.status, 403, "{foreign_page:?}");
    assert_eq!(foreign_annotate.status, 403, "{foreign_annotate:?}");
    assert_eq!(foreign_socket.err(), Some(403));
    assert_eq!(null_socket.err(), Some(403));
    assert_eq!(foreign_mcp.status, 403, "{foreign_mcp:?}");
    assert!(foreign_agent.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn drive_from_a_signed_in_same_origin_socket_reaches_the_app() {
    let session = Session::with_token().await;
    let client = ClientProcess::launch(session.compositor.socket_name());
    client.wait_until_ready();
    let pair = session.sign_in().await;
    let own = session.own_origin();
    let mut socket = session
        .socket(&[("Cookie", &pair), ("Origin", &own)])
        .await
        .expect("the page's own socket opens");

    for message in [
        json!({"t": "drive", "on": true}),
        json!({"t": "move", "x": 100, "y": 50}),
        json!({"t": "button", "button": "left", "down": true}),
        json!({"t": "button", "button": "left", "down": false}),
        json!({"t": "key", "code": "KeyA", "down": true}),
        json!({"t": "key", "code": "KeyA", "down": false}),
    ] {
        socket
            .send(Message::text(message.to_string()))
            .await
            .expect("the socket takes the message");
    }

    let events = client.events_until(|e| matches!(e, ClientEvent::Key { pressed: false, .. }));
    assert!(
        events.contains(&ClientEvent::Button {
            code: 0x110,
            pressed: true,
            x: 100.0,
            y: 50.0
        }),
        "the person's click arrives where it was made: {events:#?}"
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            ClientEvent::Key {
                raw_code: 30,
                pressed: true,
                ..
            }
        )),
        "the person's key arrives: {events:#?}"
    );
}
