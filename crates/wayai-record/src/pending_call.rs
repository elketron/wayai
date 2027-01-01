use std::time::Instant;

use crate::{Recorder, TimelineEvent};

/// A tool's position in a specific recording, allocated before it runs.
pub struct PendingCall {
    pub(crate) recorder: Recorder,
    pub(crate) run: u64,
    pub(crate) sequence: usize,
    pub(crate) started: Instant,
    pub(crate) finished: bool,
}

impl PendingCall {
    pub fn finish(mut self, success: bool, output: &str, png: Option<&[u8]>) {
        self.finished = true;
        self.recorder.complete_call(&self, success, output, png);
    }

    pub(crate) fn update(
        &self,
        event: &mut TimelineEvent,
        success: bool,
        output: String,
        path: Option<String>,
    ) {
        if let TimelineEvent::ToolCall {
            duration_ms,
            ok,
            result,
            checkpoint,
            ..
        } = event
        {
            *duration_ms = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
            *ok = success;
            *result = output;
            *checkpoint = path;
        }
    }
}

impl Drop for PendingCall {
    fn drop(&mut self) {
        if !self.finished {
            self.recorder
                .complete_call(self, false, "Call interrupted", None);
        }
    }
}
