# wayai

A Wayland compositor built to be operated by an LLM. An agent drives ordinary Linux apps
(Wayland and X11) through screenshots and input over MCP, while wayai keeps the screen simple
and deterministic:

- **One visible app at a time**, filling the screen: no overlap, focus or window placement
  to reason about.
- **Screenshot pixels are input coordinates.** What the agent sees is where it clicks.
- **No input stealing.** The agent's pointer and keyboard exist only inside the compositor;
  your real cursor and keyboard are untouched.
- **A person can watch and help** in a browser: a live view of the session, plus annotations
  (boxes, arrows, comments) the agent reads and replies to, or a Drive mode that hands the
  person the mouse and keyboard (the agent can still take screenshots).

It runs headless as a normal user process, rendering on the GPU when one is available.

## Running

Requires Linux, a Rust toolchain (pinned in `rust-toolchain.toml`), and Xwayland for X11 apps.

```sh
cargo run --release -p wayai
```

On first start wayai writes a random token to `~/.local/share/wayai/token` (in
`$XDG_DATA_HOME` if set; mode 0600, `--token-file` picks another file) and reuses it afterwards.
Every request to `/mcp` and `/view` must present it, because whoever can use MCP can run any
command as you. Point an MCP client at wayai with the token as a bearer header, e.g. Claude
Code:

```sh
claude mcp add --transport http \
  --header "Authorization: Bearer $(cat ~/.local/share/wayai/token)" \
  wayai http://127.0.0.1:7878/mcp
```

To watch the session, open the address this prints in a browser:

```sh
wayai --print-url    # http://127.0.0.1:7878/view?token=...
```

(with the same `--listen` and `--token-file` as the running wayai, if it has any).

### Viewer controls

Opening the viewer scales the picture locally and leaves the app's resolution alone.
On narrow screens, open **Tools** for drawing tools and display settings.

- **Drive** requests exclusive use of the mouse, wheel and keyboard. The banner appears
  when the server grants control. Touch stays view-only. Click **Stop driving** or press
  **Shift+Esc** to hand control back. Disconnecting releases held keys and buttons.
  The browser keeps some shortcuts such as Ctrl+W.
- **Fit app** changes the visible app's resolution once. It measures the available space
  in device pixels, keeps portrait screens upright, and uses even sides within
  320×200 to 3840×2160. The agent learns the new size on its next tool result.
- **Auto-fit** is off by default. Turn it on to fit immediately and again about 300 ms
  after the available space changes. Switching sessions turns it off.
- **Lock size** blocks Fit and Auto-fit across viewers of this session. The agent can
  still use `set_resolution`. While someone drives, only that viewer can resize or
  change the lock. With `--no-drive` the server disables driving and viewer resizing.
- **Text boxes** outlines OCR results locally. It's off by default; the browser remembers
  your choice. **Laser** leaves a temporary trail that stays in your browser.
- **Close** asks for confirmation before stopping the session and its apps. The viewer
  then waits for you to select another session.

The page sends JSON on its WebSocket (`/view/sessions/<id>/ws`), for example
`{"t":"resize","frame":42,"width":1920,"height":1080}`. The frame number identifies the
app you were watching. A resize is ignored if the app has changed, resizing is disabled,
or the app already has that size. Older clients can omit `frame` to target the visible app.
`{"t":"lock_size","locked":true}` locks viewer resizing. Drive requests receive a text
message `{"t":"drive","on":true}` on success or `{"t":"drive","on":false}` if refused.
Screen frames remain binary messages: an eight-byte big-endian sequence number followed by JPEG.

### Access

- **The token.** A request without it gets 401 (the answer names the token file, never the
  token). Programs send `Authorization: Bearer <token>`; that header alone is enough for
  everything, the viewer's pages and its WebSocket included. wayai refuses to start if the
  token file can be read by anyone but its owner (`chmod 600` fixes it). To change the
  token, delete the file and restart.
- **Browsers** cannot send that header, so opening any page under `/view` with
  `?token=<token>` checks the token, sets a cookie (`wayai_token`: `HttpOnly`,
  `SameSite=Strict`, `Path=/view`) and redirects to the same address without the token,
  keeping other parameters such as `bare=1`. The cookie holds a random value made when wayai
  started, not the token, and stops working when wayai exits: open the printed address again
  after a restart (it can be bookmarked). Without the cookie, `/view` answers with a page
  that says this. A request that carries the bearer header gets no cookie and no redirect.
  The cookie is accepted under `/view` only; `/mcp` takes just the bearer header.
- **Same origin only.** A request with an `Origin` header (every WebSocket a browser opens,
  and every cross-origin request) is refused with 403 unless the origin is exactly the address
  the request was sent to: `http://` plus its `Host` header. `Origin: null` is refused.
  So no page of another site, or of another port on this machine, can read the screen or
  drive through your browser, token or not. Requests without `Origin` (MCP clients, curl,
  proxies) are not affected.
- **`--no-auth`** turns the token off for setups that isolate wayai some other way; anyone
  who reaches the address can then run commands as you. The same-origin rule stays.

