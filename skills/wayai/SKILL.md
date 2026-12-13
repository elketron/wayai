---
name: wayai
description: >-
  Drive Linux desktop apps (Wayland and X11) and the Android emulator visually through the
  wayai MCP server. Use when launching, inspecting, interacting with, debugging, recording,
  or visually testing GUI applications inside wayai.
---

# Operating GUI Apps with wayai

wayai gives you an isolated headless Wayland compositor (with Xwayland for X11 apps). It
enforces a simple, deterministic screen:

- **One visible window at a time**, filling the entire virtual output. No window overlap or
  focus puzzles.
- **1:1 coordinates**: a pixel `(x, y)` in a full-size (`scale: 1.0`) screenshot is the exact
  coordinate to pass to `click`, `tap`, `drag`, `scroll`, or `move`. Origin is top-left.
- **Isolated input**: your pointer, touch, and keyboard exist only inside wayai and never
  touch the host machine.

## Core Interaction Loop

Follow this loop instead of guessing delays or coordinates:

1. **Launch** the app with `launch(command, args, env, cwd, resolution, background)`.
   - Pass `resolution` (e.g. `"450x1000"` for a portrait phone app) if the app needs a
     non-default screen size; wayai switches output resolution automatically when that app is
     visible.
   - Pass `background: true` for slow starters you want to keep behind the current app until
     `switch_to(id)`.
2. **Wait for stability** using `wait_until_settled()` (cheap: watches app frame commits) or
   `wait_for_change()` rather than fixed `wait(ms)` sleeps.
3. **Inspect** with `screenshot()` (full size by default; use `region` to zoom into dense UI
   or `scale` for overview).
4. **Act** — prefer semantic tools first, fall back to coordinates:
   - `click_text(text)` / `find_text(text, role)` locates labels via the private AT-SPI
     accessibility tree and falls back to OCR automatically. Use `index` or `role` when
     multiple matches exist.
   - `click`, `double_click`, `drag`, `scroll`, `move` for desktop pointer actions.
   - `type_text(text)` (supports `\n`, `\t`, and non-US Unicode characters) and `key(key)`
     (xkb names with modifiers, e.g. `"Return"`, `"Escape"`, `"ctrl+s"`, `"alt+F4"`).
   - `tap`, `swipe`, `pinch` for touch-first apps such as the Android emulator.
5. **Verify** with `wait_until_settled()` and another `screenshot()`.

## Managing Multiple Apps

- `launch` stacks the new app on top of running apps without killing them.
- `list_apps` shows running apps (oldest first), which one is `visible`, its `title`, and
  `window_size`.
- `switch_to(id)` brings a background or covered app to the front.
- `restart(id)` stops and relaunches an app with the same `id` and fresh logs.
- `kill(id)` terminates an app and its child processes; the window below becomes visible again.
- `logs(id, lines)` reads an app's stdout, stderr, and exit status — kept even after crashes
  (for the 16 most recent exits). Always check `logs` if an app exits unexpectedly or never
  opens a window.

## Sessions & Connecting

Every MCP client connecting to `/mcp` gets its own isolated Wayland compositor:

- **Ephemeral session** (`/mcp`): starts a fresh compositor on connect and shuts it down when
  the MCP connection closes.
- **Named persistent session** (`/mcp?session=NAME` or header `X-Wayai-Session: NAME`):
  creates or reattaches to a named compositor that stays alive across disconnects (until idle
  timeout or closed in the viewer). Ideal for slow-booting apps like the Android emulator.
- Your `initialize` instructions include your session id and viewer URL (`/view/sessions/<id>`).

## Collaborating via Viewer Annotations

A human can watch your session live at `/view` and draw markup (pen, arrow, box, highlight,
comment) on a frozen frame.

- Whenever a tool result notes unread annotation batches, call `annotations()` to inspect them
  (returns structured JSON plus the annotated frame).
- Regular `screenshot()` calls also draw unread markup in red (pass `annotations: false` for a
  clean frame).
- After addressing a batch (or if you need clarification), respond with
  `reply_annotation(id, message, resolve: true)`.

## Common Pitfalls

- **Coordinates on cropped/scaled screenshots:** if you pass `region` or `scale < 1.0`,
  remember to convert back before clicking (divide by `scale`, then add `(region.x, region.y)`).
  The screenshot text note prints the exact offset/scale formula.
- **Popups and menus:** `Escape` or clicking outside dismisses grabbed menus; `click_text`
  automatically prefers items inside an open popup over background labels.
- **Animation preventing settle:** if `wait_until_settled` times out on a spinner or blinking
  cursor, raise `min_changed_pixels` or take a `screenshot()` directly.
- **Leftover processes:** `kill` cleans up the app's whole process group; avoid leaving unused
  heavy apps running across tasks.

## Specialized Guides

Load these references only when needed:

- **Android emulator & Android Studio:** [references/android-emulator.md](./references/android-emulator.md)
- **Visual assertions, recording, replay & frame telemetry:** [references/visual-testing.md](./references/visual-testing.md)
