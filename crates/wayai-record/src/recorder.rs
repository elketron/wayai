use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio_util::sync::CancellationToken;
use wayai_core::{Command, CommandSink, RecordingName, Resolution, Screenshot, request};

use crate::encode;
use crate::error::RecordError;
use crate::session::Session;
use crate::timeline::{RecordingMeta, RecordingSummary, TimelineEvent, ToolCallRecord};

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
}

impl Recorder {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            active: Arc::default(),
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
    /// Call from within a tokio runtime: it starts the capture task.
    ///
    /// # Errors
    /// Already recording, the name is taken, or the directory cannot be created.
    pub fn start(
        &self,
        name: RecordingName,
        sink: Arc<dyn CommandSink>,
        screen: Resolution,
        apps_at_start: Vec<String>,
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
        let cancel = CancellationToken::new();
        *active = Some(Session::create(name, dir.clone(), meta, cancel.clone())?);
        tokio::spawn(capture(sink, Arc::clone(&self.active), cancel));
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

/// Captures changed frames into the session until `cancel` (the session's token) fires.
async fn capture(
    sink: Arc<dyn CommandSink>,
    active: Arc<Mutex<Option<Session>>>,
    cancel: CancellationToken,
) {
    let mut previous: Option<Screenshot> = None;
    let mut ticker = tokio::time::interval(FRAME_INTERVAL);
    loop {
        tokio::select! {
            () = cancel.cancelled() => return,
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
            .start(name("a"), Arc::clone(&sink), screen, Vec::new())
            .unwrap();
        let second = recorder.start(name("b"), Arc::clone(&sink), screen, Vec::new());
        assert!(matches!(second, Err(RecordError::AlreadyRecording(_))));
        recorder.stop().unwrap();
        let reused = recorder.start(name("a"), Arc::clone(&sink), screen, Vec::new());

        assert!(matches!(reused, Err(RecordError::Exists { .. })));
        assert!(matches!(recorder.stop(), Err(RecordError::NotRecording)));
        assert!(crate::checkpoint(&root, &name("a"), "../meta.json").is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
