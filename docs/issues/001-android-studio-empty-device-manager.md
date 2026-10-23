# 001: Android Studio's Device Manager lists no AVDs inside wayai

- **Status:** resolved 2026-10-23. Not a wayai bug: the environment wayai was started from
  points Android tooling at a different (empty) AVD folder.
- **Found:** 2026-10-23, by launching Android Studio inside wayai to start the emulator
  from Studio's launcher
- **Fix for users:** start wayai (or the app) without `XDG_CONFIG_HOME`, or launch with
  `env -u XDG_CONFIG_HOME android-studio`, or set `ANDROID_USER_HOME=$HOME/.android`

## Symptom

Inside wayai, Welcome → More Actions → Virtual Device Manager opens a "Device Manager"
window that says "No devices connected". Neither AVD in `~/.android/avd` is listed
(`Medium_Phone`, `Pixel_10_Pro_Fold`). On the host desktop (Hyprland), the same path lists
both.

## Cause

Android's location lookup (`AndroidLocationsSingleton`) uses `$XDG_CONFIG_HOME/.android`
as the user folder when `XDG_CONFIG_HOME` is set, and `~/.android` otherwise. On this
machine `XDG_CONFIG_HOME` is a fish universal variable, so it is exported in every fish
shell but not in the desktop session that launches GUI apps (zen and alacritty don't have
it). wayai was started from fish, its apps inherit its environment, so Studio inside wayai
looked in `~/.config/.android/avd`, which exists and is empty. Studio on the host looked in
`~/.android/avd`.

Studio fails silently here: `AvdManagerConnection.getAvds` returns the AVDs of an empty
folder, and nothing is logged.

## How it was found

1. Studio's `idea.log` showed that host runs load device definitions
   (`DeviceManager - Unsupported device desktop_api37`, part of building the AVD manager)
   and wayai runs never do.
2. Disassembly showed `getAvds` returns an empty list without logging when it has no AVD
   manager or nothing to read.
3. Studio was started inside wayai with a JDWP agent (`STUDIO_VM_OPTIONS` pointing at a
   copy of `studio64.vmoptions` plus
   `-agentlib:jdwp=transport=dt_socket,server=y,suspend=n,address=127.0.0.1:5005`).
   A `jdb` breakpoint in `AvdManagerConnection.getAvds` showed a valid SDK handler at
   `~/Android/Sdk` and the AVD location `~/.config/.android/avd`.
4. Relaunching with `env -u XDG_CONFIG_HOME android-studio` lists both AVDs.

The environment comparison earlier had missed this because it compared against an
interactive shell, which has the same fish universal variable, not against the desktop
session that starts host apps.

## Found along the way (fixed)

Getting Studio this far exposed real wayai bugs, now fixed and covered by tests:

- `wl_data_device_manager`, primary selection and `wp_viewporter` were missing, and
  Studio's Wayland toolkit refused to start without them (`ff735bf`).
- xdg popups were never configured, so menus in every Wayland app stayed invisible
  (`ff735bf`).
- The pointer jumped instead of moving, so Swing menus ignored clicks (`77a837f`).
