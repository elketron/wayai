use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio_util::sync::CancellationToken;
use wayai_core::{Command, CommandSink, RecordingName, Resolution, Screenshot, request};

use crate::encode;
use crate::error::RecordError;
use crate::session::Session;
use crate::timeline::{
    AutoStopped, RecordingMeta, RecordingSummary, TimelineEvent, ToolCallRecord,
};

/// How often the screen is captured while recording; only changed frames are kept.
const FRAME_INTERVAL: Duration = Duration::from_millis(200);
/// Longest tool output kept in the timeline.
const MAX_RESULT_CHARS: usize = 2000;

/// Records sessions into `<root>/<name>/`. Shared by the MCP server (tool calls) and the
/// viewer (annotations); at most one recording runs at a time.
#[derive(Debug, Clone)]
pub struct Recorder {
    root: PathBuf,
    active: Arc<Mutex<Option<Session>>>,
    auto_stopped: Arc<Mutex<Option<AutoStopped>>>,
    next_run: Arc<AtomicU64>,
}

impl Recorder {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            active: Arc::default(),
            auto_stopped: Arc::default(),
            next_run: Arc::new(AtomicU64::new(1)),
        }
    }

    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The recording in progress, if any.
    #[must_use]
    pub fn active(&self) -> Option<RecordingName> {
        self.lock().as_ref().map(|session| session.name().clone())
    }

    /// Starts recording into a new directory `name`, capturing the screen through `sink`.
    /// When `max_duration` is `Some`, the recording stops and finalizes automatically after
    /// that limit if [`Self::stop`] is not called first. Call from within a tokio runtime:
    /// it starts the capture task.
    ///
    /// # Errors
    /// Already recording, the name is taken, or the directory cannot be created.
    pub fn start(
        &self,
        name: RecordingName,
        sink: Arc<dyn CommandSink>,
        screen: Resolution,
        apps_at_start: Vec<String>,
        max_duration: Option<Duration>,
    ) -> Result<PathBuf, RecordError> {
        let mut active = self.lock();
        if let Some(session) = active.as_ref() {
            return Err(RecordError::AlreadyRecording(session.name().clone()));
        }
        let dir = self.root.join(name.as_str());
        if dir.exists() {
            return Err(RecordError::Exists {
                name,
                dir: self.root.clone(),
            });
        }
        let meta = RecordingMeta {
            started_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_secs()),
            screen: screen.to_string(),
            apps_at_start,
            duration_ms: None,
        };
        let run_id = self.next_run.fetch_add(1, Ordering::Relaxed);
        let cancel = CancellationToken::new();
        *active = Some(Session::create(
            run_id,
            name,
            dir.clone(),
            meta,
            cancel.clone(),
        )?);
        *lock_auto(&self.auto_stopped) = None;
        tokio::spawn(capture(
            sink,
            Arc::clone(&self.active),
            Arc::clone(&self.auto_stopped),
            run_id,
            cancel,
            max_duration,
        ));
        Ok(dir)
    }

    /// Stops the recording in progress.
    ///
    /// # Errors
    /// Not recording, or its metadata cannot be written.
    pub fn stop(&self) -> Result<RecordingSummary, RecordError> {
        let session = self.lock().take().ok_or(RecordError::NotRecording)?;
        session.finish()
    }

    /// Returns and clears the summary of the most recent recording that stopped automatically
    /// at its max duration, if any.
    #[must_use]
    pub fn take_auto_stopped(&self) -> Option<AutoStopped> {
        lock_auto(&self.auto_stopped).take()
    }

    /// Logs a tool call to the recording in progress, if any.
    pub fn log_tool_call(&self, call: ToolCallRecord) {
        self.with_session(|session| {
            let event = TimelineEvent::ToolCall {
                t_ms: session.ms_at(call.called_at),
                duration_ms: u64::try_from(call.duration.as_millis()).unwrap_or(u64::MAX),
                tool: call.tool,
                args: call.args,
                ok: call.ok,
                result: shorten(&call.result),
                checkpoint: call.checkpoint,
            };
            session.append_event(&event)
        });
    }

    /// Logs an annotation batch the person sent, if recording.
    pub fn log_annotation(&self, batch: u32, marks: usize, comments: Vec<String>) {
        self.with_session(|session| {
            let event = TimelineEvent::Annotation {
                t_ms: session.ms_at(Instant::now()),
                batch,
                marks,
                comments,
            };
            session.append_event(&event)
        });
    }

    /// Marks on the timeline that the person drove the app from the viewer, if recording.
    pub fn log_person_drove(&self) {
        self.with_session(|session| {
            let event = TimelineEvent::PersonDrove {
                t_ms: session.ms_at(Instant::now()),
            };
            session.append_event(&event)
        });
    }

    /// Saves a checkpoint screenshot (PNG) if recording; returns its path in the recording.
    #[must_use]
    pub fn save_checkpoint(&self, png: &[u8]) -> Option<String> {
        let mut active = self.lock();
        let session = active.as_mut()?;
        session
            .write_checkpoint(png)
            .inspect_err(|err| tracing::warn!(%err, "could not save a checkpoint"))
            .ok()
    }

    fn with_session(&self, write: impl FnOnce(&mut Session) -> Result<(), RecordError>) {
        let mut active = self.lock();
        let Some(session) = active.as_mut() else {
            return;
        };
        if let Err(err) = write(session) {
            tracing::warn!(%err, "could not write to the recording");
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Session>> {
        lock(&self.active)
    }
}

fn lock(active: &Mutex<Option<Session>>) -> MutexGuard<'_, Option<Session>> {
    // A panic while holding the lock leaves the files usable; keep going.
    active.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lock_auto(auto_stopped: &Mutex<Option<AutoStopped>>) -> MutexGuard<'_, Option<AutoStopped>> {
    auto_stopped.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Captures changed frames into the session until `cancel` fires or `max_duration` elapses.
async fn capture(
    sink: Arc<dyn CommandSink>,
    active: Arc<Mutex<Option<Session>>>,
    auto_stopped: Arc<Mutex<Option<AutoStopped>>>,
    run_id: u64,
    cancel: CancellationToken,
    max_duration: Option<Duration>,
) {
    let mut previous: Option<Screenshot> = None;
    let mut ticker = tokio::time::interval(FRAME_INTERVAL);
    let deadline = max_duration.map(|limit| tokio::time::Instant::now() + limit);
    loop {
        tokio::select! {
            () = cancel.cancelled() => return,
            () = sleep_until_opt(deadline) => {
                auto_stop(&active, &auto_stopped, run_id, max_duration);
                return;
            }
            _ = ticker.tick() => {}
        }
        let Ok(shot) = request(sink.as_ref(), Command::Screenshot).await else {
            return;
        };
        if previous.as_ref() == Some(&shot) {
            continue;
        }
        match encode::jpeg(&shot) {
            Ok(jpeg) => write_frame(&active, &cancel, &jpeg),
            Err(err) => tracing::warn!(%err, "could not encode a recording frame"),
        }
        previous = Some(shot);
    }
}

async fn sleep_until_opt(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// Finalizes the active recording if it is still `run_id` when its max duration expires.
fn auto_stop(
    active: &Mutex<Option<Session>>,
    auto_stopped: &Mutex<Option<AutoStopped>>,
    run_id: u64,
    max_duration: Option<Duration>,
) {
    let session = {
        let mut guard = lock(active);
        if guard.as_ref().is_none_or(|s| s.run_id() != run_id) {
            return;
        }
        guard.take()
    };
    let Some(session) = session else {
        return;
    };
    let limit = max_duration.unwrap_or_default();
    match session.finish() {
        Ok(summary) => {
            tracing::info!(
                name = %summary.name,
                limit_secs = limit.as_secs(),
                "recording reached max duration and stopped automatically"
            );
            *lock_auto(auto_stopped) = Some(AutoStopped { summary, limit });
        }
        Err(err) => tracing::warn!(%err, "could not finalize auto-stopped recording"),
    }
}

/// Writes a frame into the session `cancel` belongs to, unless it has stopped.
fn write_frame(active: &Mutex<Option<Session>>, cancel: &CancellationToken, jpeg: &[u8]) {
    let mut active = lock(active);
    let Some(session) = active.as_mut() else {
        return;
    };
    if cancel.is_cancelled() || session.is_cancelled() {
        return;
    }
    if let Err(err) = session.write_frame(jpeg) {
        tracing::warn!(%err, "could not write a recording frame");
    }
}

fn shorten(text: &str) -> String {
    if text.chars().count() <= MAX_RESULT_CHARS {
        return text.to_owned();
    }
    let kept: String = text.chars().take(MAX_RESULT_CHARS).collect();
    format!("{kept}…")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::still_screen::StillScreen;

    fn temp_root(test: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("wayai-record-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn name(name: &str) -> RecordingName {
        RecordingName::new(name).unwrap()
    }

    #[tokio::test]
    async fn a_recording_holds_frames_events_and_checkpoints() {
        let root = temp_root("roundtrip");
        let recorder = Recorder::new(&root);
        let screen = Resolution::new(8, 6).unwrap();
        let sink: Arc<dyn CommandSink> = Arc::new(StillScreen);

        recorder
            .start(
                name("demo"),
                Arc::clone(&sink),
                screen,
                vec!["kwrite".into()],
                None,
            )
            .unwrap();
        let checkpoint = recorder.save_checkpoint(b"png").unwrap();
        recorder.log_tool_call(ToolCallRecord {
            tool: "screenshot".into(),
            args: serde_json::json!({}),
            ok: true,
            result: "x".repeat(MAX_RESULT_CHARS + 10),
            called_at: Instant::now(),
            duration: Duration::from_millis(5),
            checkpoint: Some(checkpoint.clone()),
        });
        recorder.log_annotation(1, 2, vec!["here".into()]);
        tokio::time::sleep(Duration::from_millis(300)).await;
        let summary = recorder.stop().unwrap();

        assert_eq!(summary.events, 2);
        assert_eq!(summary.frames, 1, "an unchanging screen is captured once");
        let timeline = crate::load(&root, &name("demo")).unwrap();
        assert_eq!(timeline.meta.apps_at_start, ["kwrite"]);
        assert!(timeline.meta.duration_ms.is_some());
        let TimelineEvent::ToolCall { result, .. } = &timeline.events[0] else {
            panic!("the first event is the tool call");
        };
        assert_eq!(
            result.chars().count(),
            MAX_RESULT_CHARS + 1,
            "long output is cut"
        );
        assert_eq!(
            crate::checkpoint(&root, &name("demo"), &checkpoint).unwrap(),
            b"png"
        );
        assert!(!crate::frame(&root, &name("demo"), 1).unwrap().is_empty());
        assert_eq!(crate::list(&root).unwrap()[0].name, "demo");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn names_are_not_reused_and_only_one_recording_runs() {
        let root = temp_root("conflicts");
        let recorder = Recorder::new(&root);
        let screen = Resolution::new(8, 6).unwrap();
        let sink: Arc<dyn CommandSink> = Arc::new(StillScreen);

        recorder
            .start(name("a"), Arc::clone(&sink), screen, Vec::new(), None)
            .unwrap();
        let second = recorder.start(name("b"), Arc::clone(&sink), screen, Vec::new(), None);
        assert!(matches!(second, Err(RecordError::AlreadyRecording(_))));
        recorder.stop().unwrap();
        let reused = recorder.start(name("a"), Arc::clone(&sink), screen, Vec::new(), None);

        assert!(matches!(reused, Err(RecordError::Exists { .. })));
        assert!(matches!(recorder.stop(), Err(RecordError::NotRecording)));
        assert!(crate::checkpoint(&root, &name("a"), "../meta.json").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn auto_stops_when_max_duration_expires() {
        let root = temp_root("autostop");
        let recorder = Recorder::new(&root);
        let screen = Resolution::new(8, 6).unwrap();
        let sink: Arc<dyn CommandSink> = Arc::new(StillScreen);

        recorder
            .start(
                name("capped"),
                sink,
                screen,
                Vec::new(),
                Some(Duration::from_millis(250)),
            )
            .unwrap();
        tokio::time::sleep(Duration::from_millis(450)).await;

        assert!(recorder.active().is_none());
        let stopped = recorder.take_auto_stopped().expect("auto-stopped summary");
        assert_eq!(stopped.summary.name, "capped");
        assert!(stopped.summary.duration_ms.is_some());
        assert!(recorder.take_auto_stopped().is_none());
        let timeline = crate::load(&root, &name("capped")).unwrap();
        assert!(timeline.meta.duration_ms.is_some());
        std::fs::remove_dir_all(root).unwrap();
    }
}
