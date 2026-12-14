use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use wayai_core::{AnnotationStore, CommandSink, DriveControl, ManagedCompositor, SessionId};
use wayai_record::Recorder;

use crate::info::SessionInfo;
use crate::meta::SessionMeta;

/// One active wayai session: its own Wayland compositor, annotations and recording state.
pub struct Session {
    id: SessionId,
    named: bool,
    sink: Arc<dyn CommandSink>,
    annotations: Arc<AnnotationStore>,
    recorder: Recorder,
    drive: Arc<DriveControl>,
    closed: tokio_util::sync::CancellationToken,
    created_at: Instant,
    meta: Mutex<SessionMeta>,
    compositor: Mutex<Option<Box<dyn ManagedCompositor>>>,
}

impl Session {
    pub(crate) fn new(
        id: SessionId,
        named: bool,
        compositor: Box<dyn ManagedCompositor>,
        recordings_root: PathBuf,
        drive_enabled: bool,
        client: Option<String>,
    ) -> Self {
        let sink = compositor.sink();
        let now = Instant::now();
        Self {
            id,
            named,
            sink,
            annotations: Arc::new(AnnotationStore::default()),
            drive: Arc::new(DriveControl::new(drive_enabled)),
            closed: tokio_util::sync::CancellationToken::new(),
            recorder: Recorder::new(recordings_root),
            created_at: now,
            meta: Mutex::new(SessionMeta {
                client,
                clients: 1,
                last_activity: now,
                closed: false,
            }),
            compositor: Mutex::new(Some(compositor)),
        }
    }

    #[must_use]
    pub fn id(&self) -> &SessionId {
        &self.id
    }

    #[must_use]
    pub fn is_named(&self) -> bool {
        self.named
    }

    #[must_use]
    pub fn sink(&self) -> Arc<dyn CommandSink> {
        Arc::clone(&self.sink)
    }

    #[must_use]
    pub fn annotations(&self) -> Arc<AnnotationStore> {
        Arc::clone(&self.annotations)
    }

    #[must_use]
    pub fn drive(&self) -> Arc<DriveControl> {
        Arc::clone(&self.drive)
    }

    #[must_use]
    pub fn recorder(&self) -> &Recorder {
        &self.recorder
    }

    #[must_use]
    pub fn created_at(&self) -> Instant {
        self.created_at
    }

    /// Records MCP activity so the idle reaper keeps this session alive.
    pub fn touch(&self) {
        self.lock_meta().last_activity = Instant::now();
    }

    /// Wake viewer tasks even if the screen is static when the session closes.
    pub async fn closed(&self) {
        self.closed.cancelled().await;
    }

    /// Whether this session has already been closed.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.lock_meta().closed
    }

    /// How long since the last MCP activity on this session.
    #[must_use]
    pub fn idle_for(&self) -> Duration {
        self.lock_meta().last_activity.elapsed()
    }

    /// Attaches another MCP client to this session (for reconnectable named sessions).
    pub(crate) fn attach(&self, client: Option<String>) {
        let mut meta = self.lock_meta();
        meta.clients += 1;
        meta.last_activity = Instant::now();
        if client.is_some() {
            meta.client = client;
        }
    }

    /// Detaches an MCP client. Returns `true` when this is an ephemeral session with no
    /// remaining clients and should be shut down immediately.
    pub(crate) fn detach(&self) -> bool {
        let mut meta = self.lock_meta();
        meta.clients = meta.clients.saturating_sub(1);
        meta.last_activity = Instant::now();
        !self.named && meta.clients == 0
    }

    /// Snapshot of this session for the viewer and diagnostics.
    #[must_use]
    pub fn info(&self) -> SessionInfo {
        let meta = self.lock_meta();
        SessionInfo {
            id: self.id.as_str().to_owned(),
            named: self.named,
            client: meta.client.clone(),
            clients: meta.clients,
            unread_annotations: self.annotations.unread_ids().len(),
            recording: self.recorder.active().map(|name| name.to_string()),
            created_secs_ago: self.created_at.elapsed().as_secs(),
            idle_secs: meta.last_activity.elapsed().as_secs(),
        }
    }

    /// Marks the session closed, finishes any active recording, and returns the compositor
    /// to be shut down off the async executor thread. Idempotent: at most one caller gets it.
    pub(crate) fn take_compositor(&self) -> Option<Box<dyn ManagedCompositor>> {
        self.lock_meta().closed = true;
        self.closed.cancel();
        if self.recorder.active().is_some()
            && let Err(err) = self.recorder.stop()
        {
            tracing::warn!(session = %self.id, %err, "could not stop recording on session close");
        }
        self.compositor
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn lock_meta(&self) -> MutexGuard<'_, SessionMeta> {
        self.meta.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
