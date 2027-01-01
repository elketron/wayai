use std::sync::Arc;

use tokio::time::{Duration, Instant};
use wayai_core::{
    AppId, Command, CommandSink, DriveControl, DriveSession, PersonInput, RuntimeResolution,
    request,
};
use wayai_record::Recorder;

use crate::drive_message::DriveMessage;
use crate::held_input::HeldInput;
use crate::motion_coalescer::MotionCoalescer;

/// How long pointer motion may wait to be merged with newer motion before it is sent.
const MOTION_INTERVAL: Duration = Duration::from_millis(2);

/// What one viewer connection does with the page's drive messages: starts and ends its Drive
/// mode, and forwards its input to the compositor. Ignores input unless Drive is on, and
/// everything when Drive is disabled, whatever the page sends. A resize needs only the right
/// to drive, not Drive mode.
pub struct DriveConnection {
    control: Arc<DriveControl>,
    sink: Arc<dyn CommandSink>,
    recorder: Recorder,
    session: Option<DriveSession>,
    held: HeldInput,
    motion: MotionCoalescer,
    /// Send isolated moves immediately; merge only bursts within this window.
    next_motion: Instant,
    /// The recording the timeline was already told about.
    marked: Option<wayai_core::RecordingName>,
}

impl DriveConnection {
    pub fn new(control: Arc<DriveControl>, sink: Arc<dyn CommandSink>, recorder: Recorder) -> Self {
        Self {
            control,
            sink,
            recorder,
            session: None,
            held: HeldInput::default(),
            motion: MotionCoalescer::default(),
            next_motion: Instant::now(),
            marked: None,
        }
    }

    /// When pending pointer motion must go out, if any.
    pub fn motion_due(&self) -> Option<Instant> {
        self.motion.has_pending().then_some(self.next_motion)
    }

    /// Handles one text message from the page.
    pub async fn handle(&mut self, message: &DriveMessage) {
        match *message {
            DriveMessage::LockSize { locked } => {
                self.control.lock_size(locked, self.driving());
            }
            DriveMessage::Drive { on: true } => self.begin().await,
            DriveMessage::Drive { on: false } => self.finish().await,
            DriveMessage::Release => self.release_all().await,
            _ => self.input(message).await,
        }
    }

    /// Sends the latest pointer position that was waiting to be merged.
    pub async fn flush_motion(&mut self) {
        if let Some(pending) = self.motion.take_pending() {
            self.send(pending).await;
        }
    }

    /// Ends Drive mode, releasing whatever is held. Also what a closing connection does.
    pub async fn finish(&mut self) {
        if self.session.is_none() {
            return;
        }
        self.flush_motion().await;
        self.release_all().await;
        self.session = None;
        tracing::info!("a viewer stopped driving");
    }

    pub fn driving(&self) -> bool {
        self.session.is_some()
    }

    pub fn size_locked(&self) -> bool {
        self.control.size_locked()
    }

    async fn begin(&mut self) {
        if self.session.is_some() {
            return;
        }
        self.session = request(self.sink.as_ref(), |reply| {
            Command::BeginDrive(Arc::clone(&self.control), reply)
        })
        .await
        .ok()
        .flatten();
        if self.session.is_some() {
            tracing::info!("a viewer is driving; agent input is refused");
        } else {
            tracing::debug!("Drive is disabled or another viewer has the controls");
        }
    }

    /// Gives the visible app the size the page asked for, unless it has it already, and
    /// tells the agent once. Refused when Drive is disabled, like driving.
    pub async fn resize(&self, size: RuntimeResolution, expected: Option<AppId>) {
        if !self.control.can_resize(self.driving()) {
            tracing::debug!(%size, "viewer cannot resize the screen");
            return;
        }
        let apps = request(self.sink.as_ref(), Command::ListApps).await;
        let Some(current) = apps
            .ok()
            .and_then(|apps| apps.into_iter().find(|app| app.visible))
        else {
            return;
        };
        if current.resolution == size.get() || expected.is_some_and(|id| id != current.id) {
            return;
        }
        let call = self.recorder.begin_call(
            "set_resolution",
            serde_json::json!({
                "app": current.id.get(), "resolution": size.to_string()
            }),
        );
        let resized = request(self.sink.as_ref(), |reply| Command::Fit {
            app: current.id,
            control: self.control.clone(),
            driving: self.driving(),
            resolution: size,
            reply,
        })
        .await;
        match resized {
            Ok(Some(app)) => {
                if let Some(call) = call {
                    call.finish(true, "Resized from the viewer", None);
                }
                tracing::info!(%size, id = %app.id, "a viewer resized the screen");
                self.control.note_resize(size.get());
            }
            Ok(None) => {
                if let Some(call) = call {
                    call.finish(false, "Screen or resize permission changed", None);
                }
            }
            Err(err) => tracing::info!(%err, %size, "a viewer's resize was not applied"),
        }
    }

    async fn input(&mut self, message: &DriveMessage) {
        let Some(session) = &self.session else {
            return;
        };
        let Some(input) = message.input() else {
            return;
        };
        session.note_input();
        self.mark_recording();
        for ready in self.motion.push(input) {
            self.send(ready).await;
        }
        if self.motion.has_pending() && Instant::now() >= self.next_motion {
            self.flush_motion().await;
        }
    }

    /// Releases every key and button held, in the compositor.
    async fn release_all(&mut self) {
        for release in self.held.release_all() {
            self.deliver(release).await;
        }
    }

    async fn send(&mut self, input: PersonInput) {
        if matches!(input, PersonInput::Move { .. }) {
            self.next_motion = Instant::now() + MOTION_INTERVAL;
        }
        if self.held.admit(input) {
            self.deliver(input).await;
        }
    }

    async fn deliver(&self, input: PersonInput) {
        if let Err(err) = request(self.sink.as_ref(), |reply| {
            Command::PersonInput(input, reply)
        })
        .await
        {
            tracing::debug!(%err, ?input, "the compositor did not take the person's input");
        }
    }

    /// Notes on the recording in progress, once, that the person drove.
    fn mark_recording(&mut self) {
        let active = self.recorder.active();
        if active.is_some() && active != self.marked {
            self.recorder.log_person_drove();
        }
        self.marked = active;
    }
}
