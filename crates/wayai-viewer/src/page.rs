//! The viewer page: the live screen, plus a canvas for annotating it. Drawing freezes the
//! picture on the frame being annotated until the batch is sent or cleared. The laser
//! pointer is only for people watching; it is never sent. A side panel lists sent batches
//! with the agent's replies and whether it has read and resolved them. In multi-session mode
//! a session switcher in the header picks which compositor to watch.

/// Multi-session viewer HTML, with the session switcher enabled.
#[must_use]
pub fn sessions_html() -> String {
    HTML.replace("/*MULTI_SESSION*/false", "true")
}

pub const HTML: &str = r##"<!doctype html>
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
  main { flex: 1; min-height: 0; display: flex; align-items: center;
    justify-content: center; padding: 12px; gap: 12px; }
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
    #notes { width: auto; border-left: 0; padding-left: 0; }
  }
  #stage { position: relative; max-width: 100%; max-height: 100%; }
  #screen { display: block; max-width: 100%; max-height: calc(100vh - 80px);
    box-shadow: 0 0 0 1px var(--line); }
  #overlay { position: absolute; inset: 0; width: 100%; height: 100%;
    touch-action: none; cursor: crosshair; }
  #textboxes { position: absolute; inset: 0; pointer-events: none; }
  #textboxes[hidden] { display: none; }
  .tb { position: absolute; outline: 1px solid rgba(0, 200, 255, 0.85);
    background: rgba(0, 200, 255, 0.07); border-radius: 1px; }
  button.switch[aria-pressed="true"] { background: #183844; border-color: #2aa6c9; }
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
    <button data-tool="box" aria-pressed="false">Box</button>
    <button data-tool="highlight" aria-pressed="false">Highlight</button>
    <button data-tool="comment" aria-pressed="false">Comment</button>
    <button data-tool="laser" aria-pressed="false">Laser</button>
  </div>
  <div class="tools">
    <button id="undo" disabled>Undo</button>
    <button id="clear" disabled>Clear</button>
    <button id="send" disabled>Send to agent</button>
  </div>
  <div class="tools">
    <button id="textToggle" class="switch" aria-pressed="true"
      title="Outline the text OCR reads on screen (only in this page)">Text boxes</button>
  </div>
  <a class="nav" href="/view/recordings">Recordings</a>
</header>
<main>
<div id="empty" hidden>
  <h2>No active sessions</h2>
  <p>Connect an MCP client to <code>/mcp</code> (or <code>/mcp?session=NAME</code>) to start a Wayland compositor.</p>
</div>
<div id="stage">
  <img id="screen" alt="wayai screen">
  <div id="textboxes" aria-hidden="true"></div>
  <canvas id="overlay"></canvas>
</div>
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
let socket = null;
let reconnectTimer = null;
let tool = "pen";
let marks = [];          // finished annotations, in output pixels
let draft = null;        // the annotation being drawn
let laser = [];          // recent laser points {x, y, t}; never sent
let shownSeq = 0;        // frame on screen
let frozenSeq = null;    // frame being annotated, while marks exist
let latest = null;       // newest frame received while frozen
let objectUrl = null;

function sessionPrefix() {
  if (!MULTI) return "/view";
  return `/view/sessions/${encodeURIComponent(activeSession)}`;
}

// --- stream ---------------------------------------------------------------
function show(seq, blob) {
  const next = URL.createObjectURL(blob);
  screen.onload = () => { sizeOverlay(); updateStatus(); };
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
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  const path = MULTI ? `${sessionPrefix()}/ws` : "/view/ws";
  const ws = new WebSocket(`${scheme}://${location.host}${path}`);
  socket = ws;
  ws.binaryType = "blob";
  ws.onopen = () => { if (socket === ws) { dot.className = "live"; updateStatus(); } };
  ws.onmessage = (event) => { if (socket === ws) onFrame(event.data); };
  ws.onclose = () => {
    if (socket !== ws) return;
    socket = null;
    dot.className = "";
    statusText.textContent = "disconnected, retrying…";
    reconnectTimer = setTimeout(connect, 1000);
  };
}

function updateStatus(note) {
  const size = screen.naturalWidth ? `${screen.naturalWidth}×${screen.naturalHeight}` : "";
  const frozen = frozenSeq !== null ? " · paused while annotating" : "";
  statusText.textContent = note ?? `live · ${size}${frozen}`;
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
}

overlay.addEventListener("pointerdown", (event) => {
  if (!screen.naturalWidth) return;
  overlay.setPointerCapture(event.pointerId);
  const p = at(event);
  if (tool === "laser") { laser.push({ x: p[0], y: p[1], t: performance.now() }); return; }
  freeze();
  if (tool === "comment") {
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
  const p = at(event);
  if (tool === "laser" && event.buttons) {
    laser.push({ x: p[0], y: p[1], t: performance.now() });
    return;
  }
  if (!draft) return;
  if (draft.kind === "pen") draft.points.push(p); else draft.end = p;
  redraw();
});

overlay.addEventListener("pointerup", () => {
  if (!draft) return;
  marks.push(finish(draft));
  draft = null;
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
  if (id === activeSession && (id === null || socket)) return;
  closeSocket();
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
    if (location.pathname !== "/view") history.replaceState(null, "", "/view");
    return;
  }
  emptyState.hidden = true;
  stage.hidden = false;
  closeSessionButton.disabled = false;
  if (objectUrl) { URL.revokeObjectURL(objectUrl); objectUrl = null; }
  screen.removeAttribute("src");
  const targetPath = `/view/sessions/${encodeURIComponent(id)}`;
  if (location.pathname !== targetPath) history.replaceState(null, "", targetPath);
  connect();
  refreshNotes();
}

async function refreshSessions() {
  try {
    const response = await fetch("/view/sessions");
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
    if (pendingSession && ids.has(pendingSession)) {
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
  const match = location.pathname.match(/^\/view\/sessions\/([^/]+)$/);
  if (match) pendingSession = decodeURIComponent(match[1]);
  sessionSelect.addEventListener("change", () => {
    pendingSession = null;
    selectSession(sessionSelect.value || null);
  });
  closeSessionButton.addEventListener("click", async () => {
    if (!activeSession) return;
    closeSessionButton.disabled = true;
    try {
      await fetch(`/view/sessions/${encodeURIComponent(activeSession)}`, { method: "DELETE" });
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
