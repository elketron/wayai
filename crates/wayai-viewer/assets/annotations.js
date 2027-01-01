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
  if (frozenSeq !== null) return;
  frozenSeq = shownSeq;
  sendDrive({ t: "pin", frame: frozenSeq });
  updateStatus();
}

function unfreeze() {
  if (frozenSeq !== null) sendDrive({ t: "pin", frame: 0 });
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
  if (driving || requestingDrive || sending || !(frozenSeq ?? shownSeq) || !screen.naturalWidth) return;
  boxNote.blur();
  overlay.setPointerCapture(event.pointerId);
  const p = at(event);
  if (tool === "laser") { addLaser(p); return; }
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
    addLaser(p);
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

let sending = false;
function changed() {
  undoButton.disabled = clearButton.disabled = sendButton.disabled = sending || !marks.length;
  sendButton.textContent = marks.length ? `Send to agent (${marks.length})` : "Send to agent";
  refreshDriveButton();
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
    if (mark.points.length === 1) {
      ctx.arc(...mark.points[0], ctx.lineWidth / 2, 0, Math.PI * 2);
      ctx.fill();
      return;
    }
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

let laserFrame = null;
function addLaser([x, y]) {
  laser.push({ x, y, t: performance.now() });
  if (laserFrame === null) redraw();
}

function drawLaser() {
  const now = performance.now();
  laser = laser.filter((p) => now - p.t < 700);
  for (const p of laser) {
    const fade = 1 - (now - p.t) / 700;
    ctx.fillStyle = `rgba(255, 40, 40, ${fade})`;
    ctx.beginPath(); ctx.arc(p.x, p.y, 6 * fade + 2, 0, Math.PI * 2); ctx.fill();
  }
  if (laser.length && laserFrame === null) {
    laserFrame = requestAnimationFrame(() => { laserFrame = null; redraw(); });
  }
}

// --- toolbar --------------------------------------------------------------
document.querySelectorAll("[data-tool]").forEach((button) => {
  button.addEventListener("click", () => {
    tool = button.dataset.tool;
    toolsMenu.textContent = `Tools · ${button.textContent}`;
    expandTools(false);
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
  const version = sessionVersion;
  sending = true;
  changed();
  const body = JSON.stringify({ frame: frozenSeq ?? shownSeq, annotations: marks });
  try {
    const response = await fetch(`${sessionPrefix()}/annotations`, {
      method: "POST", headers: { "content-type": "application/json" }, body,
    });
    if (!response.ok) throw new Error(await response.text());
    const { id } = await response.json();
    if (version !== sessionVersion) return;
    sending = false;
    marks = []; unfreeze(); changed();
    refreshNotes();
    updateStatus(`sent batch #${id} to the agent`);
  } catch (error) {
    if (version !== sessionVersion) return;
    sending = false;
    changed();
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
    }
  }
  repliesSeen = counts;
}

let notesRequest = 0;
async function refreshNotes() {
  if (MULTI && !activeSession) return;
  const version = sessionVersion;
  const request = ++notesRequest;
  try {
    const response = await fetch(`${sessionPrefix()}/annotations`);
    if (!response.ok) return;
    const batches = await response.json();
    if (version !== sessionVersion || request !== notesRequest) return;
    announceReplies(batches);
    notes.hidden = batches.length === 0;
    batchList.replaceChildren(...batches.slice().reverse().map(renderBatch));
  } catch {
    // Offline; the stream's reconnect logic reports that.
  }
}
