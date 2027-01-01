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
let sessionVersion = 0; // distinguish A → B → A while requests are in flight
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
const toolsMenu = document.getElementById("toolsMenu");
function expandTools(on) {
  document.body.classList.toggle("expanded", on);
  toolsMenu.setAttribute("aria-expanded", String(on));
}
toolsMenu.onclick = () => expandTools(!document.body.classList.contains("expanded"));
/** This page's own path without a trailing slash; every request is made below it. */
const base = location.pathname.replace(/\/+$/, "").replace(/\/sessions\/[^/]+$/, "");

document.getElementById("recordings").href = `${base}/recordings`;
function sessionPrefix() {
  if (!MULTI) return base;
  return `${base}/sessions/${encodeURIComponent(activeSession)}`;
}

// --- stream ---------------------------------------------------------------
async function show(seq, blob) {
  const next = URL.createObjectURL(blob);
  const source = socket;
  const decoded = new Image();
  decoded.src = next;
  try { await decoded.decode(); } catch { URL.revokeObjectURL(next); return; }
  if (source !== socket || seq <= shownSeq || frozenSeq !== null) {
    if (source === socket && frozenSeq !== null && seq > (latest?.seq ?? shownSeq)) latest = { seq, blob };
    URL.revokeObjectURL(next);
    return;
  }
  screen.onload = () => {
    sizeOverlay();
    layoutStage();
    refreshDriveButton();
    updateStatus();
    fitOnFirstFrame();
  };
  screen.src = next;
  if (objectUrl) URL.revokeObjectURL(objectUrl);
  objectUrl = next;
  shownSeq = seq;
  textLayer.replaceChildren();
  requestText(seq);
}

// --- text boxes (OCR of the shown frame; only in this page) ----------------
const textLayer = document.getElementById("textboxes");
const textToggle = document.getElementById("textToggle");
/** Fewest milliseconds between OCR requests. */
const TEXT_INTERVAL = 1000;
let showText = false;
try { showText = localStorage.getItem("wayai.textBoxes") === "on"; } catch {}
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
  const version = sessionVersion;
  try {
    const response = await fetch(`${sessionPrefix()}/text/${seq}`);
    if (response.ok) {
      const result = await response.json();
      if (version === sessionVersion) drawText(result);
    } else if (response.status === 503 && !textNote) {
      const note = await response.text();
      if (version === sessionVersion && showText) {
        textNote = note;
        updateStatus(`text boxes: ${note}`);
      }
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

function onFrame(buffer) {
  if (typeof buffer === "string") {
    const message = JSON.parse(buffer);
    if (message.t === "drive") driveGranted(message.on);
    if (message.t === "lock_size") showSizeLock(message.locked);
    if (message.t === "expired" && message.frame === frozenSeq) {
      updateStatus("Frame unavailable. Clear marks and try again.");
    }
    return;
  }
  const seq = Number(new DataView(buffer).getBigUint64(0));
  const blob = new Blob([buffer.slice(8)], { type: "image/jpeg" });
  if (frozenSeq !== null) { latest = { seq, blob }; return; }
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
  ws.binaryType = "arraybuffer";
  ws.onopen = () => {
    if (socket !== ws) return;
    dot.className = "live";
    // Sequence ordering applies within a stream. A reconnect can reach a
    // restarted server. Wait for its own pixels before allowing Drive or Fit.
    shownSeq = 0;
    latest = null;
    firstFrame = true;
    if (frozenSeq !== null) sendDrive({ t: "pin", frame: frozenSeq });
    refreshDriveButton();
    updateStatus();
  };
  ws.onmessage = (event) => { if (socket === ws) onFrame(event.data); };
  ws.onclose = () => {
    if (socket !== ws) return;
    socket = null;
    dot.className = "";
    endDrive();
    refreshDriveButton();
    clearTimeout(statusTimer);
    statusTimer = null;
    statusText.textContent = "disconnected, retrying…";
    reconnectTimer = setTimeout(connect, 1000);
  };
}

let statusTimer = null;
function updateStatus(note) {
  if (note) {
    statusText.textContent = note;
    clearTimeout(statusTimer);
    statusTimer = setTimeout(() => { statusTimer = null; updateStatus(); }, 4000);
    return;
  }
  if (statusTimer || socket?.readyState !== WebSocket.OPEN) return;
  const size = screen.naturalWidth ? `${screen.naturalWidth}×${screen.naturalHeight}` : "";
  const frozen = frozenSeq !== null ? " · paused while annotating" : "";
  const driven = driving ? " · you are driving" : "";
  statusText.textContent = `live · ${size}${frozen}${driven}`;
}
