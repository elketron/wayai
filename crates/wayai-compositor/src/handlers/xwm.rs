use std::os::fd::OwnedFd;

use smithay::desktop::Window;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::selection::SelectionTarget;
use smithay::wayland::selection::data_device::{
    clear_data_device_selection, current_data_device_selection_userdata,
    request_data_device_client_selection, set_data_device_selection,
};
use smithay::wayland::selection::primary_selection::{
    clear_primary_selection, current_primary_selection_userdata, request_primary_client_selection,
    set_primary_selection,
};
use smithay::xwayland::xwm::{Reorder, ResizeEdge, XwmId};
use smithay::xwayland::{X11Surface, X11Wm, XwmHandler};

use crate::state::State;
use crate::x11_app::X11App;
use crate::{apps, window_stack};

impl XwmHandler for State {
    fn xwm_state(&mut self, _: XwmId) -> &mut X11Wm {
        self.xwm
            .as_mut()
            .expect("XWM events only arrive after the XWM has started")
    }

    fn new_window(&mut self, _: XwmId, _: X11Surface) {}

    fn new_override_redirect_window(&mut self, _: XwmId, _: X11Surface) {}

    /// Managed X11 windows fill the output, like xdg toplevels, and join the stack once they
    /// have drawn.
    fn map_window_request(&mut self, _: XwmId, surface: X11Surface) {
        if let Err(err) = surface.set_mapped(true) {
            tracing::warn!(%err, "could not map X11 window");
            return;
        }
        // The X-Resource pid is the real client; _NET_WM_PID is only what the app claims.
        let pid = self
            .x11_clients
            .as_mut()
            .and_then(|clients| clients.pid_of(surface.window_id()))
            .or_else(|| surface.pid());
        let app = pid.and_then(|pid| apps::owner_of_pid(&self.apps, pid));
        tracing::debug!(
            window = surface.window_id(),
            ?pid,
            ?app,
            "X11 window mapped"
        );
        let _ = surface.set_fullscreen(true);
        if let Err(err) = surface.configure(self.output_rect(app)) {
            tracing::warn!(%err, "could not configure X11 window");
        }
        let window = Window::new_x11_window(surface);
        window.user_data().insert_if_missing(|| X11App(app));
        self.windows.add_pending(window);
    }

    /// Menus, tooltips and the like: shown above the visible window where they ask to be.
    fn mapped_override_redirect_window(&mut self, _: XwmId, surface: X11Surface) {
        self.windows.add_overlay(Window::new_x11_window(surface));
        self.show_visible();
    }

    fn unmapped_window(&mut self, _: XwmId, surface: X11Surface) {
        if !surface.is_override_redirect() {
            let _ = surface.set_mapped(false);
        }
        if self.windows.remove_x11(&surface) {
            self.show_visible();
        }
    }

    fn destroyed_window(&mut self, _: XwmId, surface: X11Surface) {
        if self.windows.remove_x11(&surface) {
            self.show_visible();
        }
    }

    /// Managed windows stay fullscreen whatever they ask for.
    fn configure_request(
        &mut self,
        _: XwmId,
        surface: X11Surface,
        _: Option<i32>,
        _: Option<i32>,
        _: Option<u32>,
        _: Option<u32>,
        _: Option<Reorder>,
    ) {
        if surface.is_override_redirect() {
            return;
        }
        let app = self
            .windows
            .find_x11(&surface)
            .and_then(window_stack::app_of);
        let _ = surface.configure(self.output_rect(app));
    }

    fn configure_notify(
        &mut self,
        _: XwmId,
        surface: X11Surface,
        _: Rectangle<i32, Logical>,
        _: Option<u32>,
    ) {
        if self.windows.is_overlay(&surface) {
            self.show_visible();
        }
    }

    fn resize_request(&mut self, _: XwmId, _: X11Surface, _: u32, _: ResizeEdge) {}

    fn move_request(&mut self, _: XwmId, _: X11Surface, _: u32) {}

    /// Every X11 app may read and set the clipboard, whether or not it has focus, so
    /// command-line tools such as `xclip` work.
    fn allow_selection_access(&mut self, _: XwmId, _: SelectionTarget) -> bool {
        true
    }

    /// An X11 app pastes a selection a Wayland app owns.
    fn send_selection(
        &mut self,
        _: XwmId,
        target: SelectionTarget,
        mime_type: String,
        fd: OwnedFd,
    ) {
        let result = match target {
            SelectionTarget::Clipboard => {
                request_data_device_client_selection(&self.seat, mime_type, fd)
                    .map_err(|err| err.to_string())
            }
            SelectionTarget::Primary => request_primary_client_selection(&self.seat, mime_type, fd)
                .map_err(|err| err.to_string()),
        };
        if let Err(err) = result {
            tracing::warn!(%err, ?target, "could not read a selection for an X11 app");
        }
    }

    /// An X11 app set a selection: Wayland apps see it too, served by the window manager.
    fn new_selection(&mut self, _: XwmId, target: SelectionTarget, mime_types: Vec<String>) {
        self.wayland_selections.set(target, None);
        let display = &self.display_handle;
        match target {
            SelectionTarget::Clipboard => {
                set_data_device_selection(display, &self.seat, mime_types, ());
            }
            SelectionTarget::Primary => set_primary_selection(display, &self.seat, mime_types, ()),
        }
    }

    /// The X11 owner of a selection gave it up. Cleared only if Wayland apps still see the
    /// X11 selection, not one a Wayland app set since.
    fn cleared_selection(&mut self, _: XwmId, target: SelectionTarget) {
        let display = &self.display_handle;
        match target {
            SelectionTarget::Clipboard => {
                if current_data_device_selection_userdata(&self.seat).is_some() {
                    clear_data_device_selection(display, &self.seat);
                }
            }
            SelectionTarget::Primary => {
                if current_primary_selection_userdata(&self.seat).is_some() {
                    clear_primary_selection(display, &self.seat);
                }
            }
        }
    }
}
