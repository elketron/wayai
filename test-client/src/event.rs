//! What `test-client` reports on stdout: one JSON-encoded [`ClientEvent`] per line.
//! Positions are surface-local, which equals output pixels while the window fills the output.

use std::io::Write;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum ClientEvent {
    /// The globals the compositor offers, by interface name. Reported once at startup.
    Globals {
        interfaces: Vec<String>,
    },
    /// The test pattern was drawn at this size.
    Drew {
        width: u32,
        height: u32,
    },
    /// A popup in [`crate::pattern::POPUP`] color was drawn at this size.
    PopupDrew {
        width: u32,
        height: u32,
    },
    /// The popup got keyboard focus (it asked for a grab).
    PopupFocused,
    /// The popup went away: closed by the client on Escape, or dismissed by the compositor.
    PopupClosed {
        by_compositor: bool,
    },
    /// The `--animate` frames are all drawn.
    AnimationDone {
        frames: u32,
    },
    /// The client put text on the clipboard (`--copy`).
    Copied,
    /// The client read text from the clipboard (`--paste`).
    Pasted {
        text: String,
    },
    PointerEnter {
        x: f64,
        y: f64,
    },
    PointerMotion {
        x: f64,
        y: f64,
    },
    /// `code` is a Linux `BTN_*` code.
    Button {
        code: u32,
        pressed: bool,
        x: f64,
        y: f64,
    },
    Axis {
        dx: f64,
        dy: f64,
        dx_v120: i32,
        dy_v120: i32,
    },
    KeyboardEnter,
    /// A finger touched down; `id` tells fingers apart while they are down.
    TouchDown {
        id: i32,
        x: f64,
        y: f64,
    },
    TouchMotion {
        id: i32,
        x: f64,
        y: f64,
    },
    TouchUp {
        id: i32,
    },
    Key {
        /// Linux `KEY_*` code of the physical key, as the client received it.
        raw_code: u32,
        keysym: u32,
        utf8: Option<String>,
        pressed: bool,
    },
    Modifiers {
        ctrl: bool,
        shift: bool,
        alt: bool,
        logo: bool,
    },
    /// The client could not do what it is for, e.g. the compositor rejected its buffer.
    Error {
        message: String,
    },
}

/// Writes one event as a JSON line on stdout, the channel tests read.
pub fn emit(event: &ClientEvent) {
    let Ok(line) = serde_json::to_string(event) else {
        return;
    };
    let _ = writeln!(std::io::stdout().lock(), "{line}");
}
