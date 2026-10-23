use smithay::desktop::WindowSurfaceType;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point};

use crate::state::State;

/// The surface under `location` and that surface's origin in compositor space: where
/// pointer and touch input at that point go.
pub fn surface_under(
    state: &State,
    location: Point<f64, Logical>,
) -> Option<(WlSurface, Point<f64, Logical>)> {
    let (window, window_origin) = state.space.element_under(location)?;
    let (surface, surface_offset) =
        window.surface_under(location - window_origin.to_f64(), WindowSurfaceType::ALL)?;
    Some((surface, (window_origin + surface_offset).to_f64()))
}
