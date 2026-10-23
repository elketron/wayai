use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::with_states;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use wayai_core::AppId;

use crate::client_state::ClientState;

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

    /// The app's highest window in the stack.
    pub fn topmost_of_app(&self, app: AppId) -> Option<&Window> {
        self.windows
            .iter()
            .rev()
            .find(|window| app_of(window) == Some(app))
    }
}

/// The app whose socket the window's client connected through.
pub fn app_of(window: &Window) -> Option<AppId> {
    let client = window.toplevel()?.wl_surface().client()?;
    client.get_data::<ClientState>()?.app
}

pub fn title_of(window: &Window) -> Option<String> {
    let toplevel = window.toplevel()?;
    with_states(toplevel.wl_surface(), |states| {
        let data = states.data_map.get::<XdgToplevelSurfaceData>()?;
        data.lock().ok()?.title.clone()
    })
}

pub fn size_of(window: &Window) -> Option<(u32, u32)> {
    let size = window.geometry().size;
    Some((u32::try_from(size.w).ok()?, u32::try_from(size.h).ok()?))
}