In the viewer, drag a **Box** and type an optional comment. Enter saves the note, Escape
discards the edit, and clicking **Send to agent** includes the current text. To edit a
note before sending, choose **Comment** and click inside the box. Drawing freezes the frame
and asks the server to retain it until you send, clear or disconnect. If it expires,
the server rejects the submission (HTTP 409) so you can redraw on the current screen.
Unread marks appear on agent screenshots only for the original app and resolution.
In **Drive**, the viewer uses the local mouse cursor.

`/view/sessions/<id>?bare=1` shows only the screen, filling the window, with no toolbar, annotation tools,
Drive button or side panel. Its page only receives frames; it sends nothing to the server. It
is a display mode for embedding the picture, not an access control.

`/view?drive=0` is the normal page without the Drive button and its banner, for a host that knows
the person may not drive. It is a display option too, not an access control: whether driving is
possible is `--no-drive` here, and whatever sits in front of the WebSocket (composer's proxy
relays a client's Drive messages only for the machine's own user).

An embedding host (an app's webview, an iframe) gets two things from the bare page. The frame
size: `window.wayaiBare.frame` is `{ width, height }` in pixels (null before the first frame),
and a `wayai-frame` event on `window` carries the same object whenever it changes. The fit:
`window.wayaiBare.setFit("contain")` (the default: the whole frame is visible, with bands where
the shapes differ) or `setFit("fill-height")` (the frame is scaled to the window's height, so a
wide frame is panned sideways); it also resets zoom and pan. The page zooms and pans on its own
by touch: pinch zooms around the fingers up to twice the frame's native size, one finger pans,
a double tap toggles between the fit and the native size centred on the tap, and panning never
shows empty space beyond a frame edge that is larger than the window. In a desktop browser the
mouse wheel zooms and a mouse drag pans. All of it stays in the page; nothing is sent. Every URL the viewer pages
use is relative to the page's own location, so the viewer also works behind a reverse proxy
under a path prefix (`https://host/some/prefix/view` forwarded to `/view`, with `/view/sessions/<id>/ws` and
the other `/view/...` requests forwarded the same way); wayai needs no setting for it. The
proxy authenticates for its users: it adds `Authorization: Bearer <token>` to every request it
forwards, the WebSocket handshake included, and must not forward the browser's `Origin` header
(its origin is the proxy's, not wayai's, so wayai would refuse it); who may reach the proxy is
then the proxy's decision.

For a persistent named session, use `/mcp?session=android` with the same authorization header.
Drive and Fit app affect only the selected session. For bare embeds use `/view/sessions/android?bare=1`.

Each connecting agent gets its own isolated Wayland compositor (and Xwayland display).
Watch and switch between live sessions at <http://127.0.0.1:7878/view> (or directly at
`/view/sessions/<id>`).

## Agent skill

Ready-to-use skill instructions for LLM agents live in [`skills/wayai/`](skills/wayai/SKILL.md)
(with focused references for the Android emulator and visual testing/recording). Copy or
symlink `skills/wayai` into your agent's skills directory (e.g. `~/.claude/skills/`,
`~/.agents/skills/`, or `~/.gemini/config/skills/`).

Options:

| Flag | Default | |
|---|---|---|
| `--resolution WxH` | `1280x800` | Size of the virtual screen; `launch` can override it per app, `set_resolution` and the viewer's Fit change it for a running app |
| `--listen ADDR` | `127.0.0.1:7878` | Address for MCP (`/mcp`) and the viewer (`/view`) |
| `--token-file PATH` | `~/.local/share/wayai/token` | The token clients must present; created (mode 0600) on first start |
| `--no-auth` | | Do not ask for the token; requests from pages of another origin are still refused |
| `--print-url` | | Print the viewer address with the token for these options, and exit |
| `--renderer auto\|gpu\|software` | `auto` | GLES on a GPU, or Pixman on the CPU |
| `--render-node PATH` | | Pick a GPU, e.g. `/dev/dri/renderD128` |
| `--no-xwayland` | | Wayland apps only |
| `--no-a11y` | | Do not run the private accessibility bus |
| `--no-drive` | | Do not let a person drive apps from the viewer |
| `--ocr-lang LANG` | `eng` | Tesseract language for finding text by OCR |
| `--goldens DIR` | `~/.local/share/wayai/goldens` | Where golden screenshots are kept |
| `--recordings DIR` | `~/.local/share/wayai/recordings` | Where session recordings are kept |
| `--record NAME` | | Record the session from the start |
| `--replay NAME` | | Replay a recording in a fresh session, print the report, exit 1 on failure |
| `--max-sessions N` | `8` | Maximum number of concurrent compositor sessions |
| `--session-timeout SECS` | `1800` | Close sessions idle for this many seconds (`0` disables idle cleanup) |

`RUST_LOG` controls logging (default `info`, to stderr).

## MCP tools

The compositor runs one agent gesture at a time, even across connections to the same
session. Starting Drive interrupts the current gesture, cancels queued gestures and
refuses new agent input until control returns. A change of window or output size also
interrupts gestures. Check the screen before continuing: part of an interrupted action
may already have reached the app.

