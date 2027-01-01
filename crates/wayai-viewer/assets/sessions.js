// --- multi-session switcher -------------------------------------------------
let sessions = [];
let pickSession = false;
let refreshNumber = 0;
const appTitle = document.getElementById("appTitle");
const emptyTitle = emptyState.querySelector("h2");
const emptyHint = emptyState.querySelector("p");
const initialHint = emptyHint.innerHTML;

function formatSession(s) {
  const parts = [s.named ? `${s.id} (named)` : s.id];
  if (s.client) parts.push(s.client);
  if (s.unread_annotations > 0) parts.push(`${s.unread_annotations} unread`);
  if (s.clients === 0) parts.push("detached");
  return parts.join(" · ");
}

function selectSession(id) {
  const session = sessions.find(s => s.id === id);
  appTitle.textContent = appTitle.title = session?.visible_app ?? "";
  sessionSelect.title = session ? formatSession(session) : "Select session";
  showSizeLock(session?.size_locked ?? false);
  const choosing = !id && sessions.length && !pendingSession;
  emptyTitle.textContent = choosing ? "Select a session" : "No active sessions";
  if (choosing) emptyHint.textContent = "Choose a session from the list above to start watching.";
  else emptyHint.innerHTML = initialHint;
  if (id === activeSession && (id === null ? !emptyState.hidden : socket || reconnectTimer)) {
    if (!id) statusText.textContent = choosing ? "no session selected" : "waiting for an agent…";
    return;
  }
  sessionVersion++;
  clearTimeout(statusTimer);
  statusTimer = null;
  if (autoFitButton) setAutoFit(false);
  endDrive();
  closeSocket();
  boxNote.blur();
  sending = false;
  marks = []; draft = null; laser = [];
  shownSeq = 0; frozenSeq = null; latest = null;
  repliesSeen = null; textWanted = null; textNote = null;
  textLayer.replaceChildren();
  ctx.clearRect(0, 0, overlay.width, overlay.height);
  changed();
  activeSession = id;
  notes.hidden = true;
  batchList.replaceChildren();
  if (objectUrl) { URL.revokeObjectURL(objectUrl); objectUrl = null; }
  screen.removeAttribute("src");
  if (!id) {
    dot.className = "";
    stage.hidden = true;
    notes.hidden = true;
    emptyState.hidden = false;
    closeSessionButton.disabled = true;
    statusText.textContent = choosing ? "no session selected" : "waiting for an agent…";
    if (!pendingSession && location.pathname !== base) history.replaceState(null, "", base + location.search);
    return;
  }
  emptyState.hidden = true;
  stage.hidden = false;
  closeSessionButton.disabled = false;
  dot.className = "";
  statusText.textContent = "connecting…";
  const targetPath = `${base}/sessions/${encodeURIComponent(id)}`;
  if (location.pathname !== targetPath) history.replaceState(null, "", targetPath + location.search);
  connect();
  refreshNotes();
}

async function refreshSessions() {
  const number = ++refreshNumber;
  try {
    const response = await fetch(`${base}/sessions`);
    if (!response.ok) return;
    const updated = await response.json();
    if (number !== refreshNumber) return;
    sessions = updated;
    if (activeSession && !sessions.some(s => s.id === activeSession)) pickSession = true;
    const options = sessions.map(s => new Option(formatSession(s), s.id));
    if (pickSession || !sessions.length) options.unshift(new Option("Select session…", ""));
    sessionSelect.replaceChildren(...options);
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
      next = pickSession ? null : sessions[0].id;
    }
    sessionSelect.value = next ?? "";
    selectSession(next);
  } catch {
    // Offline; retry on next poll.
  }
}

window.addEventListener("beforeunload", event => {
  if (marks.length || draft) { event.preventDefault(); event.returnValue = true; }
});
if (MULTI) {
  sessionBar.hidden = false;
  const match = location.pathname.match(/\/view\/sessions\/([^/]+)$/);
  if (match) pendingSession = decodeURIComponent(match[1]);
  sessionSelect.addEventListener("change", () => {
    if ((draft || marks.length) && !confirm("Discard unsent annotations and switch sessions?")) {
      sessionSelect.value = activeSession;
      return;
    }
    pendingSession = null;
    pickSession = !sessionSelect.value;
    selectSession(sessionSelect.value || null);
  });
  closeSessionButton.addEventListener("click", async () => {
    if (!activeSession) return;
    const id = activeSession;
    const version = sessionVersion;
    const current = sessions.find(s => s.id === id);
    const apps = current?.apps?.join(", ") || "all running apps";
    const draftWarning = draft || marks.length ? "\nUnsent annotations will be lost." : "";
    if (!confirm(`Close session “${id}” and stop ${apps}?${draftWarning}`)) return;
    closeSessionButton.disabled = true;
    try {
      const response = await fetch(`${base}/sessions/${encodeURIComponent(id)}`, { method: "DELETE" });
      if (!response.ok && response.status !== 404) throw new Error(await response.text());
      if (version === sessionVersion) { pickSession = true; selectSession(null); }
    } catch (error) {
      if (version === sessionVersion) {
        closeSessionButton.disabled = false;
        updateStatus(`Close failed: ${error.message}`);
      }
    }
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
