use std::sync::{Arc, Mutex, PoisonError};

use wayai_core::{SessionError, SessionId};
use wayai_sessions::{SessionLease, SessionRegistry};

use crate::{GoldenStore, Shared, TextFinder};

/// Where a [`crate::WayaiServer`] gets the compositor, annotations and recorder for a tool
/// call: either a fixed single session or a per-MCP-connection session from a registry.
#[derive(Clone)]
pub(crate) enum SessionBacking {
    Fixed(Shared),
    Managed {
        registry: Arc<SessionRegistry>,
        goldens: Arc<GoldenStore>,
        finder: TextFinder,
        /// Populated on MCP `initialize` and released when the last clone for this MCP
        /// connection drops.
        lease: Arc<Mutex<Option<SessionLease>>>,
    },
}

impl SessionBacking {
    pub(crate) fn fixed(shared: Shared) -> Self {
        Self::Fixed(shared)
    }

    pub(crate) fn managed(
        registry: Arc<SessionRegistry>,
        goldens: Arc<GoldenStore>,
        finder: TextFinder,
    ) -> Self {
        Self::Managed {
            registry,
            goldens,
            finder,
            lease: Arc::default(),
        }
    }

    /// Binds this MCP connection to a compositor session during `initialize`.
    /// No-op for fixed single-session servers.
    pub(crate) async fn initialize(
        &self,
        name: Option<&str>,
        client: Option<String>,
    ) -> Result<Option<SessionId>, SessionError> {
        let Self::Managed {
            registry, lease, ..
        } = self
        else {
            return Ok(None);
        };
        if let Some(existing) = lease
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            return Ok(Some(existing.session().id().clone()));
        }
        let opened = registry.open(name, client).await?;
        let id = opened.session().id().clone();
        *lease.lock().unwrap_or_else(PoisonError::into_inner) = Some(opened);
        Ok(Some(id))
    }

    /// Returns the active session's [`Shared`] handles and records activity.
    pub(crate) fn shared(&self) -> Result<Shared, String> {
        let Self::Managed {
            goldens,
            finder,
            lease,
            ..
        } = self
        else {
            let Self::Fixed(shared) = self else {
                unreachable!("matched Managed above");
            };
            return Ok(shared.clone());
        };
        let guard = lease.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(active) = guard.as_ref() else {
            return Err("MCP session is not initialized; reconnect to start a session".to_owned());
        };
        let session = active.session();
        if session.is_closed() {
            return Err(SessionError::Closed(session.id().clone()).to_string());
        }
        session.touch();
        Ok(Shared {
            sink: session.sink(),
            drive: session.drive(),
            annotations: session.annotations(),
            goldens: Arc::clone(goldens),
            recorder: session.recorder().clone(),
            finder: finder.clone(),
        })
    }
}
