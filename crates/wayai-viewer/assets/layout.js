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
const lockButton = document.getElementById("lockSize");
/** Bounds the server accepts for a running app's screen; even sides. */
const FIT_MIN = { width: 320, height: 200 }, FIT_MAX = { width: 3840, height: 2160 };
/** How long the stage must keep its size before Auto-fit asks for it. */
const FIT_DELAY = 300;
let autoFit = false;
let sizeLocked = false;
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
  if (screen.naturalHeight > screen.naturalWidth) {
    const ratio = screen.naturalWidth / screen.naturalHeight;
    const minHeight = Math.min(FIT_MAX.height, 2 * Math.ceil(FIT_MIN.width / ratio / 2));
    const height = fitSide(Math.min(space.height, space.width / ratio), minHeight, FIT_MAX.height);
    const width = Math.max(FIT_MIN.width, 2 * Math.floor(height * ratio / 2));
    return { width, height: Math.max(height, width + 2) };
  }
  return {
    width: fitSide(space.width, FIT_MIN.width, FIT_MAX.width),
    height: fitSide(space.height, FIT_MIN.height, FIT_MAX.height),
  };
}

function fit() {
  if (sizeLocked || frozenSeq !== null || !shownSeq) return;
  const size = fitSize();
  sendDrive({ t: "resize", frame: shownSeq, width: size.width, height: size.height });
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
  if (on) scheduleFit(0); else clearTimeout(fitTimer);
}

function showSizeLock(locked) {
  if (!lockButton) return;
  sizeLocked = locked;
  if (locked) setAutoFit(false);
  lockButton.setAttribute("aria-pressed", String(locked));
  lockButton.textContent = locked ? "Unlock size" : "Lock size";
  fitButton.disabled = autoFitButton.disabled = locked;
}

if (autoFitButton) {
  lockButton.onclick = () => sendDrive({ t: "lock_size", locked: !sizeLocked });
  autoFitButton.setAttribute("aria-pressed", String(autoFit));
  autoFitButton.addEventListener("click", () => { setAutoFit(!autoFit); autoFitButton.blur(); });
  fitButton.addEventListener("click", () => { fit(); fitButton.blur(); });
}

new ResizeObserver(() => { layoutStage(); scheduleFit(); }).observe(viewport);
window.addEventListener("resize", () => { layoutStage(); redraw(); });
