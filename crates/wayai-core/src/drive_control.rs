use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{DriveSession, Resolution};

/// Who has the controls: the person in the viewer or the agent. They share one pointer and
/// keyboard, so while any viewer drives, the agent's input is refused. Shared by the viewer
/// (which starts sessions) and the MCP server (which refuses input and, once the person is
/// done, tells the agent that they drove).
///
/// It also carries the other thing the person can do to the screen with the same right:
/// resize it from the viewer (Fit). That is not input and never refuses the agent's, but the
/// agent is told the new size once, on its next tool result.
#[derive(Debug)]
pub struct DriveControl {
    enabled: bool,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Viewers with Drive on.
    drivers: usize,
    /// The person sent input and the agent has not been told yet.
    unannounced: bool,
    /// The size the person last resized the screen to, until the agent has been told.
    resized: Option<Resolution>,
}

impl DriveControl {
    /// With `enabled` false, Drive can never start.
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            state: Mutex::default(),
        }
    }

    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Starts a viewer's Drive mode; `None` if Drive is disabled.
    #[must_use]
    pub fn start(self: &Arc<Self>) -> Option<DriveSession> {
        if !self.enabled {
            return None;
        }
        self.lock().drivers += 1;
        Some(DriveSession::new(Arc::clone(self)))
    }

    /// Whether any viewer has Drive on.
    #[must_use]
    pub fn is_driven(&self) -> bool {
        self.lock().drivers > 0
    }

    /// True once after the person has driven and everyone has stopped: the agent should
    /// look at the screen again. Never true while someone still drives.
    pub fn take_notice(&self) -> bool {
        let mut state = self.lock();
        let due = state.drivers == 0 && state.unannounced;
        if due {
            state.unannounced = false;
        }
        due
    }

    /// Records that a viewer resized the screen to `size`, so the agent is told.
    pub fn note_resize(&self, size: Resolution) {
        self.lock().resized = Some(size);
    }

    /// The size a viewer resized the screen to since the agent was last told, once.
    pub fn take_resize_notice(&self) -> Option<Resolution> {
        self.lock().resized.take()
    }

    pub(crate) fn mark_drove(&self) {
        self.lock().unannounced = true;
    }

    pub(crate) fn end_one(&self) {
        let mut state = self.lock();
        state.drivers = state.drivers.saturating_sub(1);
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // The counters stay valid if a holder panicked; keep using them.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_comes_once_after_the_last_driver_stops() {
        let control = Arc::new(DriveControl::new(true));
        let first = control.start().unwrap();
        let second = control.start().unwrap();
        first.note_input();
        assert!(control.is_driven());
        assert!(!control.take_notice(), "not while someone drives");

        drop(first);
        assert!(control.is_driven());
        drop(second);

        assert!(!control.is_driven());
        assert!(control.take_notice());
        assert!(!control.take_notice(), "only once");
    }

    #[test]
    fn driving_without_input_leaves_no_notice() {
        let control = Arc::new(DriveControl::new(true));
        drop(control.start().unwrap());
        assert!(!control.take_notice());
    }

    #[test]
    fn the_latest_resize_is_announced_once_and_is_not_driving() {
        let control = Arc::new(DriveControl::new(true));
        control.note_resize(Resolution::new(800, 600).unwrap());
        control.note_resize(Resolution::new(1920, 1080).unwrap());

        assert!(!control.take_notice(), "a resize is not driving");
        assert!(!control.is_driven());
        assert_eq!(
            control.take_resize_notice(),
            Some(Resolution::new(1920, 1080).unwrap())
        );
        assert_eq!(control.take_resize_notice(), None, "only once");
    }

    #[test]
    fn a_disabled_control_never_starts() {
        let control = Arc::new(DriveControl::new(false));
        assert!(control.start().is_none());
        assert!(!control.is_driven());
        assert!(!control.is_enabled());
    }
}
