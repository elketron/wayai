// --- drive: the person's mouse and keyboard go to the app -------------------
// Off by default. While on, annotating is off and the agent's input is refused by the
// server. Touch is not sent. Messages are described in the viewer's drive_message module.
const driveButton = document.getElementById("drive");
const driveBanner = document.getElementById("driveBanner");
const BUTTONS = { 0: "left", 1: "middle", 2: "right" };
/** Wheel units per step: pixels in a notch, lines in a notch, pages. */
const WHEEL_UNIT = { 0: 100, 1: 3, 2: 1 };
let driving = false;
let requestingDrive = false;
const heldKeys = new Set();
const heldButtons = new Set();
const wheelRest = { x: 0, y: 0 };

function sendDrive(message) {
  if (!socket || socket.readyState !== WebSocket.OPEN) return false;
  socket.send(JSON.stringify(message));
  return true;
}

function refreshDriveButton() {
  if (!driveButton) return;
  driveButton.disabled = requestingDrive || (!driving &&
    (!shownSeq || socket?.readyState !== WebSocket.OPEN || marks.length > 0));
}

function showDrive() {
  document.body.classList.toggle("driving", driving);
  if (driveButton) {
    driveButton.setAttribute("aria-pressed", String(driving));
    driveButton.textContent = driving ? "Stop driving" : "Drive";
    refreshDriveButton();
  }
  document.querySelectorAll("[data-tool]").forEach((b) => { b.disabled = driving; });
  overlay.style.cursor = driving ? "default" : "crosshair";
  if (driveBanner) {
    driveBanner.hidden = !driving;
    driveBanner.textContent = driving
      ? "Mouse and keyboard control the app. Shift+Esc releases control. Touch is view-only."
      : "";
  }
  if (driving) { undoButton.disabled = clearButton.disabled = sendButton.disabled = true; }
  else changed();
  updateStatus();
}

function setDrive(on) {
  if (!driveButton || on === driving || requestingDrive) return;
  if (on) {
    if (draft || marks.length || !shownSeq || !sendDrive({ t: "drive", on: true })) return;
    requestingDrive = true;
    driveButton.disabled = true;
    return;
  }
  releaseAll();
  sendDrive({ t: "drive", on: false });
  endDrive();
}

function driveGranted(on) {
  if (!requestingDrive) return;
  requestingDrive = false;
  driving = on;
  expandTools(false);
  showDrive();
  if (!on) updateStatus("Drive unavailable. Another viewer may have control.");
}

/** Drive ended without asking the server: the connection is gone. */
function endDrive() {
  if (!driving && !requestingDrive) return;
  requestingDrive = false;
  heldKeys.clear(); heldButtons.clear();
  wheelRest.x = wheelRest.y = 0;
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
  if (down && event.shiftKey && event.code === "Escape") { setDrive(false); return; }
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
