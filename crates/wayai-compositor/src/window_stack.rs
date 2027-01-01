use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::desktop::Window;
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::compositor::with_states;
use smithay::wayland::seat::WaylandFocus;
use smithay::wayland::shell::xdg::XdgToplevelSurfaceData;
use smithay::xwayland::X11Surface;
use wayai_core::AppId;

use crate::client_state::ClientState;
use crate::x11_app::X11App;

/// All toplevel windows. A window joins the stack, on top, once it has drawn its first
/// buffer; until then it waits in `pending`, so the previous app stays on screen instead of
/// an empty one. The last window in the stack is the only visible window.
#[derive(Debug, Default)]
pub struct WindowStack {
    /// Mapped windows, oldest first.
    windows: Vec<Window>,
    /// Windows that have not drawn anything yet.
    pending: Vec<Window>,
    /// X11 override-redirect windows (menus, tooltips), drawn above the visible window.
    overlays: Vec<Window>,
}

impl WindowStack {
    pub fn add_pending(&mut self, window: Window) {
        self.pending.push(window);
    }

    /// Moves the pending window for `surface` onto the stack once it has a buffer: on top,
    /// or at the bottom if `behind` says so (apps launched in the background). Returns
    /// whether the visible window changed.
    pub fn map_if_ready(&mut self, surface: &WlSurface, behind: impl Fn(&Window) -> bool) -> bool {
        let Some(index) = self.pending.iter().position(|w| owns(w, surface)) else {
            return false;
        };
        if !has_buffer(&self.pending[index]) {
            return false;
        }
        let window = self.pending.remove(index);
        if behind(&window) && !self.windows.is_empty() {
            self.windows.insert(0, window);
            return false;
        }
        self.windows.push(window);
        true
    }

    /// Moves all of `app`'s windows to the top, keeping their order. Returns whether the app
    /// has any window on the stack.
    pub fn raise_app(&mut self, app: AppId) -> bool {
        let (mut raised, rest): (Vec<Window>, Vec<Window>) = self
            .windows
            .drain(..)
            .partition(|window| app_of(window) == Some(app));
        let found = !raised.is_empty();
        self.windows = rest;
        self.windows.append(&mut raised);
        found
    }

    /// Forgets the window whose toplevel owns `surface`. Returns whether the stack (rather
    /// than only the pending list) changed.
    pub fn remove(&mut self, surface: &WlSurface) -> bool {
        self.pending.retain(|window| !owns(window, surface));
        let before = self.windows.len();
        self.windows.retain(|window| !owns(window, surface));
        self.windows.len() != before
    }

    pub fn add_overlay(&mut self, surface: X11Surface, app: Option<AppId>) {
        let window = Window::new_x11_window(surface);
        window.user_data().insert_if_missing(|| X11App(app));
        self.overlays.push(window);
    }

    pub fn visible_overlays(&self) -> impl Iterator<Item = &Window> {
        let owner = self.visible().and_then(app_of);
        self.overlays
            .iter()
            .filter(move |w| owner.is_some() && app_of(w) == owner)
    }

    /// The managed X11 window for `surface`, mapped or pending.
    pub fn find_x11(&self, surface: &X11Surface) -> Option<&Window> {
        self.windows
            .iter()
            .chain(&self.pending)
            .find(|window| window.x11_surface() == Some(surface))
    }

    pub fn is_overlay(&self, surface: &X11Surface) -> bool {
        self.overlays
            .iter()
            .any(|window| window.x11_surface() == Some(surface))
    }

    /// Forgets the X11 window, wherever it is. Returns whether anything on screen changed.
    pub fn remove_x11(&mut self, surface: &X11Surface) -> bool {
        let is_other = |window: &Window| window.x11_surface() != Some(surface);
        self.pending.retain(is_other);
        let before = self.windows.len() + self.overlays.len();
        self.windows.retain(is_other);
        self.overlays.retain(is_other);
        self.windows.len() + self.overlays.len() != before
    }

    /// The window, mapped or pending, whose toplevel owns `surface`.
    pub fn find(&self, surface: &WlSurface) -> Option<&Window> {
        self.windows
            .iter()
            .chain(&self.pending)
            .chain(&self.overlays)
            .find(|window| owns(window, surface))
    }

    pub fn visible(&self) -> Option<&Window> {
        self.windows.last()
    }

    /// The app's managed windows, mapped or pending (not X11 menus and tooltips).
    pub fn of_app(&self, app: AppId) -> impl Iterator<Item = &Window> {
        self.windows
            .iter()
            .chain(&self.pending)
            .filter(move |window| app_of(window) == Some(app))
    }

    /// The app's highest window in the stack.
    pub fn topmost_of_app(&self, app: AppId) -> Option<&Window> {
        self.windows
            .iter()
            .rev()
            .find(|window| app_of(window) == Some(app))
    }
}

fn owns(window: &Window, surface: &WlSurface) -> bool {
    window.wl_surface().as_deref() == Some(surface)
}

fn has_buffer(window: &Window) -> bool {
    window
        .wl_surface()
        .and_then(|surface| with_renderer_surface_state(&surface, |s| s.buffer().is_some()))
        .unwrap_or(false)
}

/// The app a window belongs to: for Wayland windows, the app whose socket the client
/// connected through; for X11 windows, the app recorded when the window was mapped.
pub fn app_of(window: &Window) -> Option<AppId> {
    if window.is_x11() {
        return window.user_data().get::<X11App>()?.0;
    }
    let client = window.toplevel()?.wl_surface().client()?;
    client.get_data::<ClientState>()?.app
}

/// Configures a managed window to cover `area`, as it was when it first appeared: an xdg
/// toplevel gets a configure with the new size (or keeps it for its initial configure, if it
/// has not had one yet), an X11 window gets a `ConfigureNotify` through the window manager.
pub fn fill(window: &Window, area: Rectangle<i32, Logical>) {
    if let Some(x11) = window.x11_surface() {
        if let Err(err) = x11.configure(area) {
            tracing::warn!(%err, "could not resize X11 window");
        }
        return;
    }
    let Some(toplevel) = window.toplevel() else {
        return;
    };
    toplevel.with_pending_state(|state| state.size = Some(area.size));
    if toplevel.is_initial_configure_sent() {
        toplevel.send_pending_configure();
    }
}

pub fn title_of(window: &Window) -> Option<String> {
    if let Some(x11) = window.x11_surface() {
        return Some(x11.title()).filter(|title| !title.is_empty());
    }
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
