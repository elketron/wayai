//! xdg popup grabs: a menu that asks for a grab gets the agent keyboard (so Escape reaches
//! it), and a click outside every grabbed popup dismisses them all. Nested menus stack.

use smithay::desktop::{PopupKind, find_popup_root_surface};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::get_parent;
use smithay::wayland::shell::xdg::PopupSurface;

/// Grabbed popups, innermost (most recently grabbed) last.
#[derive(Debug, Default)]
pub struct PopupGrabs {
    stack: Vec<PopupSurface>,
}

impl PopupGrabs {
    pub fn push(&mut self, popup: PopupSurface) {
        self.stack.push(popup);
    }

    /// Forgets `surface`'s popup and any popups grabbed after it, which were its children.
    /// Returns whether it was grabbed.
    pub fn remove(&mut self, surface: &WlSurface) -> bool {
        let Some(index) = self
            .stack
            .iter()
            .position(|popup| popup.wl_surface() == surface)
        else {
            return false;
        };
        self.stack.truncate(index);
        true
    }

    /// The popup that should have keyboard focus.
    pub fn innermost(&self) -> Option<&PopupSurface> {
        self.stack.last()
    }

    pub fn is_empty(&self) -> bool {
        self.stack.is_empty()
    }

    /// Whether `surface` (or the popup it is a subsurface of) is a grabbed popup.
    pub fn holds(&self, surface: &WlSurface) -> bool {
        let root = subsurface_root(surface);
        self.stack.iter().any(|popup| *popup.wl_surface() == root)
    }

    /// Whether the grabbed popups belong to the window with surface `toplevel`.
    pub fn belong_to(&self, toplevel: Option<&WlSurface>) -> bool {
        self.stack.iter().all(|popup| {
            let root = find_popup_root_surface(&PopupKind::Xdg(popup.clone())).ok();
            root.as_ref() == toplevel
        })
    }

    /// Ends every grab, innermost first, and returns the popups to dismiss in that order.
    pub fn take_all(&mut self) -> Vec<PopupSurface> {
        let mut popups = std::mem::take(&mut self.stack);
        popups.reverse();
        popups
    }
}

/// The surface at the top of `surface`'s subsurface tree.
fn subsurface_root(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}
