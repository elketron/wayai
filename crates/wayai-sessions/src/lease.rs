use std::sync::Arc;

use crate::registry::SessionRegistry;
use crate::session::Session;

/// One MCP client's hold on a [`Session`]. Dropping it detaches the client and shuts down
/// an ephemeral session immediately; named sessions stay alive until idle timeout or close.
pub struct SessionLease {
    session: Arc<Session>,
    registry: Arc<SessionRegistry>,
}

impl SessionLease {
    pub(crate) fn new(session: Arc<Session>, registry: Arc<SessionRegistry>) -> Self {
        Self { session, registry }
    }

    #[must_use]
    pub fn session(&self) -> &Arc<Session> {
        &self.session
    }
}

impl Drop for SessionLease {
    fn drop(&mut self) {
        self.registry.release(&self.session);
    }
}
