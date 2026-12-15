# wayai

A Wayland compositor built to be operated by an LLM. The agent drives ordinary apps through
screenshots and input actions exposed over MCP, and the compositor guarantees a simple,
deterministic screen. Full spec: `docs/wayai spec.pdf`.

## Core invariants

These hold in every mode. Any change that breaks one of them is wrong.

1. **One visible window at a time.** The agent never reasons about overlap, z-order or focus.
2. **No input stealing.** The agent's pointer and keyboard exist only inside the compositor.
   They never move a real cursor or type into the host.
3. **Human input reaches apps only in Drive mode.** (v2) The person's input goes only to the
   overlay (annotations), unless they turn Drive on in the viewer (off by default, `--no-drive`
   disables it); then the agent's input is refused until they stop.
4. **Screenshot coordinates map 1:1 to input coordinates.** The visible app fills the output.
5. **Agent screenshots never contain viewer chrome.** Annotations only when requested (v2).

## Architecture

One process owns the screen, all input and the MCP server.

```
crates/
  wayai-core/        Command/Response types, AppId, SessionId, geometry, errors. No smithay, no tokio.
  wayai-sessions/    SessionRegistry, per-session compositor + annotations + recorder lifecycle, idle reaper
  wayai-compositor/  smithay: state, xdg-shell, renderer, input injection, app stack, processes
  wayai-mcp/         rmcp server, tool schemas, tool <-> Command translation
  wayai-viewer/      browser viewer: /view page + session switcher + JPEG frame stream, recording player
  wayai-record/      session recording: frames + timeline on disk, reading them back
  wayai-find/        finding UI by text: private AT-SPI bus + tree walker, tesseract OCR
  wayai/             binary: CLI args, wires sessions + runtime + HTTP server together
test-client/         SCTK Wayland client (shm and dmabuf variants) and an X11 twin that draw known
                     patterns and log received input
```

- **Threading:** the compositor runs single-threaded on smithay's `calloop` loop and owns all
  state (no `Arc<Mutex>` in compositor state). The MCP server runs on tokio. They talk only
  through one typed channel: MCP sends a `Command` with a `oneshot` reply sender.
- **Crate boundaries:** `wayai-mcp` never sees smithay types; `wayai-compositor` never sees MCP
  types. `wayai-core` is the contract between them.
- **MCP transport:** streamable HTTP, bound to localhost by default.
- **Sessions:** multiple agents connect to the same server (`/mcp`) and each gets its own
  isolated Wayland compositor, Xwayland display, `AnnotationStore` and `Recorder`, managed by
  `SessionRegistry` in `wayai-sessions`. Plain `/mcp` opens an ephemeral session (`s-1`, `s-2`,
  …) that tears down as soon as its MCP connection closes; `/mcp?session=NAME` (or header
  `X-Wayai-Session`) creates or reattaches to a named session that survives reconnects.
  `--max-sessions` (default 8) caps concurrent compositors; `--session-timeout` (default 1800s,
  0 to disable) reaps idle sessions, and the viewer can close any session via
  `DELETE /view/sessions/{id}`. Sessions are created lazily on MCP `initialize` (so 0
  compositors run while idle).
- **Viewer:** `/view` on the same address includes a session switcher (`GET /view/sessions`)
  and direct `/view/sessions/{id}` URLs; each session streams its screen over a WebSocket at
  `/view/sessions/{id}/ws` (JPEG frames prefixed with a sequence number, ~10 fps, only while
  someone watches and only when the screen changed) and exposes session-scoped annotations
  and OCR text boxes (`/view/sessions/{id}/annotations`, `/view/sessions/{id}/text/{seq}`).
  It shows what agent screenshots show; viewer chrome lives only in the page. On loopback,
  MCP and viewer both refuse non-loopback `Host` headers.
- **Annotations:** the person draws in the viewer page (pen, arrow, box, highlight,
  comment; the laser pointer is never sent) on a frozen frame and sends a batch to
  `POST /view/annotations`. Batches live in a shared `AnnotationStore` (history of 50) with
  the frame they were drawn on and the app visible at send time. Every MCP tool result
  notes unread batches; the `annotations` tool returns them (JSON + the frame with markup
  drawn in) and marks them read; screenshots draw unread markup unless
  `annotations: false`. Comment text is data only; screenshots show a ring marker. The agent
  answers with `reply_annotation` (a message, `resolve`, or both; replying marks the batch
  read); the page polls `GET /view/annotations` and lists sent batches with their state and
  the agent's replies. A "Text boxes" switch (on by default, remembered per browser) outlines
  the labels OCR reads on the shown frame, via `GET /view/text/{seq}` (at most once a second,
  last result cached for all viewers); like all viewer chrome it never reaches the agent.
