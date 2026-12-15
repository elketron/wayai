//! End-to-end: the browser viewer streams the screen a person watches.

mod support;

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use test_client::pattern;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message;
use wayai_core::CommandSink;

/// Serves the viewer for `sink` on a free loopback port; returns its address.
async fn serve_viewer(sink: Arc<dyn CommandSink>) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port is free");
    let address = listener
        .local_addr()
        .expect("a bound listener has an address");
    let store = Arc::new(wayai_core::AnnotationStore::default());
    let recorder = wayai_record::Recorder::new(std::env::temp_dir().join("wayai-test-unused"));
    let app = wayai_viewer::router(
        sink,
        store,
        recorder,
        Arc::new(wayai_core::DriveControl::new(true)),
        "eng",
        true,
    );
    let app = support::access().protect(app);
    tokio::spawn(async move { axum::serve(listener, app).await });
    address
}

/// Decodes a streamed frame into (width, height, RGB bytes).
fn decode(jpeg: &[u8]) -> (u16, u16, Vec<u8>) {
    let mut decoder = jpeg_decoder::Decoder::new(jpeg);
    let pixels = decoder.decode().expect("frames are valid JPEG");
    let info = decoder.info().expect("decoded JPEG has info");
    (info.width, info.height, pixels)
}

async fn next_frame<S>(socket: &mut S) -> Vec<u8>
where
    S: StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    loop {
        let message = tokio::time::timeout(support::TIMEOUT, socket.next())
            .await
            .expect("a frame arrives in time")
            .expect("the stream stays open")
            .expect("the stream has no errors");
        if let Message::Binary(frame) = message {
            // The first 8 bytes are the frame's sequence number.
            return frame[8..].to_vec();
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn streams_the_screen_and_new_frames_when_it_changes() {
    let compositor = support::compositor(320, 200);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let address = serve_viewer(sink).await;

    let page = reqwest_page(address).await;
    assert!(
        page.contains("${base}/ws"),
        "the page connects to the stream"
    );

    let mut socket = support::viewer_socket(address).await;
    let (width, height, pixels) = decode(&next_frame(&mut socket).await);
    assert_eq!((width, height), (320, 200));
    assert!(
        pixels.iter().all(|&value| value < 8),
        "an empty screen is black"
    );

    let handle = compositor.handle().clone();
    tokio::task::spawn_blocking(move || {
        support::launch(&handle, support::test_client_spec()).unwrap();
    })
    .await
    .unwrap();
    let mut top_left = [0; 3];
    for _ in 0..50 {
        let (_, _, pixels) = decode(&next_frame(&mut socket).await);
        top_left.copy_from_slice(&pixels[..3]);
        if top_left[0] > 200 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // JPEG is lossy, so compare loosely: the pattern's red top-left stays clearly red.
    assert_eq!(pattern::TOP_LEFT, [255, 0, 0, 255]);
    assert!(
        top_left[0] > 200 && top_left[1] < 60 && top_left[2] < 60,
        "{top_left:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_non_loopback_hosts_when_listening_locally() {
    let compositor = support::compositor(64, 48);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let address = serve_viewer(sink).await;

    let mut request = support::viewer_socket_request(address);
    request
        .headers_mut()
        .insert("host", "rebinding.example:7878".parse().unwrap());
    let refused = tokio_tungstenite::connect_async(request).await;

    // 403 from the host guard: the request did present the token.
    let Err(tokio_tungstenite::tungstenite::Error::Http(response)) = refused else {
        panic!("a foreign Host must be refused");
    };
    assert_eq!(response.status(), 403);
}

/// Fetches `/view` with a plain HTTP/1.1 request.
async fn reqwest_page(address: std::net::SocketAddr) -> String {
    let response = get(address, "/view").await;
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    response
}

/// A plain HTTP/1.1 GET; returns the whole response.
async fn get(address: std::net::SocketAddr, path: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(address)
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

#[tokio::test(flavor = "multi_thread")]
async fn text_boxes_are_read_from_a_streamed_frame() {
    let compositor = support::compositor(320, 200);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let address = serve_viewer(sink).await;
    let handle = compositor.handle().clone();
    tokio::task::spawn_blocking(move || {
        support::launch(&handle, support::test_client_spec()).unwrap();
    })
    .await
    .unwrap();
    let mut socket = support::viewer_socket(address).await;
    let seq = loop {
        let message = socket.next().await.unwrap().unwrap();
        if let Message::Binary(frame) = message {
            break u64::from_be_bytes(frame[..8].try_into().unwrap());
        }
    };

    let response = get(address, &format!("/view/text/{seq}")).await;
    let gone = get(address, "/view/text/999999").await;

    assert!(gone.starts_with("HTTP/1.1 404"), "{gone}");
    if response.starts_with("HTTP/1.1 503") {
        return; // No tesseract or English data on this machine.
    }
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    let body: serde_json::Value =
        serde_json::from_str(response.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(
        (body["seq"].as_u64(), &body["width"]),
        (Some(seq), &serde_json::json!(320))
    );
    assert!(body["labels"].is_array(), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bare_page_is_served_on_request_and_the_normal_page_is_not_changed() {
    let compositor = support::compositor(64, 48);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let address = serve_viewer(sink).await;

    let normal = get(address, "/view").await;
    let bare = get(address, "/view?bare=1").await;
    let other = get(address, "/view?bare=0").await;

    assert!(bare.starts_with("HTTP/1.1 200"), "{bare}");
    for control in [
        r#"id="drive""#,
        r#"id="send""#,
        r#"id="notes""#,
        "<canvas",
        "<button",
    ] {
        assert!(normal.contains(control), "the normal page has {control}");
        assert!(!bare.contains(control), "the bare page has {control}");
    }
    assert!(bare.contains(r#"id="screen""#) && bare.contains("${base}/ws"));
    assert!(
        bare.contains("window.wayaiBare")
            && bare.contains("wayai-frame")
            && bare.contains("fill-height"),
        "the bare page offers its host the frame size and the fit"
    );
    assert!(
        !bare.contains(".send("),
        "the bare page sends nothing, gestures included"
    );
    assert_eq!(normal, other, "only bare=1 selects the bare page");
}

#[tokio::test(flavor = "multi_thread")]
async fn drive_0_serves_the_page_without_drive_and_nothing_else_changes() {
    let compositor = support::compositor(64, 48);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let address = serve_viewer(sink).await;

    let normal = get(address, "/view").await;
    let hidden = get(address, "/view?drive=0").await;
    let hidden_with_others = get(address, "/view?x=1&drive=0").await;
    let drive_on = get(address, "/view?drive=1").await;
    let bare = get(address, "/view?bare=1&drive=0").await;

    assert!(hidden.starts_with("HTTP/1.1 200"), "{hidden}");
    for control in [r#"id="drive""#, r#"id="driveBanner""#] {
        assert!(normal.contains(control), "the normal page has {control}");
        assert!(!hidden.contains(control), "drive=0 still has {control}");
    }
    for kept in [
        r#"id="send""#,
        r#"id="textToggle""#,
        r#"id="notes""#,
        "<canvas",
    ] {
        assert!(hidden.contains(kept), "drive=0 keeps {kept}");
    }
    assert_eq!(hidden, hidden_with_others);
    assert_eq!(normal, drive_on, "only drive=0 hides Drive");
    assert!(bare.contains("window.wayaiBare"), "bare still wins");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_viewer_page_names_a_url_from_the_site_root() {
    let compositor = support::compositor(64, 48);
    let sink: Arc<dyn CommandSink> = Arc::new(compositor.handle().clone());
    let address = serve_viewer(sink).await;

    for path in [
        "/view",
        "/view?bare=1",
        "/view/recordings",
        "/view/recordings/demo",
    ] {
        let page = get(address, path).await;
        let body = page.split("\r\n\r\n").nth(1).unwrap_or_default();
        assert!(body.contains("<html"), "{path}: {page}");
        for root_absolute in ["\"/", "'/", "`/", "location.host"] {
            assert!(
                !body.contains(root_absolute),
                "{path} contains {root_absolute:?}"
            );
        }
    }
}
