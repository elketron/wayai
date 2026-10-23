//! The viewer page: one image, refreshed from the WebSocket stream.

pub const HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>wayai viewer</title>
<style>
  :root { color-scheme: dark; }
  html, body { margin: 0; height: 100%; background: #111; color: #bbb;
    font: 13px system-ui, sans-serif; }
  body { display: flex; flex-direction: column; }
  header { padding: 6px 12px; display: flex; gap: 12px; align-items: center; }
  #dot { width: 8px; height: 8px; border-radius: 50%; background: #a33; }
  #dot.live { background: #3a3; }
  main { flex: 1; min-height: 0; display: flex; align-items: center;
    justify-content: center; padding: 0 12px 12px; }
  img { max-width: 100%; max-height: 100%; image-rendering: auto;
    box-shadow: 0 0 0 1px #333; }
</style>
</head>
<body>
<header><span id="dot"></span><span id="status">connecting…</span></header>
<main><img id="screen" alt="wayai screen"></main>
<script>
const screen = document.getElementById("screen");
const statusText = document.getElementById("status");
const dot = document.getElementById("dot");
let url = null;

function connect() {
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  const socket = new WebSocket(`${scheme}://${location.host}/view/ws`);
  socket.binaryType = "blob";
  socket.onopen = () => { dot.className = "live"; statusText.textContent = "live"; };
  socket.onmessage = (event) => {
    const next = URL.createObjectURL(event.data);
    screen.onload = () => {
      statusText.textContent = `live · ${screen.naturalWidth}×${screen.naturalHeight}`;
    };
    screen.src = next;
    if (url) URL.revokeObjectURL(url);
    url = next;
  };
  socket.onclose = () => {
    dot.className = "";
    statusText.textContent = "disconnected, retrying…";
    setTimeout(connect, 1000);
  };
}
connect();
</script>
</body>
</html>
"#;
