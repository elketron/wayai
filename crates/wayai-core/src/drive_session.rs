use std::sync::Arc;

use crate::DriveControl;

/// One viewer's Drive mode, from the moment it turned on until this is dropped (it turned
/// off or the viewer disconnected). Created by [`DriveControl::start`].
#[derive(Debug)]
pub struct DriveSession {
    control: Arc<DriveControl>,
}

impl DriveSession {
    pub(crate) fn new(control: Arc<DriveControl>) -> Self {
        Self { control }
    }

    /// Records that the person sent input, so the agent is told afterwards.
    pub fn note_input(&self) {
        self.control.mark_drove();
    }
}

impl Drop for DriveSession {
    fn drop(&mut self) {
        self.control.end_one();
    }
}
