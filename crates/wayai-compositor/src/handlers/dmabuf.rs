use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::delegate_dmabuf;
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier};

use crate::state::State;

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    /// Accepts a client's GPU buffer only if the renderer can import it, so a bad buffer
    /// fails at creation instead of drawing nothing later.
    fn dmabuf_imported(&mut self, _: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        if let Err(err) = self.renderer.import_dmabuf(&dmabuf) {
            tracing::warn!(%err, "rejected a client dmabuf");
            notifier.failed();
            return;
        }
        // The client may already be gone; then there is no one to tell.
        let _ = notifier.successful::<Self>();
    }
}

delegate_dmabuf!(State);
