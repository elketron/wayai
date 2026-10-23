use smithay::backend::renderer::utils::on_commit_buffer_handler;
use smithay::delegate_compositor;
use smithay::desktop::{PopupKind, Window};
use smithay::reexports::wayland_server::Client;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{
    CompositorClientState, CompositorHandler, CompositorState, get_parent, is_sync_subsurface,
};

use smithay::xwayland::XWaylandClientData;

use crate::client_state::ClientState;
use crate::state::State;
use crate::{frame_damage, telemetry, window_stack};

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        if let Some(xwayland) = client.get_data::<XWaylandClientData>() {
            return &xwayland.compositor_state;
        }
        &client
            .get_data::<ClientState>()
            .expect("every client but Xwayland is inserted with ClientState")
            .compositor_state
    }

    fn commit(&mut self, surface: &WlSurface) {
        let damage = frame_damage::pending(surface);
        on_commit_buffer_handler::<Self>(surface);
        self.popups.commit(surface);
        // A popup appears only once the compositor has configured it.
        if let Some(PopupKind::Xdg(popup)) = self.popups.find_popup(surface)
            && !popup.is_initial_configure_sent()
            && let Err(err) = popup.send_configure()
        {
            tracing::warn!(?err, "could not configure popup");
        }
        if is_sync_subsurface(surface) {
            return;
        }

        let mut root = surface.clone();
        while let Some(parent) = get_parent(&root) {
            root = parent;
        }
        telemetry::record_commit(self, surface, &root, damage);
        let Some(window) = self.windows.find(&root) else {
            return;
        };
        window.on_commit();
        let window_is_x11 = window.is_x11();
        if let Some(toplevel) = window.toplevel()
            && !toplevel.is_initial_configure_sent()
        {
            toplevel.send_configure();
        }
        let apps = &self.apps;
        let behind = |window: &Window| apps.is_background(window_stack::app_of(window));
        if self.windows.map_if_ready(&root, behind) {
            tracing::debug!(
                x11 = window_is_x11,
                "window drew its first buffer; showing it"
            );
            self.show_visible();
        }
    }
}

delegate_compositor!(State);
