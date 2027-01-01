use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use wayai_core::{CompositorFactory, ManagedCompositor, RecordingName, SessionError, SessionId};

use crate::config::SessionRegistryConfig;
use crate::info::SessionInfo;
use crate::lease::SessionLease;
use crate::session::Session;

/// Upper bound on how often the idle reaper wakes up.
const MAX_REAP_INTERVAL: Duration = Duration::from_secs(30);
/// Lower bound on reaper polling, so short timeouts in tests do not busy-spin.
const MIN_REAP_INTERVAL: Duration = Duration::from_millis(50);

/// Owns all live compositor sessions across the server.
pub struct SessionRegistry {
    factory: Arc<dyn CompositorFactory>,
    config: SessionRegistryConfig,
    sessions: Mutex<HashMap<SessionId, Arc<Session>>>,
    next_id: AtomicU64,
    /// Serializes compositor startup so Wayland sockets and Xwayland displays do not race.
    spawn_lock: tokio::sync::Mutex<()>,
    /// Tracks background compositor teardowns so `shutdown_all` waits for every GPU thread.
    shutdown_tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl SessionRegistry {
    #[must_use]
    pub fn drive_enabled(&self) -> bool {
        self.config.drive_enabled
    }

    #[must_use]
    pub fn new(factory: Arc<dyn CompositorFactory>, config: SessionRegistryConfig) -> Arc<Self> {
        Arc::new(Self {
            factory,
            config,
            sessions: Mutex::default(),
            next_id: AtomicU64::new(1),
            spawn_lock: tokio::sync::Mutex::new(()),
            shutdown_tasks: Mutex::default(),
        })
    }

    #[must_use]
    pub fn recordings_root(&self) -> &Path {
        &self.config.recordings_root
    }

    /// Opens an ephemeral session (`name == None`), or creates/reattaches a named session
    /// (`name == Some(...)`).
    ///
    /// # Errors
    /// Returns [`SessionError`] if the name is invalid, the session cap is reached, or the
    /// compositor fails to start.
    pub async fn open(
        self: &Arc<Self>,
        name: Option<&str>,
        client: Option<String>,
    ) -> Result<SessionLease, SessionError> {
        let requested = name.map(SessionId::new).transpose()?;
        if let Some(id) = &requested
            && let Some(existing) = self.attach_existing(id, client.clone())
        {
            return Ok(SessionLease::new(existing, Arc::clone(self)));
        }
        let _guard = self.spawn_lock.lock().await;
        if let Some(id) = &requested
            && let Some(existing) = self.attach_existing(id, client.clone())
        {
            return Ok(SessionLease::new(existing, Arc::clone(self)));
        }
        self.check_capacity()?;
        let compositor = self.spawn_compositor().await?;
        let named = requested.is_some();
        let id = requested.unwrap_or_else(|| self.allocate_ephemeral_id());
        let session = Arc::new(Session::new(
            id.clone(),
            named,
            compositor,
            self.config.recordings_root.clone(),
            self.config.drive_enabled,
            client,
        ));
        self.maybe_start_recording(&session);
        self.lock_sessions()
            .insert(id.clone(), Arc::clone(&session));
        tracing::info!(session = %id, named, "started session");
        Ok(SessionLease::new(session, Arc::clone(self)))
    }

    /// Looks up an active session by id.
    #[must_use]
    pub fn get(&self, id: &SessionId) -> Option<Arc<Session>> {
        self.lock_sessions().get(id).cloned()
    }

    /// Active sessions, oldest first.
    #[must_use]
    pub fn list(&self) -> Vec<SessionInfo> {
        let mut sessions: Vec<Arc<Session>> = self.lock_sessions().values().cloned().collect();
        sessions.sort_by_key(|session| session.created_at());
        sessions.iter().map(|session| session.info()).collect()
    }

    /// Whether any active session is currently recording `name`.
    #[must_use]
    pub fn is_recording_active(&self, name: &RecordingName) -> bool {
        let sessions = self.lock_sessions();
        sessions
            .values()
            .any(|session| session.recorder().active().as_ref() == Some(name))
    }

    /// Closes session `id` and waits for its compositor to shut down.
    ///
    /// # Errors
    /// Returns [`SessionError::NotFound`] if no active session has that id.
    pub async fn close(&self, id: &SessionId) -> Result<(), SessionError> {
        let session = self
            .lock_sessions()
            .remove(id)
            .ok_or_else(|| SessionError::NotFound(id.clone()))?;
        tracing::info!(session = %id, "closing session");
        shutdown_session(&session).await;
        Ok(())
    }

    /// Starts the background reaper that closes sessions inactive for `idle_timeout`.
    /// No-op if `idle_timeout` is `None`.
    pub fn start_reaper(self: &Arc<Self>, shutdown: CancellationToken) {
        let Some(timeout) = self.config.idle_timeout else {
            return;
        };
        let registry = Arc::clone(self);
        let interval = timeout.clamp(MIN_REAP_INTERVAL, MAX_REAP_INTERVAL);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(interval);
            ticker.tick().await;
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    _ = ticker.tick() => registry.reap_idle(timeout).await,
                }
            }
        });
    }

    /// Shuts down every remaining session and waits for all background teardowns to finish.
    pub async fn shutdown_all(&self) {
        let sessions: Vec<Arc<Session>> = self.lock_sessions().drain().map(|(_, s)| s).collect();
        for session in sessions {
            tracing::info!(session = %session.id(), "shutting down session");
            shutdown_session(&session).await;
        }
        let pending = std::mem::take(&mut *self.lock_shutdown_tasks());
        for handle in pending {
            let _ = handle.await;
        }
    }

    /// Called when a [`SessionLease`] drops.
    pub(crate) fn release(&self, session: &Arc<Session>) {
        let mut sessions = self.lock_sessions();
        if !session.detach() {
            tracing::debug!(session = %session.id(), "client detached from named session");
            return;
        }
        if !sessions
            .get(session.id())
            .is_some_and(|live| Arc::ptr_eq(live, session))
        {
            return;
        }
        let removed = sessions.remove(session.id());
        drop(sessions);
        let Some(removed) = removed else {
            return;
        };
        tracing::info!(session = %removed.id(), "client closed ephemeral session");
        let Some(compositor) = removed.take_compositor() else {
            return;
        };
        self.spawn_teardown(compositor);
    }

    async fn reap_idle(&self, timeout: Duration) {
        let expired: Vec<Arc<Session>> = {
            let mut sessions = self.lock_sessions();
            let ids: Vec<SessionId> = sessions
                .iter()
                .filter(|(_, session)| {
                    !session.drive().is_driven() && session.idle_for() >= timeout
                })
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| sessions.remove(&id))
                .collect()
        };
        for session in expired {
            tracing::info!(
                session = %session.id(),
                idle_secs = session.idle_for().as_secs(),
                "closing idle session"
            );
            shutdown_session(&session).await;
        }
        self.prune_finished_tasks();
    }

    fn attach_existing(&self, id: &SessionId, client: Option<String>) -> Option<Arc<Session>> {
        let sessions = self.lock_sessions();
        let session = sessions.get(id).cloned()?;
        if session.is_closed() {
            return None;
        }
        session.attach(client);
        tracing::info!(session = %id, "reattached to existing session");
        Some(session)
    }

    fn check_capacity(&self) -> Result<(), SessionError> {
        let count = self.lock_sessions().len();
        if count >= self.config.max_sessions {
            return Err(SessionError::TooManySessions {
                max: self.config.max_sessions,
            });
        }
        Ok(())
    }

    async fn spawn_compositor(&self) -> Result<Box<dyn ManagedCompositor>, SessionError> {
        let factory = Arc::clone(&self.factory);
        tokio::task::spawn_blocking(move || factory.spawn())
            .await
            .map_err(|err| SessionError::StartFailed(err.to_string()))?
            .map_err(SessionError::StartFailed)
    }

    fn allocate_ephemeral_id(&self) -> SessionId {
        let sessions = self.lock_sessions();
        loop {
            let n = self.next_id.fetch_add(1, Ordering::Relaxed);
            let candidate = format!("s-{n}");
            let id = SessionId::new(&candidate).expect("s-<u64> is always a valid SessionId");
            if !sessions.contains_key(&id) {
                return id;
            }
        }
    }

    fn maybe_start_recording(&self, session: &Session) {
        let Some(base) = &self.config.auto_record else {
            return;
        };
        let name = if self.config.recordings_root.join(base.as_str()).exists() {
            RecordingName::new(&format!("{}-{}", base.as_str(), session.id())).ok()
        } else {
            Some(base.clone())
        };
        let Some(name) = name else {
            return;
        };
        match session.recorder().start(
            name,
            session.sink(),
            self.config.default_resolution,
            Vec::new(),
            None,
        ) {
            Ok(dir) => tracing::info!(session = %session.id(), dir = %dir.display(), "recording"),
            Err(err) => {
                tracing::warn!(session = %session.id(), %err, "could not start auto-recording");
            }
        }
    }

    fn spawn_teardown(&self, compositor: Box<dyn ManagedCompositor>) {
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let task = handle.spawn_blocking(move || compositor.shutdown());
            let mut tasks = self.lock_shutdown_tasks();
            tasks.retain(|t| !t.is_finished());
            tasks.push(task);
        } else {
            compositor.shutdown();
        }
    }

    fn prune_finished_tasks(&self) {
        self.lock_shutdown_tasks().retain(|t| !t.is_finished());
    }

    fn lock_sessions(&self) -> MutexGuard<'_, HashMap<SessionId, Arc<Session>>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_shutdown_tasks(&self) -> MutexGuard<'_, Vec<JoinHandle<()>>> {
        self.shutdown_tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

async fn shutdown_session(session: &Session) {
    let Some(compositor) = session.take_compositor() else {
        return;
    };
    let _ = tokio::task::spawn_blocking(move || compositor.shutdown()).await;
}
