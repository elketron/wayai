use smithay::reexports::calloop::channel::Sender;
use wayai_core::AppId;

use super::process_event::{ProcessEvent, ProcessEventKind};

/// Where one run of an app's process threads report to: the event loop, tagged with the app
/// and run.
#[derive(Clone)]
pub struct Reporter {
    events: Sender<ProcessEvent>,
    app: AppId,
    run: u32,
}

impl Reporter {
    pub fn new(events: Sender<ProcessEvent>, app: AppId, run: u32) -> Self {
        Self { events, app, run }
    }

    pub fn app(&self) -> AppId {
        self.app
    }

    pub fn send(&self, kind: ProcessEventKind) {
        // The event loop is gone only when the compositor stopped; nothing left to tell.
        let _ = self.events.send(ProcessEvent {
            app: self.app,
            run: self.run,
            kind,
        });
    }
}
