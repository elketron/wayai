//! Pointer actions. Each is planned as a sequence of steps and played out with pauses after
//! motion steps, so the pointer travels like a real mouse. Toolkits merge motion events that
//! arrive together (Java's event queue keeps only the last), and some act on hover only when
//! they see the pointer move within an element: Swing menus ignored clicks from a pointer
//! that jumped straight onto an item.

use std::collections::VecDeque;
use std::time::Duration;

use smithay::backend::input::{Axis, AxisSource, ButtonState};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use wayai_core::{CommandError, InputAction, MouseButton, Reply, ScreenPoint};

use super::surface_at::surface_under;
use crate::state::State;

/// Linux input event codes (`BTN_*` in linux/input-event-codes.h).
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
/// Motion events on the way to any pointer target.
const GLIDE_STEPS: u32 = 8;
/// Motion events between the ends of a drag.
const DRAG_STEPS: u32 = 10;
/// Pause after each motion event, long enough for a toolkit to handle it on its own.
const STEP_GAP: Duration = Duration::from_millis(10);
/// Pixels per wheel step, as libinput reports for a typical mouse wheel.
const PIXELS_PER_STEP: f64 = 15.0;

/// One thing the agent pointer does.
enum Step {
    Motion(Point<f64, Logical>),
    Button(MouseButton, ButtonState),
    Scroll { dx: i32, dy: i32 },
}

/// Plays out a pointer action and answers `reply` once it is done. Points outside the
/// output are rejected before anything moves.
pub fn perform(state: &mut State, action: &InputAction, reply: Reply<()>) {
    match plan(state, action) {
        Ok(steps) => run(state, steps, reply),
        // The requester may have given up waiting.
        Err(err) => drop(reply.send(Err(err))),
    }
}

fn plan(state: &State, action: &InputAction) -> Result<VecDeque<Step>, CommandError> {
    let mut steps = VecDeque::new();
    match *action {
        InputAction::Move { to } => glide(state, &mut steps, location(state, to)?),
        InputAction::Click { at, button } => {
            glide(state, &mut steps, location(state, at)?);
            push_clicks(&mut steps, button, 1);
        }
        InputAction::DoubleClick { at, button } => {
            glide(state, &mut steps, location(state, at)?);
            push_clicks(&mut steps, button, 2);
        }
        InputAction::Drag { from, to, button } => {
            let (start, end) = (location(state, from)?, location(state, to)?);
            glide(state, &mut steps, start);
            steps.push_back(Step::Button(button, ButtonState::Pressed));
            push_line(&mut steps, start, end, DRAG_STEPS);
            steps.push_back(Step::Button(button, ButtonState::Released));
        }
        InputAction::Scroll { at, dx, dy } => {
            glide(state, &mut steps, location(state, at)?);
            steps.push_back(Step::Scroll { dx, dy });
        }
        InputAction::Key { .. } | InputAction::TypeText { .. } | InputAction::Touch(_) => {
            unreachable!("keyboard and touch actions are not pointer actions")
        }
    }
    Ok(steps)
}

/// Runs steps until a motion step, then continues after [`STEP_GAP`].
fn run(state: &mut State, mut steps: VecDeque<Step>, reply: Reply<()>) {
    while let Some(step) = steps.pop_front() {
        let paced = matches!(step, Step::Motion(_));
        apply(state, &step);
        if paced && !steps.is_empty() {
            run_later(state, steps, reply);
            return;
        }
    }
    let _ = reply.send(Ok(()));
}

fn run_later(state: &mut State, steps: VecDeque<Step>, reply: Reply<()>) {
    let mut rest = Some((steps, reply));
    let inserted =
        state
            .loop_handle
            .insert_source(Timer::from_duration(STEP_GAP), move |_, (), data| {
                if let Some((steps, reply)) = rest.take() {
                    run(&mut data.state, steps, reply);
                }
                TimeoutAction::Drop
            });
    if let Err(err) = inserted {
        tracing::error!(%err, "could not schedule the rest of a pointer action");
    }
}

fn apply(state: &mut State, step: &Step) {
    match *step {
        Step::Motion(location) => motion(state, location),
        Step::Button(button, button_state) => press(state, button, button_state),
        Step::Scroll { dx, dy } => scroll(state, dx, dy),
    }
}

/// From wherever the pointer is to `to`.
fn glide(state: &State, steps: &mut VecDeque<Step>, to: Point<f64, Logical>) {
    push_line(steps, state.pointer.current_location(), to, GLIDE_STEPS);
}

/// `count` motion steps along the line from `from` (exclusive) to `to` (inclusive).
fn push_line(
    steps: &mut VecDeque<Step>,
    from: Point<f64, Logical>,
    to: Point<f64, Logical>,
    count: u32,
) {
    for step in 1..=count {
        let t = f64::from(step) / f64::from(count);
        steps.push_back(Step::Motion(from + (to - from).upscale(t)));
    }
}

fn push_clicks(steps: &mut VecDeque<Step>, button: MouseButton, count: u32) {
    for _ in 0..count {
        steps.push_back(Step::Button(button, ButtonState::Pressed));
        steps.push_back(Step::Button(button, ButtonState::Released));
    }
}

/// Moves the pointer straight to `to`, for the person's motion.
pub fn jump(state: &mut State, to: ScreenPoint) -> Result<(), CommandError> {
    let target = location(state, to)?;
    motion(state, target);
    Ok(())
}

/// Presses or releases `button` where the pointer is.
pub fn button(state: &mut State, button: MouseButton, pressed: bool) {
    let button_state = if pressed {
        ButtonState::Pressed
    } else {
        ButtonState::Released
    };
    press(state, button, button_state);
}

/// Scrolls by wheel steps where the pointer is.
pub fn wheel(state: &mut State, dx: i32, dy: i32) {
    scroll(state, dx, dy);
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
    if swallowed(state, button, button_state) {
        return;
    }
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

fn scroll(state: &mut State, dx: i32, dy: i32) {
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
}

/// A press outside every grabbed popup dismisses them and, like its release, does not reach
/// the app: clicking away from a menu only closes it.
fn swallowed(state: &mut State, button: MouseButton, button_state: ButtonState) -> bool {
    if button_state == ButtonState::Released {
        let matched = state.swallowed_release == Some(button);
        if matched {
            state.swallowed_release = None;
        }
        return matched;
    }
    if state.popup_grabs.is_empty() {
        return false;
    }
    let location = state.pointer.current_location();
    let inside = surface_under(state, location)
        .is_some_and(|(surface, _)| state.popup_grabs.holds(&surface));
    if inside {
        return false;
    }
    state.dismiss_popups();
    state.swallowed_release = Some(button);
    true
}

fn button_code(button: MouseButton) -> u32 {
    match button {
        MouseButton::Left => BTN_LEFT,
        MouseButton::Right => BTN_RIGHT,
        MouseButton::Middle => BTN_MIDDLE,
    }
}
