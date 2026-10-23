# 001: Android Studio's Device Manager lists no AVDs inside wayai

- **Status:** open, parked until wayai has a non-headless viewer so a person can watch
  the session live
- **Found:** 2026-10-23, by launching Android Studio inside wayai to start the emulator
  from Studio's launcher
- **Workaround:** launch the emulator directly (`launch` with
  `~/Android/Sdk/emulator/emulator -avd Medium_Phone ...`), which works

## Symptom

Inside wayai, Welcome → More Actions → Virtual Device Manager opens a "Device Manager"
window that says "No devices connected". Neither AVD in `~/.android/avd` is listed
(`Medium_Phone`, `Pixel_10_Pro_Fold`). On the host desktop (Hyprland), the same path lists
Medium Phone and starts it. The host log shows the emulator starting about 4 s after the
Device Manager opened.

## Reproduce

```sh
cargo run -p wayai -- --listen 127.0.0.1:7979
```

Then through MCP, at the default 1280x800:

1. `launch` `{"command": "android-studio", "env": {"ANDROID_HOME": "<home>/Android/Sdk",
   "ANDROID_SDK_ROOT": "<home>/Android/Sdk"}}`. The SDK variables are optional: leaving
   them unset gives the same empty list.
2. `wait_for_change`, then wait about 12 s for the Welcome window.
3. `click` (740, 383) on "More Actions" to open the popup menu.
4. `click` (800, 440) on "Virtual Device Manager".
5. A "Device Manager" window appears and stays empty (waited 30 s+).

Same result with Studio's native Wayland toolkit (the default) and with
`_JAVA_OPTIONS=-Dawt.toolkit.name=XToolkit` (X11 through Xwayland).

## Ruled out

- **SDK location:** Studio's own setting
  (`~/.config/Google/AndroidStudio2026.2.1/options/android.sdk.path.xml`) is
  `~/Android/Sdk`. adb starts from there and connects.
- **Environment:** the running Studio process has the normal `HOME` and `XDG_CONFIG_HOME`,
  with no `ANDROID_USER_HOME`, `ANDROID_AVD_HOME` or `ANDROID_SDK_HOME`. The AVD folder and
  system images (`~/Android/Sdk/system-images/android-36`) are present.
- **Stale state:** the only lock file is `Medium_Phone.avd/multiinstance.lock` from the host
  run at 11:24, which is normal. No stray emulator processes.
- **Hung helper:** Studio's only children are `fsnotifier` and `dbus-monitor`.
- **Stuck threads:** a `jcmd <pid> Thread.print` dump shows the device provisioner
  coroutines (`AvdScannerService`, `StudioLocalEmulatorProvisionerPlugin`) suspended
  normally on their flows, not blocked.

## Evidence

- With debug categories for `com.android.tools.idea.avdmanager`, `com.android.tools.idea.avd`,
  `com.android.sdklib.deviceprovisioner` and `com.android.tools.idea.devicemanagerv2`
  (via a `STUDIO_PROPERTIES` file), `idea.log` shows
  `AvdScannerService - SDK packages changed, rescanning AVDs` when the Device Manager
  opens. After that it logs nothing about the AVDs and no errors.
- `AvdScannerService` gets the list from `AvdManagerConnection.getAvds(...)` (checked by
  disassembling it from `plugins/android/lib/android.jar`). So that call, or a filter after
  it, comes back empty inside wayai.

## Not yet known

- Whether the host Device Manager still lists the AVDs *now*. Studio was SIGTERM'd several
  times during testing, and the emulator package was updated around 11:23.
- What differs between host and wayai at the point AVDs are read or filtered. Remaining
  differences: the compositor itself, `DISPLAY` (Xwayland `:1` instead of `:0`), toolkit
  environment defaults, and the app running in its own process group with stdin from
  `/dev/null`.

## Next steps

With a viewer, so a person can watch:

1. Open Studio on the host with the same `STUDIO_PROPERTIES` debug categories, open the
   Device Manager, and save `idea.log`.
2. Do the same inside wayai and compare the two logs from the rescan onwards.
3. If the logs match, the list is filled but not shown, which points at rendering or
   event delivery. Watch the window live while it updates.

## Found along the way (fixed)

Getting Studio this far exposed real wayai bugs, now fixed and covered by tests:

- `wl_data_device_manager`, primary selection and `wp_viewporter` were missing, and
  Studio's Wayland toolkit refused to start without them (`ff735bf`).
- xdg popups were never configured, so menus in every Wayland app stayed invisible
  (`ff735bf`).
- The pointer jumped instead of moving, so Swing menus ignored clicks (`77a837f`).
