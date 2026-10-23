//! Frame telemetry for the agent: per-app frame statistics, and how long the screen has
//! been still.

use std::time::{Duration, Instant};

use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Rectangle};
use smithay::wayland::seat::WaylandFocus;
use wayai_core::{AppId, CommandError, FrameStats};

use crate::client_state::ClientState;
use crate::frame_damage;
use crate::frame_record::FrameRecord;
use crate::state::State;
use crate::window_stack;

/// Logs a commit of `surface` (whose subsurface tree starts at `root`) as a frame of its
/// app, if it attached a new buffer with damage. `damage` comes from `frame_damage::pending`.
pub fn record_commit(
    state: &mut State,
    surface: &WlSurface,
    root: &WlSurface,
    damage: Option<Vec<Rectangle<i32, Logical>>>,
) {
    let Some(damage) = damage else {
        return;
    };
    let Some(app) = app_of_surface(state, surface, root) else {
        return;
    };
    let pixels = frame_damage::pixels(surface, &damage);
    if pixels == 0 {
        return;
    }
    if let Some(app) = state.apps.get_mut(app) {
        app.frames_mut().record(FrameRecord {
            at: Instant::now(),
            damage: pixels,
        });
    }
}

pub fn frame_stats(state: &State, app: Option<AppId>) -> Result<FrameStats, CommandError> {
    let id = match app {
        Some(id) => id,
        None => visible_app(state).ok_or(CommandError::NoVisibleApp)?,
    };
    let app = state.apps.get(id).ok_or(CommandError::UnknownApp(id))?;
    Ok(app.frames().stats(id, Instant::now()))
}

/// Since the visible app last damaged at least `min_pixels`, or another app became
/// visible, whichever was later. Zero while a launched app has not shown its window yet:
/// the screen is about to change.
pub fn quiet_for(state: &State, min_pixels: u64) -> Duration {
    if state.arriving.is_some() {
        return Duration::ZERO;
    }
    let now = Instant::now();
    let since_switch = now.duration_since(state.visible_since);
    let app_quiet = visible_app(state)
        .and_then(|id| state.apps.get(id))
        .map_or(Duration::MAX, |app| app.frames().quiet_for(now, min_pixels));
    since_switch.min(app_quiet)
}

fn visible_app(state: &State) -> Option<AppId> {
    state.windows.visible().and_then(window_stack::app_of)
}

/// Wayland clients are tied to apps by their socket; X11 windows (all drawn by Xwayland)
/// by the window they belong to.
fn app_of_surface(state: &State, surface: &WlSurface, root: &WlSurface) -> Option<AppId> {
    let client = surface.client()?;
    if let Some(data) = client.get_data::<ClientState>() {
        return data.app;
    }
    let window = state.windows.find(root).or_else(|| {
        state
            .windows
            .overlays()
            .iter()
            .find(|window| window.wl_surface().as_deref() == Some(root))
    })?;
    window_stack::app_of(window)
}
