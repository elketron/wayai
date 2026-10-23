use smithay::desktop::Window;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::seat::WaylandFocus;

/// All toplevel windows, oldest first. The last one is the only visible window.
#[derive(Debug, Default)]
pub struct WindowStack {
    windows: Vec<Window>,
}

impl WindowStack {
    pub fn push(&mut self, window: Window) {
        self.windows.push(window);
    }

    /// Removes the window whose toplevel owns `surface`. Returns whether one was removed.
    pub fn remove(&mut self, surface: &WlSurface) -> bool {
        let before = self.windows.len();
        self.windows
            .retain(|window| window.wl_surface().as_deref() != Some(surface));
        self.windows.len() != before
    }

    pub fn find(&self, surface: &WlSurface) -> Option<&Window> {
        self.windows
            .iter()
            .find(|window| window.wl_surface().as_deref() == Some(surface))
    }

    pub fn visible(&self) -> Option<&Window> {
        self.windows.last()
    }
}
