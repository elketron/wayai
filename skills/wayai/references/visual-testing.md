# Visual Assertions, Recording, Replay & Telemetry

## Visual Regression Checks (Goldens)

Goldens are persistent cursor-free PNGs stored on disk (`--goldens`, default
`~/.local/share/wayai/goldens`).

1. **Capture a baseline** once the screen is settled:
   - `save_golden(name: "login-screen")` for the whole screen, or pass `region` to capture a
     specific widget/panel.
   - Saving with an existing name replaces the golden.
2. **Verify later** with `assert_screen`:
   - `assert_screen(name: "login-screen", tolerance: 8, timeout_ms: 3000)`
   - Use `ignore: [{x, y, width, height}]` to mask clocks, blinking cursors, or dynamic counters.
   - Use `max_differing_pixels` if minor font/GPU variance is expected.
   - On mismatch, `assert_screen` returns the differing pixel count, bounding box in screen
     coordinates, and a side-by-side **golden | current | diff (red)** image.
3. **List saved baselines** with `list_goldens()`.

## Recording & Replay

Recordings capture changed frames (5 fps JPEG), every MCP tool call, human annotations, and
cursor-free screenshot checkpoints.

1. **Start recording:**
   `start_recording(name: "checkout-flow")`
   - **Auto-stop safety cap:** recordings automatically stop and finalize after **120 seconds
     (2 minutes)** by default so a forgotten recording cannot fill disk. Pass
     `max_duration_secs` (`1..=3600`) to customize the limit.
2. **Run your workflow** — every `screenshot()` you take during the recording saves a
   cursor-free checkpoint that replay will verify later.
   - Prefer `click_text` over raw `click` during recorded flows: replays re-find elements by
     text, so recordings survive minor layout shifts.
3. **Stop recording:**
   `stop_recording()`
   - If the recording already hit its `max_duration_secs` limit, `stop_recording()` still
     returns the finalized summary and viewer URL (`/view/recordings/<name>`).
4. **Replay as a regression test:**
   - Over MCP: `replay(name: "checkout-flow", kill_running: true, tolerance: 8, checkpoint_timeout_ms: 5000)`
     (requires an empty screen, or pass `kill_running: true` to clear running apps first).
   - In CI / CLI: `wayai --replay checkout-flow` runs in a fresh compositor and exits `0` on
     pass, `1` on failure.

## Frame Telemetry & Performance

- `frame_stats()` (defaults to the visible app, or pass `id`) reports:
  - `fps` and frame count over the recent window
  - median frame interval
  - `jank` count and longest stall (idle gaps > 1 s are excluded)
  - `time_to_first_frame` from `launch`
- Pair `wait_until_settled(quiet_ms, min_changed_pixels, timeout_ms)` with `frame_stats()` to
  verify both visual completion and rendering smoothness during animations or scrolling.
