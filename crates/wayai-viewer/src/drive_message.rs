//! What the viewer page sends over the WebSocket while a person drives, as JSON text
//! messages tagged by `t`:
//!
//! - `{"t":"drive","on":true}` requests exclusive Drive. The server replies with the
//!   same message and the granted state. Send `on:false` to release it.
//! - `{"t":"pin","frame":42}` holds a frame while editing marks; zero unpins it.
//! - `{"t":"lock_size","locked":true}` prevents viewer resizes until unlocked.
//! - `{"t":"move","x":10,"y":20}`: the pointer is at that output pixel.
//! - `{"t":"button","button":"left","down":true}`: `left`, `middle` or `right`.
//! - `{"t":"wheel","dx":0,"dy":1}`: wheel steps, positive `dy` scrolls down.
//! - `{"t":"key","code":"KeyA","down":true}`: a browser `KeyboardEvent.code`.
//! - `{"t":"release"}`: release every key and button this connection holds.
//! - `{"t":"resize","frame":42,"width":1920,"height":1080}`: fit the app shown in that
//!   frame if it is still visible and the size is unlocked. Only the driver may resize
//!   while driving. Sizes use even device pixels within [`wayai_core::RuntimeResolution`]'s
//!   bounds. `--no-drive` disables viewer resizing.

use serde::Deserialize;
use wayai_core::{MouseButton, PersonInput, ScreenPoint};

use crate::browser_key;

/// Most wheel steps one message may scroll, so a bad page cannot spin an app.
const MAX_WHEEL_STEPS: i32 = 20;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum DriveMessage {
    /// Keep a frozen frame available to the annotation endpoint; zero releases it.
    Pin {
        frame: u64,
    },
    LockSize {
        locked: bool,
    },
    Drive {
        on: bool,
    },
    Move {
        x: u32,
        y: u32,
    },
    Button {
        button: ButtonName,
        down: bool,
    },
    Wheel {
        dx: i32,
        dy: i32,
    },
    Key {
        code: String,
        down: bool,
    },
    Release,
    Resize {
        width: u32,
        height: u32,
        /// Older embedded viewers omit this and target the visible app.
        frame: Option<u64>,
    },
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ButtonName {
    Left,
    Middle,
    Right,
}

impl DriveMessage {
    /// Parses a text message from the page.
    ///
    /// # Errors
    /// The text is not one of the messages above.
    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// The input event this message stands for, if it is one and the app can take it:
    /// `None` for Drive on/off, release and resize, and for keys the compositor has no code
    /// for.
    pub fn input(&self) -> Option<PersonInput> {
        match self {
            Self::Move { x, y } => Some(PersonInput::Move {
                to: ScreenPoint::new(*x, *y),
            }),
            Self::Button { button, down } => Some(PersonInput::Button {
                button: mouse_button(*button),
                pressed: *down,
            }),
            Self::Wheel { dx, dy } => Some(PersonInput::Wheel {
                dx: (*dx).clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS),
                dy: (*dy).clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS),
            }),
            Self::Key { code, down } => Some(PersonInput::Key {
                key: browser_key::physical_key(code)?,
                pressed: *down,
            }),
            Self::LockSize { .. }
            | Self::Pin { .. }
            | Self::Drive { .. }
            | Self::Release
            | Self::Resize { .. } => None,
        }
    }
}

fn mouse_button(name: ButtonName) -> MouseButton {
    match name {
        ButtonName::Left => MouseButton::Left,
        ButtonName::Middle => MouseButton::Middle,
        ButtonName::Right => MouseButton::Right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wayai_core::PhysicalKey;

    fn input(text: &str) -> Option<PersonInput> {
        DriveMessage::parse(text).unwrap().input()
    }

    #[test]
    fn parses_every_message() {
        assert_eq!(
            DriveMessage::parse(r#"{"t":"drive","on":true}"#).unwrap(),
            DriveMessage::Drive { on: true }
        );
        assert_eq!(
            DriveMessage::parse(r#"{"t":"release"}"#).unwrap(),
            DriveMessage::Release
        );
        assert_eq!(
            DriveMessage::parse(r#"{"t":"resize","width":1876,"height":1222}"#).unwrap(),
            DriveMessage::Resize {
                width: 1876,
                height: 1222,
                frame: None
            }
        );
        assert_eq!(
            input(r#"{"t":"move","x":10,"y":20}"#),
            Some(PersonInput::Move {
                to: ScreenPoint::new(10, 20)
            })
        );
        assert_eq!(
            input(r#"{"t":"button","button":"right","down":false}"#),
            Some(PersonInput::Button {
                button: MouseButton::Right,
                pressed: false
            })
        );
        assert_eq!(
            input(r#"{"t":"key","code":"KeyA","down":true}"#),
            Some(PersonInput::Key {
                key: PhysicalKey::new(30).unwrap(),
                pressed: true
            })
        );
    }

    #[test]
    fn wheel_steps_are_limited() {
        assert_eq!(
            input(r#"{"t":"wheel","dx":-500,"dy":3}"#),
            Some(PersonInput::Wheel { dx: -20, dy: 3 })
        );
    }

    #[test]
    fn control_messages_and_unknown_keys_are_not_input() {
        assert_eq!(input(r#"{"t":"drive","on":false}"#), None);
        assert_eq!(input(r#"{"t":"release"}"#), None);
        assert_eq!(input(r#"{"t":"resize","width":800,"height":600}"#), None);
        assert_eq!(input(r#"{"t":"key","code":"MediaStop","down":true}"#), None);
    }

    #[test]
    fn rejects_malformed_messages() {
        for text in [
            "",
            "not json",
            r#"{"t":"fly"}"#,
            r#"{"t":"move","x":-1,"y":0}"#,
            r#"{"t":"move","x":1}"#,
            r#"{"t":"button","button":"back","down":true}"#,
            r#"{"x":1,"y":2}"#,
            r#"{"t":"resize","width":800}"#,
            r#"{"t":"resize","width":-800,"height":600}"#,
            r#"{"t":"resize","width":"800","height":600}"#,
        ] {
            assert!(DriveMessage::parse(text).is_err(), "{text}");
        }
    }
}
