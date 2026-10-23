use smithay::backend::input::{Axis, AxisSource, ButtonState};
use smithay::desktop::WindowSurfaceType;
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use wayai_core::{CommandError, MouseButton, ScreenPoint};

use crate::state::State;

/// Linux input event codes (`BTN_*` in linux/input-event-codes.h).
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
/// Motion events sent between the ends of a drag, so apps see a real drag, not a jump.
const DRAG_STEPS: u32 = 10;
/// Pixels per wheel step, as libinput reports for a typical mouse wheel.
const PIXELS_PER_STEP: f64 = 15.0;

pub fn move_to(state: &mut State, to: ScreenPoint) -> Result<(), CommandError> {
    let location = location(state, to)?;
    motion(state, location);
    Ok(())
}

pub fn click(
    state: &mut State,
    at: ScreenPoint,
    button: MouseButton,
    count: u32,
) -> Result<(), CommandError> {
    let location = location(state, at)?;
    motion(state, location);
    for _ in 0..count {
        press(state, button, ButtonState::Pressed);
        press(state, button, ButtonState::Released);
    }
    Ok(())
}

pub fn drag(
    state: &mut State,
    from: ScreenPoint,
    to: ScreenPoint,
    button: MouseButton,
) -> Result<(), CommandError> {
    let start = location(state, from)?;
    let end = location(state, to)?;
    motion(state, start);
    press(state, button, ButtonState::Pressed);
    for step in 1..=DRAG_STEPS {
        let t = f64::from(step) / f64::from(DRAG_STEPS);
        motion(state, start + (end - start).upscale(t));
    }
    press(state, button, ButtonState::Released);
    Ok(())
}

pub fn scroll(state: &mut State, at: ScreenPoint, dx: i32, dy: i32) -> Result<(), CommandError> {
    let location = location(state, at)?;
    motion(state, location);
    let mut frame = AxisFrame::new(state.event_time()).source(AxisSource::Wheel);
    for (axis, steps) in [(Axis::Horizontal, dx), (Axis::Vertical, dy)] {
        if steps != 0 {
            frame = frame
                .value(axis, f64::from(steps) * PIXELS_PER_STEP)
                .v120(axis, steps.saturating_mul(120));
        }
    }
    let pointer = state.pointer.clone();
    pointer.axis(state, frame);
    pointer.frame(state);
    Ok(())
}

/// Checks that `point` is on the output and converts it to compositor space.
fn location(state: &State, point: ScreenPoint) -> Result<Point<f64, Logical>, CommandError> {
    if !point.is_within(state.resolution) {
        return Err(CommandError::PointOutsideOutput {
            x: point.x(),
            y: point.y(),
            width: state.resolution.width(),
            height: state.resolution.height(),
        });
    }
    Ok((f64::from(point.x()), f64::from(point.y())).into())
}

fn motion(state: &mut State, location: Point<f64, Logical>) {
    let pointer = state.pointer.clone();
    let focus = surface_under(state, location);
    let event = MotionEvent {
        location,
        serial: SERIAL_COUNTER.next_serial(),
        time: state.event_time(),
    };
    pointer.motion(state, focus, &event);
    pointer.frame(state);
    state.cursor_visible = true;
}

fn press(state: &mut State, button: MouseButton, button_state: ButtonState) {
    let pointer = state.pointer.clone();
    let event = ButtonEvent {
        serial: SERIAL_COUNTER.next_serial(),
        time: state.event_time(),
        button: button_code(button),
        state: button_state,
    };
    pointer.button(state, &event);
    pointer.frame(state);
}

/// The surface under `location` and that surface's origin in compositor space.
fn surface_under(
    state: &State,
    location: Point<f64, Logical>,
) -> Option<(WlSurface, Point<f64, Logical>)> {
    let (window, window_origin) = state.space.element_under(location)?;
    let (surface, surface_offset) =
        window.surface_under(location - window_origin.to_f64(), WindowSurfaceType::ALL)?;
    Some((surface, (window_origin + surface_offset).to_f64()))
}

fn button_code(button: MouseButton) -> u32 {
    match button {
        MouseButton::Left => BTN_LEFT,
        MouseButton::Right => BTN_RIGHT,
        MouseButton::Middle => BTN_MIDDLE,
    }
}