- **Frame telemetry:** every commit that attaches a buffer with damage is a frame of the
  app that owns the surface (by its Wayland socket; X11 windows by their window). Each app
  keeps recent frames (`FrameLog`: 30 s, 4096 at most) with damaged pixel counts.
  `frame_stats` reports fps, median interval, jank (late frames while drawing continuously;
  gaps over 1 s are idle) and time to first frame. `wait_until_settled` polls `QuietFor`:
  time since the visible app's last frame above a pixel threshold, or since another window
  became visible; zero while a launched app has not shown its window.
- **Visual assertions:** `save_golden` stores the screen (or a region) as
  `<name>.png` + `<name>.json` (region, screen size) in the goldens directory (`--goldens`,
  default `$XDG_DATA_HOME/wayai/goldens`); names are `GoldenName` value objects that cannot
  leave it. `assert_screen` compares a cursor-free screenshot (`CleanScreenshot`), cut to
  the golden's region, per pixel with a channel tolerance, optional ignored regions, and
  an optional timeout to wait for a match; a failure is a tool error with the differing
  count, their bounds and a golden | current | diff image. The comparison is pure
  (`wayai_core::visual_diff`); storage lives in `wayai-mcp` (`GoldenStore`).
- **Recording and replay:** each session has a `Recorder` (shared by MCP and the viewer, one
  recording at a time per session) writing `<recordings>/<name>/`: `meta.json`, changed frames
  at 5 fps as JPEG (`frames/`, `frames.jsonl`), and `events.jsonl` with every MCP tool call
  (logged by the `call_tool` wrapper; recording control and `replay` are not logged) and every
  annotation batch. MCP `start_recording` defaults to a 2-minute (`120 s`) `max_duration_secs`
  safety cap (configurable up to `3600 s`) so forgotten recordings stop and finalize
  automatically; a later `stop_recording` reports the auto-stopped summary. Each agent
  screenshot also saves a cursor-free checkpoint PNG. The viewer plays recordings at
  `/view/recordings`. `replay` (and `wayai --replay NAME`, exit status for CI) starts from an
  empty screen, runs recorded actions again through the same tool methods
  (`WayaiServer::replay_step`), remaps app ids from launch results, waits for the screen to
  settle after each action, compares every checkpoint with a timeout, and re-runs recorded
  `assert_screen` calls.
- **Semantic clicking:** wayai starts a private AT-SPI bus (`dbus-daemon` with the
  accessibility config + `at-spi2-registryd`, `--no-a11y` to skip) and gives launched apps
  `AT_SPI_BUS_ADDRESS` plus Qt's always-on switch through `CompositorConfig::app_env`; the
  desktop's own bus is never used. `find_text` / `click_text` walk only the showing part of
  the visible app's tree (apps matched by process group), and use window coordinates, which
  are screen pixels because every window fills the output from (0, 0). Without a match
  (Chromium, Java without the ATK bridge, the emulator) they fall back to OCR with
  `tesseract` (`--ocr-lang`, default `eng`); OCR words are grouped into runs (one line,
  no wide gap), and only a whole run spelling the query is exact, so "Save" beats "Save As".
  Exact matches beat partial ones and an open
  popup's items beat the rest; remaining ties are listed for `index`/`role`. `click_text`
  is replayed by text, so replays survive layout changes.
