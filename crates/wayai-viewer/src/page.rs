//! The viewer page: the live screen, plus a canvas for annotating it. Drawing freezes the
//! picture on the frame being annotated until the batch is sent or cleared. The laser
//! pointer is only for people watching; it is never sent. A side panel lists sent batches
//! with the agent's replies and whether it has read and resolved them.
//!
//! The Drive button hands the person the controls: while it is on, the pointer, wheel and
//! keys over the screen are sent to the app over the WebSocket (messages in
//! `drive_message`), annotating is off, and touch stays view-only. Servers with Drive
//! disabled get the page without the button.
//!
//! Next to Drive, **Fit** and **Auto-fit** ask the server to give the visible app the size
//! of the space the screen has in this page (`{"t":"resize",...}`, see `drive_message`):
//! the stage's CSS size times `devicePixelRatio`, rounded down to even sides and kept within
//! 320x200..=3840x2160, so the app renders sharp at 1:1. Fit does it once; Auto-fit (on by
//! default, the choice kept in `sessionStorage`) does it when the page connects and again
//! about 300 ms after the stage's size last changed, and only when the size differs from the
//! screen's. They sit inside the `drive` markers, because resizing needs the same right as
//! driving: pages without Drive (`--no-drive`, `drive=0`) and the bare page have neither.
//! The screen image itself is scaled to fill the stage at its aspect ratio, up as well as
//! down, so a viewer that cannot resize still uses its space.
//!
//! `/view?drive=0` is a display option of the same kind as `bare=1`: the normal page without the
//! Drive button and its banner ([`wants_drive_hidden`]). It is for a host that knows the person
//! may not drive (composer's proxy asks for it for paired devices). It controls nothing: whether
//! driving is possible stays with `--no-drive` on this server, and with whatever sits in front of
//! the WebSocket (composer's proxy drops a device's messages).
//!
//! Every URL the page uses is built from its own location (`base` in the script): the page
//! served at `<prefix>/view` talks to `<prefix>/view/ws`, `<prefix>/view/annotations` and
//! `<prefix>/view/text/<seq>`, so it works behind any path prefix without the server knowing
//! it. (`/view/` with a trailing slash is not a route; the script strips one anyway.)
//!
//! `/view?bare=1` is a display mode: [`bare`] is a page with only the screen. Its script has
//! no code that sends anything. It is a convenience for embedding the picture, not an access
//! control. An embedding host reads the frame size from `window.wayaiBare.frame` (and the
//! `wayai-frame` event) and picks the fit with `window.wayaiBare.setFit("contain" |
//! "fill-height")`; the page zooms and pans by touch, pointer and wheel on its own. The contract
//! is written out at the top of the bare page's script.

/// Multi-session viewer HTML, with the session switcher enabled.
#[must_use]
pub fn sessions_html(drive: bool) -> String {
    html(drive).replace("/*MULTI_SESSION*/false", "true")
}

/// The page. With `drive` false the Drive button is left out.
pub fn html(drive: bool) -> String {
    if drive {
        TEMPLATE.to_owned()
    } else {
        without_drive(TEMPLATE)
    }
}

/// Whether a request's query string asks for the page without Drive (`drive=0`). A display
/// option only; see the module docs.
pub fn wants_drive_hidden(query: Option<&str>) -> bool {
    query.is_some_and(|query| query.split('&').any(|pair| pair == "drive=0"))
}

/// The bare page: only the live screen, filling the window.
pub fn bare() -> &'static str {
    BARE
}

/// Whether a request's query string asks for the bare page (`bare=1`).
pub fn wants_bare(query: Option<&str>) -> bool {
    query.is_some_and(|query| query.split('&').any(|pair| pair == "bare=1"))
}

/// `template` without what sits between the `drive` markers.
fn without_drive(template: &str) -> String {
    let mut page = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("<!--drive-->") {
        page.push_str(&rest[..start]);
        rest = match rest[start..].find("<!--/drive-->") {
            Some(end) => &rest[start + end + "<!--/drive-->".len()..],
            None => "",
        };
    }
    page.push_str(rest);
    page
}

