use smithay::delegate_xdg_shell;
use smithay::desktop::{PopupKind, Window, find_popup_root_surface};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::protocol::wl_seat::WlSeat;
use smithay::utils::Serial;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, ToplevelSurface, XdgShellHandler, XdgShellState,
};

use smithay::reexports::wayland_server::Resource;
use smithay::wayland::seat::WaylandFocus;

use crate::client_state::ClientState;
use crate::geometry;
use crate::state::State;

impl XdgShellHandler for State {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg_shell_state
    }

    /// Every toplevel fills the output, so screenshot coordinates equal input coordinates.
    /// The configure itself is sent on the surface's first commit.
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        let app = surface
            .wl_surface()
            .client()
            .and_then(|client| client.get_data::<ClientState>().and_then(|data| data.app));
        let size = geometry::logical_size(self.resolution_of(app));
        surface.with_pending_state(|state| {
            state.size = Some(size);
            state.states.set(xdg_toplevel::State::Fullscreen);
            state.states.set(xdg_toplevel::State::Activated);
        });
        // Shown once it has drawn; see `WindowStack`.
        self.windows
            .add_pending(Window::new_wayland_window(surface));
    }

    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if self.windows.remove(surface.wl_surface()) {
            self.show_visible();
        }
    }

    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        if let Err(err) = self.popups.track_popup(PopupKind::Xdg(surface)) {
            tracing::warn!(?err, "failed to track popup");
        }
    }

    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        surface.with_pending_state(|state| {
            state.geometry = positioner.get_geometry();
            state.positioner = positioner;
        });
        surface.send_repositioned(token);
    }

    /// A menu asks for the keyboard. Only popups of the visible window may grab; others are
    /// closed right away, as the protocol allows.
    fn grab(&mut self, surface: PopupSurface, _seat: WlSeat, _serial: Serial) {
        let root = find_popup_root_surface(&PopupKind::Xdg(surface.clone())).ok();
        let visible = self.windows.visible().and_then(Window::wl_surface);
        if root.is_none() || root.as_ref() != visible.as_deref() {
            surface.send_popup_done();
            return;
        }
        self.popup_grabs.push(surface);
        self.focus_keyboard();
    }

    fn popup_destroyed(&mut self, surface: PopupSurface) {
        if self.popup_grabs.remove(surface.wl_surface()) {
            self.focus_keyboard();
        }
    }

    // Windows stay fullscreen at the output size whatever the app asks for.
    fn maximize_request(&mut self, _surface: ToplevelSurface) {}

    fn fullscreen_request(
        &mut self,
        _surface: ToplevelSurface,
        _output: Option<smithay::reexports::wayland_server::protocol::wl_output::WlOutput>,
    ) {
    }
}

delegate_xdg_shell!(State);