- **Renderer:** headless, into an offscreen buffer the size of the output; screenshots are
  read back from it. `--renderer auto` (default) composites with GLES on the first hardware
  GPU that EGL lists (opened through EGL's device platform on its render node, no GBM) and
  falls back to smithay's Pixman software renderer; `--renderer gpu` / `--render-node` require
  a GPU, `--renderer software` never uses one. One generic `Canvas<R, B>` does the drawing for
  both. With a GPU, `linux-dmabuf` v4 is offered with feedback naming the render node, so
  clients and Xwayland (glamor) render on the GPU and hand over dmabufs; a dmabuf is accepted
  only if the renderer can import it. `gpu.rs` is the only module with `unsafe` (EGL display
  and GLES renderer creation).
- **Output:** one virtual output, default 1280x800 (`--resolution`). `launch` can give an app
  its own resolution; the output switches to the visible app's resolution, so screenshots
  and input always map 1:1 to that app (a portrait phone app gets a portrait screen). The
  switch happens at launch, before the app's window exists, because apps like the Android
  emulator size themselves to the screen at startup; it reverts if no window appears.
  `set_resolution` (and the viewer's Fit, with the right to drive) changes a running app's
  resolution (`RuntimeResolution`: even sides, 320x200..=3840x2160): its toplevels get a
  configure and its X11 windows a `ConfigureNotify` at the new size, and the output follows
  through the same switch. A resize from the viewer is announced once on the agent's next tool
  result (`DriveControl::take_resize_notice`).
- **Input:** injected directly into a smithay `Seat` owned by the agent, not through the
  virtual-keyboard/pointer protocols. Pointer actions glide to their target in paced
  motion steps (about 10 ms apart), because toolkits merge motion events that arrive
  together and some act on hover only after seeing the pointer move (Swing menus). The agent cursor is a render element drawn into the
  framebuffer. Touch gestures (`TouchGesture`: 1-10 fingers on straight paths over a
  duration) are played on the seat's `wl_touch`: all fingers down on the surfaces under
  them, motion frames every 16 ms, all up; `tap`, `swipe` and `pinch` build them. The
  Android emulator takes them as real multi-touch (swipes, taps and pinch-zoom work). The
  keyboard uses a fixed US layout; text outside it is typed on generated
  keymaps that use only the layout's spare keycodes (toolkits such as Qt also act on raw
  keycodes, so reusing a real key's code would trigger that key).
- **Windows:** xdg-shell and X11 (through Xwayland). Every toplevel is configured fullscreen
  at the output size. Popups render as part of their parent's surface tree. A popup that asks for a grab gets the agent keyboard (so
  Escape reaches menus); a click outside every grabbed popup dismisses them and is not
  delivered to the app. Only popups of the visible window may grab. Secondary toplevels
  of an app are stacked; the topmost is shown. A client that ignores its configured size is
  drawn at (0,0) on black. A window joins the stack only after its first buffer, so the
  previous app stays visible until the new one has drawn.
- **Xwayland:** started with the compositor (`--no-xwayland` to skip; wayai runs
  Wayland-only if it fails). Apps get its `DISPLAY`, never the host's. Managed `Normal` and
  `Dialog` X11 windows join the same fullscreen stack as Wayland ones; override-redirect
  windows and managed `Menu`/`DropdownMenu`/`PopupMenu`/`Tooltip` windows are drawn as
  overlays at their own geometry; auxiliary chrome (`Utility`, `Toolbar`, `Splash`,
  `Notification`, such as the Android emulator's floating side toolbar) is mapped at its own
  geometry and kept off the main stack so it cannot cover the app. X11 windows are tied to
  apps by the owning pid from the X-Resource extension (fallback `_NET_WM_PID`) and its
  process group. Text outside the US layout is typed into X11 windows by writing the X
  server's keyboard mapping directly on the spare keycodes, because Xwayland does not
  reliably pass Wayland keymap changes on to X11 apps. Keymaps are only switched back when
  needed, since X11 apps fetch the new mapping after the fact.
- **Clipboard:** clipboard and primary selection are shared by all apps. The keyboard focus
  owner gets the Wayland offers; the X11 window manager bridges both selections both ways
  (any X11 client may access them, so `xclip`-style tools work). Selections Wayland apps set
  before Xwayland is ready are handed to the window manager when it starts. smithay offers
  the selection only on focus changes, so a client must create its data device before its
  window maps (toolkits do).
- **App stack:** `launch` stacks the new app on top (with `background`, its windows go to
  the bottom until `switch_to`); it never kills a running app. `switch_to` moves all of an
  app's windows to the top in their order. Each app
  gets its own Wayland socket (`<main socket>-app<id>`), which ties every client it or its
  children open to its `AppId`. Apps run in their own process group with `DISPLAY` removed.
  stdout and stderr are kept per app (1 MiB each). Exited apps leave `list_apps`, but their
  logs and exit status stay readable by id for the 16 most recent exits. `kill` sends SIGTERM to the group, SIGKILL after 2s. `restart` keeps the `AppId`.

## Open issues

Known problems that are parked live in `docs/issues/`, one numbered file each, with
how to reproduce, what was ruled out, and next steps. Check there before chasing a bug.

## Running

```sh
cargo run -p wayai -- --resolution 1280x800 --listen 127.0.0.1:7878
# GPU: --renderer auto|gpu|software, --render-node /dev/dri/renderD128
claude mcp add --transport http wayai http://127.0.0.1:7878/mcp
# watch the session: http://127.0.0.1:7878/view
```

`RUST_LOG` controls logging (default `info`, to stderr).

### v1 MCP tools

`screenshot` (optional scale, region), `click`, `double_click`, `drag`, `scroll`, `move`,
`type_text`, `key`, `launch`, `list_apps`, `logs`, `kill`, `restart`, `wait`,
`wait_for_change`; from v2: `switch_to`, `annotations`, `reply_annotation`, and `launch` with
`resolution` or `background`; from v3: `frame_stats`, `wait_until_settled`, `save_golden`,
`assert_screen`, `list_goldens`, `start_recording`, `stop_recording`, `list_recordings`,
`replay`, `tap`, `swipe`, `pinch`, `find_text`, `click_text`, `set_resolution`.

v1 is done when an agent can launch a native Wayland app, see it, change something in it
through clicks and keystrokes, and read the output of a crash.

## Code rules

### Structure

1. **A type with an `impl` block lives in its own file.** Any `impl` counts, inherent or trait
   (`impl Display for AppId` counts). Types without any `impl` block (derives don't count)
   may share a file, but never a file with a type that has one. A type's impls normally live
   in its own file; the one exception is the compositor's `State`, whose protocol handler
   trait impls are split into `wayai-compositor/src/handlers/<protocol>.rs`, each file holding
   impls for `State` only.
2. **Keep functions flat: at most 3 levels of nesting.** The function body is level 0. Every
   block adds a level, including closure bodies and match arms. Example:
   `for` (1) → `if` (2) → `match` arms (3) is the limit; a block-bodied arm with statements
   inside it is too deep. Rustfmt's continuation lines (a wrapped call or method chain) are
   not nesting. Use guard clauses, `let ... else`, `?`, early `continue`, iterator chains, and
   extracting helper functions to stay within the limit.
3. **Value objects for primitives with logic.** When a primitive carries validation,
   parsing, formatting, arithmetic or meaning beyond its raw value, wrap it in a newtype
   (`AppId`, `Resolution`, `Scale`, ...). Constructors validate (`new -> Result` or
   `TryFrom`), so an invalid value cannot exist. Use smithay's `Point<_, Logical>` /
   `Physical` for coordinates inside the compositor; don't pass raw tuples.

### General

- Stable toolchain pinned in `rust-toolchain.toml`, edition 2024.
- `cargo fmt` and `cargo clippy --all-targets -- -D warnings` must pass.
- No `unwrap()` / `expect()` outside tests, except for a real invariant violation; the
  `expect` message then states why it cannot happen.
- Errors: `thiserror` for library errors, i.e. anything a caller might match on or that crosses
  a crate API. `anyhow` is fine for transport-level and glue code (binary startup, HTTP
  serving, process wiring) where errors are only reported, not handled.
- Logging: `tracing` only, to stderr or a file. Never `println!`.
- No `unsafe` except in isolated modules; every block gets a `// SAFETY:` comment.
- MCP tool errors are written for an LLM reader: what went wrong and what to do next
  (e.g. "app 3 exited with code 101; call `logs` with id 3").
- New behavior gets a test. End-to-end tests live in `test-client/tests/`: they start the real
  compositor with `wayai_compositor::spawn`, launch the `test-client` binary against it, and
  assert on screenshot pixels and the input events the client logged. Don't mock smithay.
  Tests use the software renderer so results don't depend on the GPU;
  `WAYAI_TEST_RENDERER=gpu cargo test` runs the suite on the GPU. `tests/gpu.rs` always
  tests the GPU path (with `test-client-dmabuf`, which draws into a GBM buffer) and passes
  trivially on machines without a render node.