Input actions and `launch`, `switch_to`, `restart`, `kill`, `set_resolution` accept
`screenshot_ms`. For example, `click` with `{"x":100,"y":50,"screenshot_ms":200}` returns
a full-size PNG 200 ms after the click completes. Use `"screenshot_ms":[0,150,500]` for
a short time-lapse: 1–5 increasing offsets from completion, each 0–5000 ms. Frames are
labelled with actual elapsed time. These previews are returned inline; use `screenshot`
for a replay checkpoint.

| Tool | |
|---|---|
| `launch`, `list_apps`, `switch_to`, `kill`, `restart`, `logs` | Start apps and manage the app stack; read an app's stdout/stderr, including after a crash |
| `set_resolution` | Give a running app (`app`, default the visible one) a new screen size (`resolution: "WxH"`, even sides, 320x200 to 3840x2160); its windows are resized as if launched at it, and the screen follows at once if it is visible. Returns the app |
| `screenshot` | The screen, optionally scaled or cropped |
| `click`, `double_click`, `drag`, `scroll`, `move` | Pointer input at screen pixels |
| `find_text`, `click_text` | Find or click UI by its text ("Save", "File") through the accessibility tree, OCR as fallback |
| `tap`, `swipe`, `pinch` | Touch gestures, multi-touch included (e.g. for the Android emulator) |
| `type_text`, `key` | Keyboard input, including text outside the US layout |
| `wait`, `wait_for_change`, `wait_until_settled` | Pause, wait until the screen changes, or until it stops changing |
| `frame_stats` | An app's frame rate, jank and time to first frame |
| `save_golden`, `assert_screen`, `list_goldens` | Visual assertions: compare the screen (or a region) with a saved golden screenshot |
| `start_recording`, `stop_recording`, `list_recordings`, `replay` | Record a session (screen + timeline of actions and annotations; auto-stops after 2 min by default via `max_duration_secs`), watch it at `/view/recordings`, replay it as a regression test |
| `annotations`, `reply_annotation` | Read what the person drew in the viewer, answer and resolve it |

### Recording and replay

Recordings order tool calls by dispatch time and include viewer resolution changes.
Each successful `screenshot` saves a full-size, cursor-free checkpoint from that same
frame, before annotations, cropping or scaling. Replay skips rejected actions, reruns
every `assert_screen` (including previously failed assertions), and reports missing
checkpoints as failures. Start recording before launching apps: replay refuses to act on
an app ID it cannot match to a replayed launch.

The viewer can play a recording in progress. Replay requires a finished recording and
checks the event log before stopping any running apps. New recordings store an event
count so replay can also detect missing whole lines.

Recordings mark when someone drove, but omit their mouse and keyboard events. A replay
cannot reproduce those interactions.

## Layout

```
crates/
  wayai-core/        shared types: commands, geometry, screenshots, annotations, session ids
  wayai-sessions/    multi-session registry, per-session lifecycle and idle reaper
  wayai-compositor/  smithay compositor: rendering, input injection, app stack, Xwayland
  wayai-mcp/         MCP server (streamable HTTP), with tool implementations in src/server/
  wayai-viewer/      viewer routes, embedded HTML, CSS and JavaScript in assets/, recording player
  wayai-access/      who may use the HTTP listener: the token and the same-origin rule
  wayai-record/      session recording on disk
  wayai/             the binary
test-client/         Wayland and X11 test clients for the end-to-end tests
```

Design notes, invariants and code rules are in [CLAUDE.md](CLAUDE.md); the full spec is in
`docs/`.

## Tests

```sh
cargo test                          # software renderer
WAYAI_TEST_RENDERER=gpu cargo test  # the same suite on the GPU
```

The end-to-end tests start a real compositor and real client processes and check screenshot
pixels and the input the clients received.

The optional browser test uses `uv`, Playwright and a local `chromium` executable.
It starts its own authenticated loopback server and exercises desktop and mobile layouts:

```sh
cargo test -p test-client --test sessions browser_viewer_controls -- --ignored
```

## CI and releases

[GitHub Actions](https://github.com/elketron/wayai/actions/workflows/ci.yml) runs formatting,
Clippy and the workspace tests on pull requests and pushes to `main`. Pushes to `main` and
manual runs also produce a Linux x86-64 archive, available from the run for 14 days.

To publish a [release](https://github.com/elketron/wayai/releases), set `workspace.package.version`
in `Cargo.toml`, update `Cargo.lock` with `cargo check --workspace`, and merge both into
`main`. From the resulting commit, push the matching tag (for example, `git tag v0.1.0`
then `git push origin v0.1.0`). The workflow repeats the checks, verifies the tag against
`wayai --version`, and publishes the archive and `SHA256SUMS` with generated release notes.

Download both files into the same directory, then run:

```sh
sha256sum --check SHA256SUMS
tar -xzf wayai-linux-x86_64.tar.gz
./wayai/wayai --version
```

## License

Apache-2.0, see [LICENSE](LICENSE).
