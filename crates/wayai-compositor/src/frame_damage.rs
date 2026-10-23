//! How much of a surface a commit changed, for frame telemetry.

use smithay::backend::renderer::utils::with_renderer_surface_state;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::compositor::{BufferAssignment, Damage, SurfaceAttributes, with_states};

/// The damaged rectangles of a commit that attached a new buffer. Read before smithay's
/// buffer handler, which consumes them. Surface and buffer coordinates are treated alike,
/// which is exact at scale 1.
pub fn pending(surface: &WlSurface) -> Option<Vec<Rectangle<i32, Logical>>> {
    with_states(surface, |states| {
        let mut attributes = states.cached_state.get::<SurfaceAttributes>();
        let current = attributes.current();
        let new_buffer = matches!(current.buffer, Some(BufferAssignment::NewBuffer(_)));
        new_buffer.then(|| current.damage.iter().map(rectangle).collect())
    })
}

/// Pixels `damage` covers, clipped to the surface's buffer and capped at its area.
pub fn pixels(surface: &WlSurface, damage: &[Rectangle<i32, Logical>]) -> u64 {
    let Some(size) = with_renderer_surface_state(surface, |state| state.buffer_size()).flatten()
    else {
        return 0;
    };
    let bounds = Rectangle::from_size(size);
    let covered: u64 = damage
        .iter()
        .filter_map(|rect| rect.intersection(bounds))
        .map(|rect| area(rect.size.w, rect.size.h))
        .sum();
    covered.min(area(size.w, size.h))
}

fn rectangle(damage: &Damage) -> Rectangle<i32, Logical> {
    match *damage {
        Damage::Surface(rect) => rect,
        Damage::Buffer(rect) => Rectangle::new(
            (rect.loc.x, rect.loc.y).into(),
            (rect.size.w, rect.size.h).into(),
        ),
    }
}

fn area(width: i32, height: i32) -> u64 {
    u64::from(width.unsigned_abs()) * u64::from(height.unsigned_abs())
}
