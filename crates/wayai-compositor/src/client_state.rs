use smithay::reexports::wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use smithay::wayland::compositor::CompositorClientState;
use wayai_core::AppId;

/// Per-client data attached to every Wayland client when it connects.
#[derive(Default)]
pub struct ClientState {
    pub compositor_state: CompositorClientState,
    /// The app whose socket this client connected through; `None` on the main socket.
    pub app: Option<AppId>,
}

impl ClientState {
    pub fn for_app(app: AppId) -> Self {
        Self {
            app: Some(app),
            ..Self::default()
        }
    }
}

impl ClientData for ClientState {
    fn initialized(&self, client_id: ClientId) {
        tracing::debug!(?client_id, "client connected");
    }

    fn disconnected(&self, client_id: ClientId, reason: DisconnectReason) {
        tracing::debug!(?client_id, ?reason, "client disconnected");
    }
}
