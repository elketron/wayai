use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::{DriveSession, Resolution};

/// Who has the controls: the person in the viewer or the agent. They share one pointer and
/// keyboard, so only one viewer can drive at a time. The compositor grants control and
/// refuses agent input until the viewer releases its session. The MCP server tells the
/// agent when the person has finished driving.
///
/// Fit uses the same permission and can run without taking control. A resize interrupts
/// gestures in the old coordinate system. The agent learns the new size on its next result.
#[derive(Debug)]
pub struct DriveControl {
    enabled: bool,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    driving: bool,
    /// The person sent input and the agent has not been told yet.
    unannounced: bool,
    /// The size the person last resized the screen to, until the agent has been told.
    resized: Option<Resolution>,
    /// Blocks Fit requests from every viewer of this session.
    size_locked: bool,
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

    /// Acquires Drive for one viewer, unless it is disabled or already taken.
    /// Viewers request this through `Command::BeginDrive` to interrupt agent input.
    #[must_use]
    pub fn start(self: &Arc<Self>) -> Option<DriveSession> {
        if !self.enabled {
            return None;
        }
        let mut state = self.lock();
        if state.driving {
            return None;
        }
        state.driving = true;
        Some(DriveSession::new(Arc::clone(self)))
    }

    /// Whether any viewer has Drive on.
    #[must_use]
    pub fn is_driven(&self) -> bool {
        self.lock().driving
    }

    /// True once after the person has driven and stopped: the agent should
    /// look at the screen again. Never true while someone still drives.
    pub fn take_notice(&self) -> bool {
        let mut state = self.lock();
        let due = !state.driving && state.unannounced;
        if due {
            state.unannounced = false;
        }
        due
    }

    /// Records that a viewer resized the screen to `size`, so the agent is told.
    pub fn note_resize(&self, size: Resolution) {
        self.lock().resized = Some(size);
    }

    #[must_use]
    pub fn size_locked(&self) -> bool {
        self.lock().size_locked
    }

    /// While a driver owns the seat, only that viewer can change the lock.
    pub fn lock_size(&self, locked: bool, driving: bool) {
        let mut state = self.lock();
        if self.enabled && (!state.driving || driving) {
            state.size_locked = locked;
        }
    }

    #[must_use]
    pub fn can_resize(&self, driving: bool) -> bool {
        let state = self.lock();
        self.enabled && !state.size_locked && (!state.driving || driving)
    }

    /// The size a viewer resized the screen to since the agent was last told, once.
    pub fn take_resize_notice(&self) -> Option<Resolution> {
        self.lock().resized.take()
    }

    pub(crate) fn mark_drove(&self) {
        self.lock().unannounced = true;
    }

    pub(crate) fn end(&self) {
        self.lock().driving = false;
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // The flags stay valid if a holder panicked; keep using them.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_driver_at_a_time_and_one_notice_after_driving() {
        let control = Arc::new(DriveControl::new(true));
        let first = control.start().unwrap();
        assert!(control.start().is_none());
        first.note_input();
        assert!(control.is_driven());
        assert!(!control.take_notice(), "not while someone drives");

        drop(first);
        assert!(!control.is_driven());
        let second = control.start().unwrap();
        assert!(!control.take_notice(), "another driver took over");
        drop(second);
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
