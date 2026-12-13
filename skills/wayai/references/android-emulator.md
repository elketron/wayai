# Running the Android Emulator & Android Studio in wayai

## Launching the Android Emulator

1. **Use a portrait resolution** matching the phone's aspect ratio so the device fills the
   output cleanly and touches map 1:1 without wasted margins:

   ```json
   {
     "command": "emulator",
     "args": ["-avd", "Medium_Phone"],
     "resolution": "450x1000"
   }
   ```

   Adjust the aspect ratio for foldables/tablets (e.g. `1000x900` unfolded).

2. **AVD discovery (`XDG_CONFIG_HOME` pitfall):**
   Android tooling looks in `$XDG_CONFIG_HOME/.android/avd` when `XDG_CONFIG_HOME` is set,
   instead of `~/.android/avd`. If `emulator -list-avds` or Android Studio's Device Manager
   shows no AVDs, pass `ANDROID_USER_HOME` explicitly in `launch.env`:

   ```json
   {
     "env": {
       "ANDROID_USER_HOME": "/home/<user>/.android",
       "ANDROID_SDK_ROOT": "/home/<user>/Android/Sdk"
     }
   }
   ```

3. **Keep a booted emulator across reconnects:**
   Connect to a named session (`/mcp?session=android`) so the emulator stays running if your
   MCP connection restarts.

4. **Wait for boot:**
   - Use `background: true` if you want to keep working in another app while Android boots,
     then `switch_to(id)` once ready.
   - Or wait with `wait_for_change` / `wait_until_settled` (or `adb wait-for-device` in a
     shell) and check `screenshot()`.
   - If the previous run was killed abruptly, the emulator may open a crash-report dialog
     (`title: "Android Emulator"`) before booting — click **"Don't send"** (e.g.
     `click_text(text: "Don't send")`) to proceed.

## Interacting with Android

- **Prefer touch tools over mouse clicks:** the Android emulator handles wayai's `wl_touch`
  events as real multi-touch:
  - `tap(x, y)` to tap icons, buttons, and fields.
  - `swipe(from_x, from_y, to_x, to_y, duration_ms)` to scroll lists, open the app drawer
    (swipe up from bottom), pull down notifications (swipe down from top), or navigate back
    (edge swipe). Short `duration_ms` (~150–250 ms) flings; longer (~500 ms) drags gently.
  - `pinch(x, y, from_distance, to_distance, duration_ms)` to zoom in (`to_distance > from_distance`)
    or zoom out on maps/images.
- **Finding UI text:** the Android emulator does not expose guest UI on the host AT-SPI bus,
  so `find_text` and `click_text` automatically fall back to OCR. Pass `source: "ocr"` to skip
  the AT-SPI probe if you want faster lookups.
- **Typing text:** focus an input field with `tap`, then use `type_text` and `key("Return")` /
  `key("BackSpace")`.
- **Combine with `adb`:** use `adb install`, `adb logcat`, `adb shell am start`, and
  `adb shell input keyevent` alongside wayai's visual inspection and touch gestures for fast
  build-install-verify loops.
