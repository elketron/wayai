use smithay::delegate_xwayland_shell;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::xwayland_shell::{XWaylandShellHandler, XWaylandShellState};
use smithay::xwayland::X11Surface;
use smithay::xwayland::xwm::XwmId;

use crate::state::State;

impl XWaylandShellHandler for State {
    fn xwayland_shell_state(&mut self) -> &mut XWaylandShellState {
        &mut self.xwayland_shell_state
    }

    /// An X11 window got its `wl_surface`; it may already have drawn.
    fn surface_associated(&mut self, _: XwmId, surface: WlSurface, window: X11Surface) {
        tracing::debug!(window = window.window_id(), "X11 window got its wl_surface");
        if self.windows.map_if_ready(&surface) {
            self.show_visible();
        }
    }
}

delegate_xwayland_shell!(State);
