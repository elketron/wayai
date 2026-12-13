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
  (boxes, arrows, comments) the agent reads and replies to.

It runs headless as a normal user process, rendering on the GPU when one is available.

## Running

Requires Linux, a Rust toolchain (pinned in `rust-toolchain.toml`), and Xwayland for X11 apps.

```sh
cargo run --release -p wayai
```

Then point one or more MCP clients at it, e.g. Claude Code:

```sh
claude mcp add --transport http wayai http://127.0.0.1:7878/mcp
# or attach to a named session that persists across reconnects:
claude mcp add --transport http wayai-android "http://127.0.0.1:7878/mcp?session=android"
```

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
| `--resolution WxH` | `1280x800` | Size of the virtual screen; `launch` can override it per app |
| `--listen ADDR` | `127.0.0.1:7878` | Address for MCP (`/mcp`) and the viewer (`/view`) |
| `--renderer auto\|gpu\|software` | `auto` | GLES on a GPU, or Pixman on the CPU |
| `--render-node PATH` | | Pick a GPU, e.g. `/dev/dri/renderD128` |
| `--no-xwayland` | | Wayland apps only |
| `--no-a11y` | | Do not run the private accessibility bus |
| `--ocr-lang LANG` | `eng` | Tesseract language for finding text by OCR |
| `--goldens DIR` | `~/.local/share/wayai/goldens` | Where golden screenshots are kept |
| `--recordings DIR` | `~/.local/share/wayai/recordings` | Where session recordings are kept |
| `--record NAME` | | Record the session from the start |
| `--replay NAME` | | Replay a recording in a fresh session, print the report, exit 1 on failure |
| `--max-sessions N` | `8` | Maximum number of concurrent compositor sessions |
| `--session-timeout SECS` | `1800` | Close sessions idle for this many seconds (`0` disables idle cleanup) |

`RUST_LOG` controls logging (default `info`, to stderr).

## MCP tools

| Tool | |
|---|---|
| `launch`, `list_apps`, `switch_to`, `kill`, `restart`, `logs` | Start apps and manage the app stack; read an app's stdout/stderr, including after a crash |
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

## Layout

```
crates/
  wayai-core/        shared types: commands, geometry, screenshots, annotations, session ids
  wayai-sessions/    multi-session registry, per-session lifecycle and idle reaper
  wayai-compositor/  smithay compositor: rendering, input injection, app stack, Xwayland
  wayai-mcp/         MCP server (streamable HTTP)
  wayai-viewer/      browser viewer, annotation endpoints and recording player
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

## License

Apache-2.0, see [LICENSE](LICENSE).