const TEMPLATE: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>wayai viewer</title>
<style>
  :root { color-scheme: dark; --ink: #e62828; --bar: #1b1b1b; --line: #333; }
  html, body { margin: 0; height: 100%; background: #111; color: #bbb;
    font: 13px system-ui, sans-serif; }
  body { display: flex; flex-direction: column; }
  header { padding: 6px 12px; display: flex; gap: 8px; align-items: center;
    flex-wrap: wrap; background: var(--bar); border-bottom: 1px solid var(--line); }
  #dot { width: 8px; height: 8px; border-radius: 50%; background: #a33; }
  #dot.live { background: #3a3; }
  #status { min-width: 12em; }
  .tools { display: flex; gap: 4px; flex-wrap: wrap; }
  button { background: #262626; color: #ddd; border: 1px solid var(--line);
    border-radius: 6px; padding: 5px 9px; font: inherit; cursor: pointer; }
  select { background: #262626; color: #ddd; border: 1px solid var(--line);
    border-radius: 6px; padding: 4px 8px; font: inherit; max-width: 340px; }
  a.nav { color: #9ab; text-decoration: none; margin-left: auto; padding: 4px 8px; }
  a.nav:hover { color: #ddd; text-decoration: underline; }
  #closeSession:hover:not(:disabled) { background: #4a2020; border-color: var(--ink); }
  #empty { text-align: center; max-width: 440px; padding: 24px; border: 1px solid var(--line);
    border-radius: 10px; background: #181818; color: #aaa; }
  #empty h2 { margin: 0 0 8px; font-size: 16px; color: #ddd; }
  #empty code { background: #242424; padding: 2px 5px; border-radius: 4px; color: #ddd; }
  #stage[hidden], #empty[hidden], #sessionBar[hidden] { display: none; }
  button[aria-pressed="true"] { background: #4a2020; border-color: var(--ink); }
  button:disabled { opacity: .4; cursor: default; }
  #send { background: #1f3d24; border-color: #3a6; }
  main { flex: 1; min-height: 0; display: flex; padding: 12px; gap: 12px; }
  #viewport { flex: 1; min-width: 0; min-height: 0; display: flex; align-items: center;
    justify-content: center; overflow: hidden; }
  #notes { align-self: stretch; width: 280px; flex: none; overflow-y: auto;
    border-left: 1px solid var(--line); padding-left: 12px; }
  #notes[hidden] { display: none; }
  #notes h2 { font-size: 12px; text-transform: uppercase; letter-spacing: .06em;
    color: #888; margin: 0 0 8px; }
  .batch { border: 1px solid var(--line); border-radius: 8px; padding: 8px;
    margin-bottom: 8px; background: #181818; }
  .batch.resolved { opacity: .6; }
  .batch .meta { display: flex; justify-content: space-between; gap: 6px; color: #999; }
  .chip { font-size: 11px; border-radius: 999px; padding: 1px 7px; background: #2a2a2a; }
  .chip.read { background: #24324a; color: #cfe0ff; }
  .chip.resolved { background: #1f3d24; color: #c8f0cf; }
  .comment { color: #ddd; margin: 6px 0 0; }
  .reply { margin: 6px 0 0; padding: 6px 8px; border-radius: 6px; background: #22303a;
    color: #e6f0f6; }
  .reply::before { content: "Agent: "; color: #8fb7cf; }
  @media (max-width: 800px) {
    main { flex-direction: column; }
    #notes { flex: none; max-height: 40%; }
    #notes { width: auto; border-left: 0; padding-left: 0; }
  }
  #stage { position: relative; flex: none; outline: 1px solid var(--line); outline-offset: -1px; }
  #screen { display: block; width: 100%; height: 100%; }
  #overlay { position: absolute; inset: 0; width: 100%; height: 100%;
    touch-action: none; cursor: crosshair; }
  #boxNote { position: absolute; box-sizing: border-box; width: min(270px, 100%);
    padding: 6px 9px; font: inherit; background: #17191c; color: white;
    border: 1px solid #e62828; border-radius: 5px; }
  #textboxes { position: absolute; inset: 0; pointer-events: none; }
  #textboxes[hidden] { display: none; }
  .tb { position: absolute; outline: 1px solid rgba(0, 200, 255, 0.85);
    background: rgba(0, 200, 255, 0.07); border-radius: 1px; }
  button.switch[aria-pressed="true"] { background: #183844; border-color: #2aa6c9; }
  button#drive[aria-pressed="true"] { background: #5a3a0a; border-color: #e0a030; color: #fff; }
  #driveBanner { flex-basis: 100%; padding: 4px 8px; border-radius: 6px; color: #fff;
    background: #5a3a0a; border: 1px solid #e0a030; }
  #driveBanner[hidden] { display: none; }
  body.driving #stage { outline: 2px solid #e0a030; outline-offset: -2px; }
</style>
</head>
<body>
<header>
  <span id="dot"></span><span id="status">connecting…</span>
  <div id="sessionBar" class="tools" hidden>
    <select id="sessionSelect" aria-label="Active session"></select>
    <button id="closeSession" disabled title="Close this session and stop its apps">Close</button>
  </div>
  <div class="tools" role="toolbar" aria-label="Annotation tools">
    <button data-tool="pen" aria-pressed="true">Pen</button>
    <button data-tool="arrow" aria-pressed="false">Arrow</button>
    <button data-tool="box" aria-pressed="false" title="Drag a box, then type an optional comment">Box</button>
    <button data-tool="highlight" aria-pressed="false">Highlight</button>
    <button data-tool="comment" aria-pressed="false" title="Pin a comment or edit a box's comment">Comment</button>
    <button data-tool="laser" aria-pressed="false">Laser</button>
  </div>
  <div class="tools">
    <button id="undo" disabled>Undo</button>
    <button id="clear" disabled>Clear</button>
    <button id="send" disabled>Send to agent</button>
  </div>
<!--drive-->
  <div class="tools">
    <button id="drive" class="switch" aria-pressed="false"
      title="Take the controls: your mouse and keyboard go to the app, and the agent's input is paused">Drive</button>
  </div>
  <div class="tools" role="group" aria-label="Screen size">
    <button id="fit"
      title="Resize the app's screen to the space it has here, at this display's pixel density">Fit</button>
    <button id="autoFit" class="switch" aria-pressed="true"
      title="Keep the app's screen fitted to the space it has here when that space changes">Auto-fit</button>
  </div>
<!--/drive-->
  <div class="tools">
    <button id="textToggle" class="switch" aria-pressed="true"
      title="Outline the text OCR reads on screen (only in this page)">Text boxes</button>
  </div>
  <a class="nav" id="recordings">Recordings</a>
<!--drive-->
  <div id="driveBanner" role="status" hidden></div>
<!--/drive-->
</header>
<main>
<div id="empty" hidden>
  <h2>No active sessions</h2>
  <p>Connect an MCP client to <code>/mcp</code> (or <code>/mcp?session=NAME</code>) to start a Wayland compositor.</p>
</div>
<div id="viewport"><div id="stage">
  <img id="screen" alt="wayai screen">
  <div id="textboxes" aria-hidden="true"></div>
  <canvas id="overlay"></canvas>
  <input id="boxNote" hidden aria-label="Box comment" placeholder="Optional comment · Enter to save">
</div></div>
<aside id="notes" hidden aria-live="polite"><h2>Sent to the agent</h2><div id="batches"></div></aside>
</main>
<script>
const MULTI = /*MULTI_SESSION*/false;
const stage = document.getElementById("stage");
const emptyState = document.getElementById("empty");
const sessionBar = document.getElementById("sessionBar");
const sessionSelect = document.getElementById("sessionSelect");
const closeSessionButton = document.getElementById("closeSession");
const screen = document.getElementById("screen");
const overlay = document.getElementById("overlay");
const ctx = overlay.getContext("2d");
const statusText = document.getElementById("status");
const dot = document.getElementById("dot");
const undoButton = document.getElementById("undo");
const clearButton = document.getElementById("clear");
const sendButton = document.getElementById("send");

let activeSession = null;
let pendingSession = null; // session requested in /view/sessions/{id} URL
let reconnectTimer = null;
let tool = "pen";
let marks = [];          // finished annotations, in output pixels
let draft = null;        // the annotation being drawn
let laser = [];          // recent laser points {x, y, t}; never sent
let shownSeq = 0;        // frame on screen
let frozenSeq = null;    // frame being annotated, while marks exist
let latest = null;       // newest frame received while frozen
let objectUrl = null;
let socket = null;       // the stream; also carries Drive input
/** This page's own path without a trailing slash; every request is made below it. */
const base = location.pathname.replace(/\/+$/, "").replace(/\/sessions\/[^/]+$/, "");

document.getElementById("recordings").href = `${base}/recordings`;
function sessionPrefix() {
  if (!MULTI) return base;
  return `${base}/sessions/${encodeURIComponent(activeSession)}`;
}

// --- stream ---------------------------------------------------------------
function show(seq, blob) {
  const next = URL.createObjectURL(blob);
  screen.onload = () => { sizeOverlay(); layoutStage(); updateStatus(); fitOnFirstFrame(); };
  screen.src = next;
  if (objectUrl) URL.revokeObjectURL(objectUrl);
  objectUrl = next;
  shownSeq = seq;
  requestText(seq);
}

// --- text boxes (OCR of the shown frame; only in this page) ----------------
const textLayer = document.getElementById("textboxes");
const textToggle = document.getElementById("textToggle");
/** Fewest milliseconds between OCR requests. */
const TEXT_INTERVAL = 1000;
let showText = true;
try { showText = localStorage.getItem("wayai.textBoxes") !== "off"; } catch {}
let textWanted = null, textBusy = false, textLast = 0, textTimer = null, textNote = null;

function setTextToggle(on) {
  showText = on;
  textToggle.setAttribute("aria-pressed", String(on));
  textLayer.hidden = !on;
  try { localStorage.setItem("wayai.textBoxes", on ? "on" : "off"); } catch {}
  if (on) requestText(frozenSeq ?? shownSeq); else textLayer.replaceChildren();
}

/** Asks for the text boxes of frame `seq`, at most once a second, one request at a time. */
function requestText(seq) {
  if (!showText || !seq) return;
  textWanted = seq;
  if (textBusy || textTimer) return;
  const wait = textLast + TEXT_INTERVAL - performance.now();
  if (wait > 0) {
    textTimer = setTimeout(() => { textTimer = null; requestText(textWanted); }, wait);
    return;
  }
  fetchText(seq);
}

async function fetchText(seq) {
  if (MULTI && !activeSession) return;
  textBusy = true;
  textLast = performance.now();
  const targetSession = activeSession;
  try {
    const response = await fetch(`${sessionPrefix()}/text/${seq}`);
    if (targetSession !== activeSession) { textBusy = false; return; }
    if (response.ok) drawText(await response.json());
    else if (response.status === 503 && !textNote) {
      textNote = await response.text();
      updateStatus(`text boxes: ${textNote}`);
    }
  } catch {
    // Offline; the stream's reconnect logic reports that.
  }
  textBusy = false;
  if (textWanted !== seq) requestText(textWanted);
}

/** Outlines each recognized label, if it belongs to the frame on screen. */
function drawText(result) {
  if (!showText || result.seq !== (frozenSeq ?? shownSeq)) return;
  textLayer.replaceChildren(...result.labels.map((label) => {
    const box = document.createElement("div");
    box.className = "tb";
    box.style.left = `${(label.x / result.width) * 100}%`;
    box.style.top = `${(label.y / result.height) * 100}%`;
    box.style.width = `${(label.width / result.width) * 100}%`;
    box.style.height = `${(label.height / result.height) * 100}%`;
    return box;
  }));
}

textToggle.addEventListener("click", () => setTextToggle(!showText));
setTextToggle(showText);

async function onFrame(data) {
  const buffer = await data.arrayBuffer();
  const seq = Number(new DataView(buffer).getBigUint64(0));
  const blob = new Blob([buffer.slice(8)], { type: "image/jpeg" });
  if (frozenSeq !== null) { latest = { seq, blob }; updateStatus(); return; }
  show(seq, blob);
}

function closeSocket() {
  if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
  if (socket) {
    socket.onopen = socket.onmessage = socket.onclose = null;
    socket.close();
    socket = null;
  }
}

function connect() {
  closeSocket();
  if (MULTI && !activeSession) return;
  const path = MULTI ? `${sessionPrefix()}/ws` : `${base}/ws`;
  const url = new URL(`${path}${location.search}`, location.href);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  const ws = new WebSocket(url);
  socket = ws;
  ws.binaryType = "blob";
  ws.onopen = () => { if (socket === ws) { dot.className = "live"; firstFrame = true; updateStatus(); } };
  ws.onmessage = (event) => { if (socket === ws) onFrame(event.data); };
  ws.onclose = () => {
    if (socket !== ws) return;
    socket = null;
    dot.className = "";
    endDrive();
    statusText.textContent = "disconnected, retrying…";
    reconnectTimer = setTimeout(connect, 1000);
  };
}

function updateStatus(note) {
  const size = screen.naturalWidth ? `${screen.naturalWidth}×${screen.naturalHeight}` : "";
  const frozen = frozenSeq !== null ? " · paused while annotating" : "";
  const driven = driving ? " · you are driving" : "";
  statusText.textContent = note ?? `live · ${size}${frozen}${driven}`;
}

// --- drawing --------------------------------------------------------------
function sizeOverlay() {
  overlay.width = screen.naturalWidth;
  overlay.height = screen.naturalHeight;
  redraw();
}

/** Pointer position in output pixels, clamped to the frame. */
function at(event) {
  const rect = overlay.getBoundingClientRect();
  const x = (event.clientX - rect.left) * overlay.width / rect.width;
  const y = (event.clientY - rect.top) * overlay.height / rect.height;
  const clamp = (v, max) => Math.max(0, Math.min(max - 1, Math.round(v)));
  return [clamp(x, overlay.width), clamp(y, overlay.height)];
}

function rect(a, b) {
  const x = Math.min(a[0], b[0]), y = Math.min(a[1], b[1]);
  return { x, y, width: Math.abs(a[0] - b[0]) + 1, height: Math.abs(a[1] - b[1]) + 1 };
}

function freeze() {
  if (frozenSeq === null) { frozenSeq = shownSeq; updateStatus(); }
}

function unfreeze() {
  frozenSeq = null;
  if (latest) { show(latest.seq, latest.blob); latest = null; }
  updateStatus();
  scheduleFit();
}

const boxNote = document.getElementById("boxNote");
function editBox(box) {
  boxNote.hidden = false;
  boxNote.value = box.text ?? "";
  const left = box.x * stage.clientWidth / overlay.width;
  const bottom = (box.y + box.height) * stage.clientHeight / overlay.height;
  boxNote.style.left = `${Math.max(0, Math.min(left, stage.clientWidth - boxNote.offsetWidth))}px`;
  boxNote.style.top = `${Math.max(0, Math.min(bottom + 4, stage.clientHeight - boxNote.offsetHeight))}px`;
  boxNote.onblur = () => {
    box.text = boxNote.value.trim() || undefined;
    boxNote.hidden = true;
    boxNote.onblur = null;
    redraw();
  };
  boxNote.onkeydown = event => {
    if (event.isComposing) return;
    if (event.key === "Escape") boxNote.value = box.text ?? "";
    if (event.key === "Enter" || event.key === "Escape") boxNote.blur();
  };
  boxNote.focus({ preventScroll: true });
}

overlay.addEventListener("pointerdown", (event) => {
  if (driving || !screen.naturalWidth) return;
  boxNote.blur();
  overlay.setPointerCapture(event.pointerId);
  const p = at(event);
  if (tool === "laser") { laser.push({ x: p[0], y: p[1], t: performance.now() }); return; }
  freeze();
  if (tool === "comment") {
    const box = marks.findLast(m => m.kind === "box" && p[0] >= m.x && p[0] < m.x + m.width &&
      p[1] >= m.y && p[1] < m.y + m.height);
    if (box) { event.preventDefault(); editBox(box); return; }
    const text = prompt("Comment for the agent");
    if (text) { marks.push({ kind: "comment", x: p[0], y: p[1], text }); }
    if (!marks.length) unfreeze();
    changed();
    return;
  }
  draft = tool === "pen" ? { kind: "pen", points: [p] } : { kind: tool, start: p, end: p };
  redraw();
});

overlay.addEventListener("pointermove", (event) => {
  if (driving) return;
  const p = at(event);
  if (tool === "laser" && event.buttons) {
    laser.push({ x: p[0], y: p[1], t: performance.now() });
    return;
  }
  if (!draft) return;
  if (draft.kind === "pen") draft.points.push(p); else draft.end = p;
  redraw();
});

overlay.addEventListener("pointerup", (event) => {
  if (driving || !draft) return;
  if (draft.kind !== "pen") draft.end = at(event);
  const mark = finish(draft);
  marks.push(mark);
  draft = null;
  changed();
  if (mark.kind === "box") editBox(mark);
});

overlay.addEventListener("pointercancel", () => {
  if (!draft) return;
  draft = null;
  if (!marks.length) unfreeze();
  changed();
});

function finish(d) {
  if (d.kind === "pen") return { kind: "pen", points: d.points };
  if (d.kind === "arrow") return { kind: "arrow", from: d.start, to: d.end };
  return { kind: d.kind, ...rect(d.start, d.end) };
}

function changed() {
  undoButton.disabled = clearButton.disabled = sendButton.disabled = !marks.length;
  sendButton.textContent = marks.length ? `Send to agent (${marks.length})` : "Send to agent";
  if (driveButton) driveButton.disabled = marks.length > 0;
  redraw();
}

function redraw() {
  ctx.clearRect(0, 0, overlay.width, overlay.height);
  const all = draft ? [...marks, finish(draft)] : marks;
  all.forEach((mark, i) => drawMark(mark, i));
  drawLaser();
}

function drawMark(mark, index) {
  ctx.lineWidth = 3; ctx.strokeStyle = "#e62828"; ctx.fillStyle = "#e62828";
  ctx.lineCap = ctx.lineJoin = "round";
  if (mark.kind === "pen") {
    ctx.beginPath();
    mark.points.forEach(([x, y], i) => i ? ctx.lineTo(x, y) : ctx.moveTo(x, y));
    ctx.stroke();
  } else if (mark.kind === "arrow") {
    const [x1, y1] = mark.from, [x2, y2] = mark.to;
    const angle = Math.atan2(y1 - y2, x1 - x2);
    ctx.beginPath(); ctx.moveTo(x1, y1); ctx.lineTo(x2, y2);
    for (const side of [-0.44, 0.44]) {
      ctx.moveTo(x2, y2);
      ctx.lineTo(x2 + 14 * Math.cos(angle + side), y2 + 14 * Math.sin(angle + side));
    }
    ctx.stroke();
  } else if (mark.kind === "box") {
    ctx.strokeRect(mark.x + 0.5, mark.y + 0.5, mark.width - 1, mark.height - 1);
    if (!mark.text) return;
    ctx.font = "bold 13px system-ui, sans-serif";
    const width = Math.min(overlay.width, ctx.measureText(mark.text).width + 10);
    const x = Math.min(mark.x, overlay.width - width);
    const y = mark.y >= 22 ? mark.y - 22 : Math.min(mark.y + mark.height + 2, overlay.height - 20);
    ctx.fillStyle = "rgba(20, 20, 20, 0.85)";
    ctx.fillRect(x, y, width, 20);
    ctx.fillStyle = "#fff";
    ctx.fillText(mark.text, x + 5, y + 15);
  } else if (mark.kind === "highlight") {
    ctx.fillStyle = "rgba(255, 220, 0, 0.35)";
    ctx.fillRect(mark.x, mark.y, mark.width, mark.height);
  } else if (mark.kind === "comment") {
    ctx.beginPath(); ctx.arc(mark.x, mark.y, 9, 0, Math.PI * 2); ctx.stroke();
    ctx.font = "bold 13px system-ui, sans-serif";
    const label = `${index + 1}. ${mark.text}`;
    const width = ctx.measureText(label).width + 10;
    ctx.fillStyle = "rgba(20, 20, 20, 0.85)";
    ctx.fillRect(mark.x + 14, mark.y - 10, width, 20);
    ctx.fillStyle = "#fff";
    ctx.fillText(label, mark.x + 19, mark.y + 5);
  }
}

function drawLaser() {
  const now = performance.now();
  laser = laser.filter((p) => now - p.t < 700);
  for (const p of laser) {
    const fade = 1 - (now - p.t) / 700;
    ctx.fillStyle = `rgba(255, 40, 40, ${fade})`;
    ctx.beginPath(); ctx.arc(p.x, p.y, 6 * fade + 2, 0, Math.PI * 2); ctx.fill();
  }
  if (laser.length) requestAnimationFrame(redraw);
}

// --- toolbar --------------------------------------------------------------
document.querySelectorAll("[data-tool]").forEach((button) => {
  button.addEventListener("click", () => {
    tool = button.dataset.tool;
    document.querySelectorAll("[data-tool]").forEach((b) =>
      b.setAttribute("aria-pressed", String(b === button)));
  });
});

undoButton.addEventListener("click", () => {
  marks.pop();
  if (!marks.length) unfreeze();
  changed();
});

clearButton.addEventListener("click", () => { marks = []; unfreeze(); changed(); });

sendButton.addEventListener("click", async () => {
  if (MULTI && !activeSession) return;
  boxNote.blur();
  sendButton.disabled = true;
  const body = JSON.stringify({ frame: frozenSeq ?? shownSeq, annotations: marks });
  try {
    const response = await fetch(`${sessionPrefix()}/annotations`, {
      method: "POST", headers: { "content-type": "application/json" }, body,
    });
    if (!response.ok) throw new Error(await response.text());
    const { id } = await response.json();
    marks = []; unfreeze(); changed();
    refreshNotes();
    updateStatus(`sent batch #${id} to the agent`);
    setTimeout(() => updateStatus(), 2500);
  } catch (error) {
    sendButton.disabled = false;
    updateStatus(`send failed: ${error.message}`);
  }
});

// --- sent batches and the agent's replies ------------------------------------
const notes = document.getElementById("notes");
const batchList = document.getElementById("batches");
let repliesSeen = null;  // reply count per batch id, to announce new ones

function element(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function ago(seconds) {
  if (seconds < 60) return `${seconds}s ago`;
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m ago`;
  return `${Math.floor(seconds / 3600)}h ago`;
}

function renderBatch(batch) {
  const card = element("div", batch.resolved ? "batch resolved" : "batch");
  const meta = element("div", "meta");
  const marks = batch.marks === 1 ? "1 mark" : `${batch.marks} marks`;
  meta.append(element("span", "", `#${batch.id} · ${marks} · ${ago(batch.seconds_ago)}`));
  const state = batch.resolved ? "resolved" : batch.read ? "read" : "sent";
  meta.append(element("span", `chip ${state}`, state));
  card.append(meta);
  for (const text of batch.comments) card.append(element("p", "comment", `“${text}”`));
  for (const reply of batch.replies) card.append(element("p", "reply", reply.text));
  return card;
}

function announceReplies(batches) {
  const counts = new Map(batches.map((b) => [b.id, b.replies.length]));
  if (repliesSeen) {
    const fresh = batches.find((b) => b.replies.length > (repliesSeen.get(b.id) ?? 0));
    if (fresh) {
      updateStatus(`agent replied to #${fresh.id}`);
      setTimeout(() => updateStatus(), 4000);
    }
  }
  repliesSeen = counts;
}

async function refreshNotes() {
  if (MULTI && !activeSession) return;
  const targetSession = activeSession;
  try {
    const response = await fetch(`${sessionPrefix()}/annotations`);
    if (!response.ok || targetSession !== activeSession) return;
    const batches = await response.json();
    announceReplies(batches);
    notes.hidden = batches.length === 0;
    batchList.replaceChildren(...batches.slice().reverse().map(renderBatch));
  } catch {
    // Offline; the stream's reconnect logic reports that.
  }
}


// --- drive: the person's mouse and keyboard go to the app -------------------
// Off by default. While on, annotating is off and the agent's input is refused by the
// server. Touch is not sent. Messages are described in the viewer's drive_message module.
const driveButton = document.getElementById("drive");
const driveBanner = document.getElementById("driveBanner");
const BUTTONS = { 0: "left", 1: "middle", 2: "right" };
/** Wheel units per step: pixels in a notch, lines in a notch, pages. */
const WHEEL_UNIT = { 0: 100, 1: 3, 2: 1 };
let driving = false;
const heldKeys = new Set();
const heldButtons = new Set();
const wheelRest = { x: 0, y: 0 };

function sendDrive(message) {
  if (!socket || socket.readyState !== WebSocket.OPEN) return false;
  socket.send(JSON.stringify(message));
  return true;
}

function showDrive() {
  document.body.classList.toggle("driving", driving);
  if (driveButton) {
    driveButton.setAttribute("aria-pressed", String(driving));
    driveButton.textContent = driving ? "Stop driving" : "Drive";
    driveButton.disabled = !driving && marks.length > 0;
  }
  document.querySelectorAll("[data-tool]").forEach((b) => { b.disabled = driving; });
  overlay.style.cursor = driving ? "default" : "crosshair";
  if (driveBanner) {
    driveBanner.hidden = !driving;
    driveBanner.textContent = driving
      ? "You have the controls: your mouse and keyboard go to the app and the agent is paused. " +
        "Click “Stop driving” to give them back. Touch stays view-only, and the browser keeps " +
        "shortcuts such as Ctrl+W."
      : "";
  }
  if (driving) { undoButton.disabled = clearButton.disabled = sendButton.disabled = true; }
  else changed();
  updateStatus();
}

function setDrive(on) {
  if (!driveButton || on === driving) return;
  if (on && (draft || marks.length || !sendDrive({ t: "drive", on: true }))) return;
  if (!on) { releaseAll(); sendDrive({ t: "drive", on: false }); }
  driving = on;
  showDrive();
}

/** Drive ended without asking the server: the connection is gone. */
function endDrive() {
  if (!driving) return;
  heldKeys.clear(); heldButtons.clear();
  driving = false;
  showDrive();
}

// The server coalesces bursts. Don't wait another display frame before sending.
function sendMove(event) {
  const [x, y] = at(event);
  sendDrive({ t: "move", x, y });
}

/** Releases every key and button held, e.g. when the page loses focus. */
function releaseAll() {
  for (const code of heldKeys) sendDrive({ t: "key", code, down: false });
  for (const button of heldButtons) sendDrive({ t: "button", button, down: false });
  heldKeys.clear(); heldButtons.clear();
  sendDrive({ t: "release" });
}

function driveButtonEvent(event, down) {
  const button = BUTTONS[event.button];
  if (!button) return;
  sendMove(event);
  if (down) heldButtons.add(button); else heldButtons.delete(button);
  sendDrive({ t: "button", button, down });
}

overlay.addEventListener("pointermove", (event) => {
  if (!driving || event.pointerType === "touch") return;
  sendMove(event);
});

overlay.addEventListener("pointerdown", (event) => {
  if (!driving || event.pointerType === "touch" || !screen.naturalWidth) return;
  event.preventDefault();
  overlay.setPointerCapture(event.pointerId);
  driveButtonEvent(event, true);
});

overlay.addEventListener("pointerup", (event) => {
  if (!driving || event.pointerType === "touch") return;
  driveButtonEvent(event, false);
});

overlay.addEventListener("pointercancel", () => { if (driving) releaseAll(); });
overlay.addEventListener("contextmenu", (event) => { if (driving) event.preventDefault(); });

overlay.addEventListener("wheel", (event) => {
  if (!driving) return;
  event.preventDefault();
  const unit = WHEEL_UNIT[event.deltaMode] ?? 100;
  wheelRest.x += event.deltaX / unit;
  wheelRest.y += event.deltaY / unit;
  const dx = Math.trunc(wheelRest.x), dy = Math.trunc(wheelRest.y);
  if (!dx && !dy) return;
  wheelRest.x -= dx; wheelRest.y -= dy;
  sendDrive({ t: "wheel", dx, dy });
}, { passive: false });

function driveKey(event, down) {
  if (!driving) return;
  event.preventDefault();
  event.stopPropagation();
  if (down && event.repeat) return;  // the app repeats a held key itself
  if (down) heldKeys.add(event.code); else heldKeys.delete(event.code);
  sendDrive({ t: "key", code: event.code, down });
}

window.addEventListener("keydown", (event) => driveKey(event, true), true);
window.addEventListener("keyup", (event) => driveKey(event, false), true);
window.addEventListener("blur", () => { if (driving) releaseAll(); });
document.addEventListener("visibilitychange", () => {
  if (driving && document.hidden) releaseAll();
});

if (driveButton) {
  driveButton.addEventListener("click", () => { setDrive(!driving); driveButton.blur(); });
}

// --- the stage: the screen image scaled to the space it has ---------------------
// The image keeps its aspect ratio and fills the stage area, up as well as down. Within 2%
// of its native size (what Fit asks for) it is shown at exactly 1:1 device pixels.
const viewport = document.getElementById("viewport");

/** The space the screen image has, in CSS pixels: the stage area, not the window. */
function room() {
  return { width: viewport.clientWidth, height: viewport.clientHeight };
}

function layoutStage() {
  const width = screen.naturalWidth, height = screen.naturalHeight;
  if (!width || !height) return;
  const space = room();
  const native = 1 / (window.devicePixelRatio || 1);
  let scale = Math.min(space.width / width, space.height / height);
  if (scale >= native && scale < native * 1.02) scale = native;
  stage.style.width = `${Math.max(1, Math.floor(width * scale))}px`;
  stage.style.height = `${Math.max(1, Math.floor(height * scale))}px`;
}

// --- Fit and Auto-fit: the app renders at the size of the stage ------------------
// Only on pages with Drive (the buttons are left out otherwise): resizing needs the same
// right as driving. Messages are described in the viewer's drive_message module.
const fitButton = document.getElementById("fit");
const autoFitButton = document.getElementById("autoFit");
/** Bounds the server accepts for a running app's screen; even sides. */
const FIT_MIN = { width: 320, height: 200 }, FIT_MAX = { width: 3840, height: 2160 };
/** How long the stage must keep its size before Auto-fit asks for it. */
const FIT_DELAY = 300;
let autoFit = Boolean(autoFitButton);
let fitTimer = null;
let firstFrame = false;  // set when the socket opens: fit once the first frame shows

/** One side in device pixels: rounded down to even, kept within the bounds. */
function fitSide(cssPixels, min, max) {
  const device = Math.floor(cssPixels * (window.devicePixelRatio || 1));
  return Math.min(max, Math.max(min, device - (device % 2)));
}

/** The screen size that fills the stage at this display's pixel density. */
function fitSize() {
  const space = room();
  return {
    width: fitSide(space.width, FIT_MIN.width, FIT_MAX.width),
    height: fitSide(space.height, FIT_MIN.height, FIT_MAX.height),
  };
}

function fit() {
  const size = fitSize();
  sendDrive({ t: "resize", width: size.width, height: size.height });
}

/** Auto-fit: asks for the stage's size if the screen has another one. */
function autoFitNow() {
  if (!autoFit || frozenSeq !== null || !screen.naturalWidth) return;
  const size = fitSize();
  if (size.width === screen.naturalWidth && size.height === screen.naturalHeight) return;
  fit();
}

function scheduleFit(delay = FIT_DELAY) {
  if (!autoFit) return;
  clearTimeout(fitTimer);
  fitTimer = setTimeout(() => { fitTimer = null; autoFitNow(); }, delay);
}

function fitOnFirstFrame() {
  if (!firstFrame) return;
  firstFrame = false;
  scheduleFit(0);
}

function setAutoFit(on) {
  autoFit = on;
  autoFitButton.setAttribute("aria-pressed", String(on));
  try { sessionStorage.setItem("wayai.autoFit", on ? "on" : "off"); } catch {}
  if (on) scheduleFit(0); else clearTimeout(fitTimer);
}

if (autoFitButton) {
  try { autoFit = sessionStorage.getItem("wayai.autoFit") !== "off"; } catch {}
  autoFitButton.setAttribute("aria-pressed", String(autoFit));
  autoFitButton.addEventListener("click", () => { setAutoFit(!autoFit); autoFitButton.blur(); });
  fitButton.addEventListener("click", () => { fit(); fitButton.blur(); });
}

new ResizeObserver(() => { layoutStage(); scheduleFit(); }).observe(viewport);
window.addEventListener("resize", () => { layoutStage(); redraw(); });
// --- multi-session switcher -------------------------------------------------
function formatSession(s) {
  const parts = [s.named ? `${s.id} (named)` : s.id];
  if (s.client) parts.push(s.client);
  if (s.visible_app) parts.push(s.visible_app);
  if (s.unread_annotations > 0) parts.push(`${s.unread_annotations} unread`);
  if (s.clients === 0) parts.push("detached");
  return parts.join(" · ");
}

function selectSession(id) {
  if (id === activeSession && (id === null ? !emptyState.hidden : socket)) return;
  endDrive();
  closeSocket();
  boxNote.blur();
  marks = []; draft = null; laser = [];
  shownSeq = 0; frozenSeq = null; latest = null;
  repliesSeen = null; textWanted = null; textNote = null;
  textLayer.replaceChildren();
  ctx.clearRect(0, 0, overlay.width, overlay.height);
  changed();
  activeSession = id;
  if (!id) {
    dot.className = "";
    stage.hidden = true;
    notes.hidden = true;
    emptyState.hidden = false;
    closeSessionButton.disabled = true;
    statusText.textContent = "waiting for an agent…";
    if (!pendingSession && location.pathname !== base) history.replaceState(null, "", base + location.search);
    return;
  }
  emptyState.hidden = true;
  stage.hidden = false;
  closeSessionButton.disabled = false;
  if (objectUrl) { URL.revokeObjectURL(objectUrl); objectUrl = null; }
  screen.removeAttribute("src");
  const targetPath = `${base}/sessions/${encodeURIComponent(id)}`;
  if (location.pathname !== targetPath) history.replaceState(null, "", targetPath + location.search);
  connect();
  refreshNotes();
}

async function refreshSessions() {
  try {
    const response = await fetch(`${base}/sessions`);
    if (!response.ok) return;
    const sessions = await response.json();
    sessionSelect.replaceChildren(...sessions.map((s) => {
      const opt = document.createElement("option");
      opt.value = s.id;
      opt.textContent = formatSession(s);
      return opt;
    }));
    sessionSelect.disabled = sessions.length === 0;
    if (sessions.length === 0) {
      selectSession(null);
      return;
    }
    const ids = new Set(sessions.map((s) => s.id));
    let next = activeSession;
    if (pendingSession && !ids.has(pendingSession)) {
      sessionSelect.selectedIndex = -1;
      selectSession(null);
      statusText.textContent = `waiting for ${pendingSession}…`;
      return;
    }
    if (pendingSession) {
      next = pendingSession;
      pendingSession = null;
    } else if (!next || !ids.has(next)) {
      next = sessions[0].id;
    }
    sessionSelect.value = next;
    selectSession(next);
  } catch {
    // Offline; retry on next poll.
  }
}

window.addEventListener("resize", redraw);
if (MULTI) {
  sessionBar.hidden = false;
  const match = location.pathname.match(/\/view\/sessions\/([^/]+)$/);
  if (match) pendingSession = decodeURIComponent(match[1]);
  sessionSelect.addEventListener("change", () => {
    pendingSession = null;
    selectSession(sessionSelect.value || null);
  });
  closeSessionButton.addEventListener("click", async () => {
    if (!activeSession) return;
    closeSessionButton.disabled = true;
    try {
      await fetch(`${base}/sessions/${encodeURIComponent(activeSession)}`, { method: "DELETE" });
    } catch {}
    await refreshSessions();
  });
  selectSession(null);
  refreshSessions();
  setInterval(refreshSessions, 2000);
  setInterval(refreshNotes, 2000);
} else {
  connect();
  refreshNotes();
  setInterval(refreshNotes, 2000);
}
</script>
</body>
</html>
"##;

const BARE: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>wayai screen</title>
<style>
  :root { color-scheme: dark; }
  html, body { margin: 0; width: 100%; height: 100%; overflow: hidden; background: #111;
    color: #bbb; font: 13px system-ui, sans-serif; }
  body { touch-action: none; cursor: grab; user-select: none; -webkit-user-select: none; }
  #screen { position: absolute; left: 0; top: 0; max-width: none; transform-origin: 0 0;
    -webkit-user-drag: none; }
  #screen[hidden], #lost[hidden] { display: none; }
  #lost { position: fixed; left: 50%; top: 8px; transform: translateX(-50%);
    padding: 3px 10px; border-radius: 999px; background: rgba(27, 27, 27, 0.9); }
</style>
</head>
<body>
<img id="screen" alt="wayai screen" draggable="false" hidden>
<div id="lost" role="status" hidden>disconnected, retrying…</div>
<script>
// The bare page: only the live screen. It receives frames and nothing else: this page sends no
// message and makes no other request. Everything below the frame stream is local to the page.
//
// Contract for a host that embeds this page (an app's webview, an iframe):
//
//   Frame size. `window.wayaiBare.frame` is `{ width, height }`, the pixel size of the frame
//   being shown, or null until the first frame. When it changes (the first frame, or the
//   application's screen changing resolution) the page dispatches a `wayai-frame` event on
//   `window` with that object as `event.detail`. A host reads the global once its page has
//   loaded and listens for the event after that.
//
//   Fit. `window.wayaiBare.setFit(mode)` chooses how the frame fills the window at 1x:
//     "contain"      the whole frame is visible, with bands where its shape differs from the
//                    window's (the default);
//     "fill-height"  the frame is scaled to the window's height, so it is wider than the window
//                    when its shape is wider, and is panned sideways.
//   Choosing a fit (also the one already chosen) resets zoom and pan. Anything else is ignored.
//
//   Gestures, in every fit: pinch zooms around the pinch centre from the fit (1x) up to twice
//   the frame's native size; one finger pans; a double tap toggles between the fit and the
//   native size centred on the tap. Panning never shows empty space beyond a frame edge that is
//   larger than the window. A mouse wheel zooms around the pointer and a mouse drag pans.
//   Zoom and pan are local to the page and are not kept across reloads.

// --- view math begin: pure functions, no DOM, checked in a headless browser ---
const MAX_NATIVE_ZOOM = 2;
const FITS = ["contain", "fill-height"];

// The scale (page px per frame px) at which the fit shows the frame at 1x zoom.
function fitScale(fit, frame, view) {
  const byHeight = view.height / frame.height;
  return fit === "fill-height" ? byHeight : Math.min(byHeight, view.width / frame.width);
}

// The most the zoom may be: the frame's native size times two, and never below 1x.
function maxZoom(scale) {
  return Math.max(1, MAX_NATIVE_ZOOM / scale);
}

// One axis of the offset: centred when the content fits in the room, else kept inside it.
function clampAxis(offset, content, room) {
  if (content <= room) return (room - content) / 2;
  return Math.min(0, Math.max(room - content, offset));
}

// A view is `{ zoom, x, y }`: the zoom over the fit, and the frame's top-left corner in the window.
function clampView(v, scale, frame, view) {
  const s = scale * v.zoom;
  return { zoom: v.zoom, x: clampAxis(v.x, frame.width * s, view.width), y: clampAxis(v.y, frame.height * s, view.height) };
}

// The fit at 1x, centred.
function fitView(scale, frame, view) {
  const x = (view.width - frame.width * scale) / 2;
  const y = (view.height - frame.height * scale) / 2;
  return clampView({ zoom: 1, x, y }, scale, frame, view);
}

// Zoom to `zoom` keeping the frame point under (cx, cy) where it is.
function zoomAbout(v, zoom, cx, cy, scale, frame, view) {
  const next = Math.min(maxZoom(scale), Math.max(1, zoom));
  const k = next / v.zoom;
  return clampView({ zoom: next, x: cx - (cx - v.x) * k, y: cy - (cy - v.y) * k }, scale, frame, view);
}

function panBy(v, dx, dy, scale, frame, view) {
  return clampView({ zoom: v.zoom, x: v.x + dx, y: v.y + dy }, scale, frame, view);
}

// A double tap: from a zoomed view back to the fit; from the fit to the native size (1:1)
// with the tapped frame point in the middle of the window (as far as the edges allow).
function toggleNative(v, cx, cy, scale, frame, view) {
  if (v.zoom > 1.001) return fitView(scale, frame, view);
  const zoom = Math.min(maxZoom(scale), Math.max(1, 1 / scale));
  if (zoom <= 1) return v;
  const s = scale * zoom;
  const fx = (cx - v.x) / (scale * v.zoom);
  const fy = (cy - v.y) / (scale * v.zoom);
  return clampView({ zoom, x: view.width / 2 - fx * s, y: view.height / 2 - fy * s }, scale, frame, view);
}
// --- view math end ---

const screen = document.getElementById("screen");
const lost = document.getElementById("lost");
const base = location.pathname.replace(/\/+$/, "");
const root = document.documentElement;
let objectUrl = null;
let fit = "contain";
let frame = null;
let current = null;
const host = { frame: null, setFit };
window.wayaiBare = host;

function windowSize() {
  return { width: root.clientWidth, height: root.clientHeight };
}

function scaleNow() {
  return fitScale(fit, frame, windowSize());
}

function draw() {
  if (!frame || !current) return;
  const s = scaleNow() * current.zoom;
  screen.style.width = `${frame.width}px`;
  screen.style.height = `${frame.height}px`;
  screen.style.transform = `translate(${current.x}px, ${current.y}px) scale(${s})`;
}

function resetView() {
  if (!frame) return;
  current = fitView(scaleNow(), frame, windowSize());
  draw();
}

function setFit(mode) {
  if (!FITS.includes(mode)) return;
  fit = mode;
  resetView();
}

function frameSized() {
  const width = screen.naturalWidth;
  const height = screen.naturalHeight;
  if (!width || !height) return;
  if (frame && frame.width === width && frame.height === height) return;
  frame = { width, height };
  host.frame = frame;
  resetView();
  window.dispatchEvent(new CustomEvent("wayai-frame", { detail: frame }));
}

function change(update) {
  if (!frame || !current) return;
  current = update(current, scaleNow(), frame, windowSize());
  draw();
}

// Pointers: one pans, two pinch, a quick second tap near the first toggles the native size.
const pointers = new Map();
let tap = null;
let lastTap = null;

function centreOf() {
  const [a, b] = [...pointers.values()];
  return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, gap: Math.hypot(a.x - b.x, a.y - b.y) };
}

function onDown(event) {
  document.body.setPointerCapture(event.pointerId);
  pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
  tap = pointers.size === 1 ? { x: event.clientX, y: event.clientY, at: event.timeStamp } : null;
}

function onMove(event) {
  const was = pointers.get(event.pointerId);
  if (!was) return;
  const before = pointers.size === 2 ? centreOf() : null;
  pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
  if (tap && Math.hypot(event.clientX - tap.x, event.clientY - tap.y) > 10) tap = null;
  if (!before) {
    change((v, s, f, w) => panBy(v, event.clientX - was.x, event.clientY - was.y, s, f, w));
    return;
  }
  const after = centreOf();
  change((v, s, f, w) => {
    const zoomed = zoomAbout(v, v.zoom * (after.gap / before.gap), before.x, before.y, s, f, w);
    return panBy(zoomed, after.x - before.x, after.y - before.y, s, f, w);
  });
}

function onUp(event) {
  if (!pointers.delete(event.pointerId)) return;
  const quick = tap && event.timeStamp - tap.at < 300;
  tap = null;
  if (!quick || event.type === "pointercancel") return;
  const near = lastTap && event.timeStamp - lastTap.at < 350 && Math.hypot(event.clientX - lastTap.x, event.clientY - lastTap.y) < 40;
  lastTap = near ? null : { x: event.clientX, y: event.clientY, at: event.timeStamp };
  if (near) change((v, s, f, w) => toggleNative(v, event.clientX, event.clientY, s, f, w));
}

function onWheel(event) {
  event.preventDefault();
  const lines = event.deltaMode === 1 ? 16 : 1;
  const factor = Math.exp(-event.deltaY * lines * 0.002);
  change((v, s, f, w) => zoomAbout(v, v.zoom * factor, event.clientX, event.clientY, s, f, w));
}

const surface = document.body;
surface.addEventListener("pointerdown", onDown);
surface.addEventListener("pointermove", onMove);
surface.addEventListener("pointerup", onUp);
surface.addEventListener("pointercancel", onUp);
surface.addEventListener("wheel", onWheel, { passive: false });
screen.addEventListener("dragstart", (event) => event.preventDefault());
screen.addEventListener("load", frameSized);
window.addEventListener("resize", resetView);

function connect() {
  const url = new URL(`${base}/ws${location.search}`, location.href);
  url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
  const stream = new WebSocket(url);
  stream.binaryType = "blob";
  stream.onopen = () => { lost.hidden = true; };
  stream.onmessage = async (event) => {
    const buffer = await event.data.arrayBuffer();
    const next = URL.createObjectURL(new Blob([buffer.slice(8)], { type: "image/jpeg" }));
    screen.src = next;
    screen.hidden = false;
    if (objectUrl) URL.revokeObjectURL(objectUrl);
    objectUrl = next;
  };
  stream.onclose = () => {
    lost.hidden = false;
    setTimeout(connect, 1000);
  };
}

connect();
</script>
</body>
</html>
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_drive_button_is_only_on_pages_with_drive() {
        assert!(html(true).contains(r#"id="drive""#));
        let off = html(false);
        assert!(!off.contains(r#"id="drive""#));
        assert!(!off.contains(r#"id="driveBanner""#));
        assert!(html(true).contains(r#"id="driveBanner""#));
        assert!(off.contains(r#"id="textToggle""#), "the rest stays");
        assert!(off.contains("${base}/ws"));
    }

    #[test]
    fn the_fit_controls_are_only_on_pages_with_drive() {
        let on = html(true);
        assert!(on.contains(r#"id="fit""#) && on.contains(r#"id="autoFit""#));
        assert!(on.contains(r#"t: "resize""#));
        let off = html(false);
        assert!(!off.contains(r#"id="fit""#) && !off.contains(r#"id="autoFit""#));
        assert!(
            !bare().contains(r#"t: "resize""#),
            "the bare page sends nothing"
        );
        assert!(!bare().contains("autoFit"));
    }

    /// Strings that make a URL root-absolute in an attribute or a script.
    const ROOT_ABSOLUTE: [&str; 8] = [
        "\"/",
        "'/",
        "`/",
        "location.host",
        "(\"/",
        "=/",
        "=\"//",
        "://",
    ];

    #[test]
    fn no_url_starts_at_the_site_root() {
        for page in [html(true), html(false), bare().to_owned()] {
            for pattern in ROOT_ABSOLUTE {
                assert!(!page.contains(pattern), "page contains {pattern:?}");
            }
        }
    }

    #[test]
    fn only_drive_0_hides_drive() {
        assert!(wants_drive_hidden(Some("drive=0")));
        assert!(wants_drive_hidden(Some("x=y&drive=0&bare=0")));
        assert!(!wants_drive_hidden(None));
        assert!(!wants_drive_hidden(Some("drive=1")));
        assert!(!wants_drive_hidden(Some("nodrive=0")));
        // Hiding it is the only difference from the normal page.
        assert!(html(true).len() > html(false).len());
    }

    #[test]
    fn only_bare_1_asks_for_the_bare_page() {
        assert!(wants_bare(Some("bare=1")));
        assert!(wants_bare(Some("x=y&bare=1")));
        assert!(!wants_bare(None));
        assert!(!wants_bare(Some("bare=0")));
        assert!(!wants_bare(Some("notbare=1")));
    }

    #[test]
    fn the_bare_page_has_only_the_screen() {
        let page = bare();
        for absent in [
            "<header",
            "<canvas",
            "<button",
            "id=\"notes\"",
            "id=\"drive",
            "textToggle",
            "fetch(",
            ".send(",
            "setInterval",
            "localStorage",
        ] {
            assert!(!page.contains(absent), "bare page contains {absent:?}");
        }
        assert!(page.contains("${base}/ws${location.search}"));
    }

    #[test]
    fn the_bare_page_offers_the_host_the_frame_size_and_the_fit() {
        let page = bare();
        for hook in [
            "window.wayaiBare = host",
            "const host = { frame: null, setFit }",
            "new CustomEvent(\"wayai-frame\"",
            "const FITS = [\"contain\", \"fill-height\"]",
            "function fitScale(",
            "function zoomAbout(",
            "function toggleNative(",
            "\"pointerdown\"",
            "\"wheel\"",
        ] {
            assert!(page.contains(hook), "bare page lacks {hook:?}");
        }
        assert!(
            !bare().contains("\"drive\""),
            "no Drive code on the bare page"
        );
    }
}
