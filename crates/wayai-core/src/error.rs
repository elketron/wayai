use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ResolutionError {
    #[error("resolution must look like WIDTHxHEIGHT, e.g. 1280x800; got {0:?}")]
    Malformed(String),
    #[error("resolution {width}x{height} is out of range; each side must be 1..={max}")]
    OutOfRange { width: u32, height: u32, max: u32 },
    #[error(
        "{width}x{height} cannot be given to a running app; use even sides from {min_w}x{min_h} \
         up to {max_w}x{max_h}, e.g. 1920x1080",
        min_w = crate::RuntimeResolution::MIN_WIDTH,
        min_h = crate::RuntimeResolution::MIN_HEIGHT,
        max_w = crate::RuntimeResolution::MAX_WIDTH,
        max_h = crate::RuntimeResolution::MAX_HEIGHT
    )]
    NotForRunningApp { width: u32, height: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ScreenshotError {
    #[error("screenshot of {width}x{height} needs {expected} RGBA bytes, got {actual}")]
    WrongLength {
        width: u32,
        height: u32,
        expected: usize,
        actual: usize,
    },
    #[error(
        "region {region} does not fit in the {width}x{height} output; \
         it must lie entirely within 0..{width} by 0..{height}"
    )]
    RegionOutside {
        region: crate::Region,
        width: u32,
        height: u32,
    },
    #[error("cannot compare a {actual} screenshot with a {expected} one")]
    SizeMismatch {
        expected: crate::Resolution,
        actual: crate::Resolution,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NameError {
    #[error(
        "{kind} name {name:?} must be 1 to {max} characters",
        max = crate::file_name::MAX_LEN
    )]
    Length { kind: &'static str, name: String },
    #[error("{kind} name {name:?} must not start with '.'")]
    LeadingDot { kind: &'static str, name: String },
    #[error("{kind} name {name:?} may only use letters, digits, '-', '_' and '.'")]
    Characters { kind: &'static str, name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Error)]
pub enum ScaleError {
    #[error("scale {0} is out of range; use a value from {min} to 1.0", min = crate::Scale::MIN)]
    OutOfRange(f64),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum KeyComboError {
    #[error("key combo is empty; expected something like \"ctrl+s\" or \"Return\"")]
    Empty,
    #[error("key combo {0:?} has an empty part; separate keys with a single '+'")]
    EmptyPart(String),
    #[error("unknown modifier {0:?}; use ctrl, shift, alt or super")]
    UnknownModifier(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CommandError {
    #[error("the compositor has stopped; restart wayai")]
    CompositorStopped,
    #[error("rendering failed: {0}")]
    Render(String),
    #[error(
        "point ({x}, {y}) is outside the {width}x{height} output; \
         use coordinates from 0 to {max_x}, 0 to {max_y}",
        max_x = width.saturating_sub(1),
        max_y = height.saturating_sub(1)
    )]
    PointOutsideOutput {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    #[error("unknown key {0:?}; use an xkb key name such as Return, Escape, Tab, F5, Left or a")]
    UnknownKey(String),
    #[error("cannot type {0:?}: these characters have no key; nothing was typed")]
    UntypableText(String),
    #[error("could not switch the keyboard layout: {0}")]
    Keymap(String),
    #[error(
        "no app with id {0}; list_apps shows running apps, and logs stay readable for \
         the 16 most recently exited ones"
    )]
    UnknownApp(crate::AppId),
    #[error("could not start {command:?}: {reason}")]
    SpawnFailed { command: String, reason: String },
    #[error("app {0} is not running; restart it first")]
    AppNotRunning(crate::AppId),
    #[error("app {0} has no window yet; wait for it to open one, then switch again")]
    AppHasNoWindow(crate::AppId),
    #[error("{max} apps are already running; kill one before launching another")]
    TooManyApps { max: usize },
    #[error("no app is visible; launch one, or pass an app id")]
    NoVisibleApp,
    #[error(
        "a person is driving the app from the viewer and has the controls, so your input was \
         not sent. Do not retry in a loop: use `wait`, `wait_for_change` or \
         `wait_until_settled` until they are done (screenshots still work)"
    )]
    PersonHasControls,
    #[error("viewer input requires an active Drive session")]
    DriveInactive,
    #[error(
        "the visible window or screen size changed during input; check the screen before continuing"
    )]
    ScreenChanged,
    #[error("input interrupted by Drive; part of the gesture may have reached the app")]
    InputInterrupted,
    #[error("could not schedule input: {0}")]
    InputSchedule(String),
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AnnotationError {
    #[error(
        "annotation batch {0} is not in the history (up to {max} are kept); call \
         `annotations` with history to see the ids",
        max = crate::AnnotationStore::HISTORY
    )]
    UnknownBatch(u32),
    #[error("give a message, resolve: true, or both")]
    NothingToDo,
    #[error("the reply is empty; write a message for the user")]
    EmptyMessage,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TouchError {
    #[error("a touch gesture needs at least one finger")]
    NoFingers,
    #[error("{count} fingers is too many; use at most {max}")]
    TooManyFingers { count: usize, max: usize },
    #[error("a {ms} ms gesture is too long; use at most {max_ms} ms")]
    TooLong { ms: u128, max_ms: u128 },
    #[error(
        "a pinch {distance} pixels wide around x={x} would reach past the left edge; move \
         the center right or pinch less"
    )]
    PinchOffScreen { x: u32, distance: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SessionError {
    #[error("{0}")]
    InvalidName(#[from] NameError),
    #[error(
        "at most {max} sessions may run at once; close an existing session in the viewer \
         or wait for an idle one to expire"
    )]
    TooManySessions { max: usize },
    #[error("no active session named {0:?}")]
    NotFound(crate::SessionId),
    #[error("could not start a compositor for the session: {0}")]
    StartFailed(String),
    #[error("session {0:?} was closed; reconnect to start a new session")]
    Closed(crate::SessionId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PhysicalKeyError {
    #[error("key code {0} is not one a keyboard can send; use 1..={max}", max = crate::PhysicalKey::MAX_EVDEV)]
    OutOfRange(u16),
}
