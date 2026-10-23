//! Touch gestures on the agent seat's touchscreen. A gesture plays out like real fingers:
//! all fingers down, motion frames about 60 times a second along straight lines, all up.
//! Each finger stays with the surface it touched down on, as on a real touchscreen.

use std::collections::VecDeque;
use std::time::Duration;

use smithay::backend::input::TouchSlot;
use smithay::input::touch::{DownEvent, MotionEvent, UpEvent};
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, SERIAL_COUNTER};
use wayai_core::{CommandError, FingerPath, Reply, ScreenPoint, TouchGesture};

use super::surface_at::surface_under;
use crate::state::State;

/// Time between motion frames.
const FRAME: Duration = Duration::from_millis(16);

/// One touch frame: every finger goes down, moves, or lifts.
enum Step {
    Down(Vec<Point<f64, Logical>>),
    Motion(Vec<Point<f64, Logical>>),
    Up,
}

/// A gesture being played: what is left, and where each finger touched down.
struct Playing {
    steps: VecDeque<Step>,
    focus: Vec<Option<(WlSurface, Point<f64, Logical>)>>,
    pause: Duration,
    reply: Reply<()>,
}

/// Plays `gesture` and answers `reply` once every finger has lifted. Points outside the
/// output are rejected before anything touches.
pub fn perform(state: &mut State, gesture: &TouchGesture, reply: Reply<()>) {
    if let Err(err) = check_points(state, gesture.fingers()) {
        // The requester may have given up waiting.
        drop(reply.send(Err(err)));
        return;
    }
    let frames = u32::try_from(gesture.duration().as_millis() / FRAME.as_millis())
        .unwrap_or(u32::MAX)
        .max(1);
    let mut steps = VecDeque::new();
    steps.push_back(Step::Down(positions(gesture.fingers(), 0.0)));
    for frame in 1..=frames {
        let progress = f64::from(frame) / f64::from(frames);
        steps.push_back(Step::Motion(positions(gesture.fingers(), progress)));
    }
    steps.push_back(Step::Up);
    let playing = Playing {
        steps,
        focus: Vec::new(),
        pause: gesture.duration() / frames,
        reply,
    };
    run(state, playing);
}

/// Plays one step, then the rest after a pause.
fn run(state: &mut State, mut playing: Playing) {
    let Some(step) = playing.steps.pop_front() else {
        let _ = playing.reply.send(Ok(()));
        return;
    };
    apply(state, &step, &mut playing.focus);
    if playing.steps.is_empty() {
        let _ = playing.reply.send(Ok(()));
        return;
    }
    let pause = playing.pause;
    let mut rest = Some(playing);
    let inserted =
        state
            .loop_handle
            .insert_source(Timer::from_duration(pause), move |_, (), data| {
                if let Some(playing) = rest.take() {
                    run(&mut data.state, playing);
                }
                TimeoutAction::Drop
            });
    if let Err(err) = inserted {
        tracing::error!(%err, "could not schedule the rest of a touch gesture");
    }
}

fn apply(
    state: &mut State,
    step: &Step,
    focus: &mut Vec<Option<(WlSurface, Point<f64, Logical>)>>,
) {
    let touch = state.touch.clone();
    match step {
        Step::Down(points) => {
            *focus = points
                .iter()
                .map(|&point| surface_under(state, point))
                .collect();
            for (slot, (&location, focus)) in points.iter().zip(focus.iter()).enumerate() {
                let event = DownEvent {
                    slot: slot_of(slot),
                    location,
                    serial: SERIAL_COUNTER.next_serial(),
                    time: state.event_time(),
                };
                touch.down(state, focus.clone(), &event);
            }
        }
        Step::Motion(points) => {
            for (slot, (&location, focus)) in points.iter().zip(focus.iter()).enumerate() {
                let event = MotionEvent {
                    slot: slot_of(slot),
                    location,
                    time: state.event_time(),
                };
                touch.motion(state, focus.clone(), &event);
            }
        }
        Step::Up => {
            for slot in 0..focus.len() {
                let event = UpEvent {
                    slot: slot_of(slot),
                    serial: SERIAL_COUNTER.next_serial(),
                    time: state.event_time(),
                };
                touch.up(state, &event);
            }
        }
    }
    touch.frame(state);
}

fn slot_of(index: usize) -> TouchSlot {
    TouchSlot::from(u32::try_from(index).ok())
}

/// Where each finger is `progress` (0 to 1) of the way along its path.
fn positions(fingers: &[FingerPath], progress: f64) -> Vec<Point<f64, Logical>> {
    fingers
        .iter()
        .map(|finger| {
            let (from, to) = (location(finger.from), location(finger.to));
            from + (to - from).upscale(progress)
        })
        .collect()
}

fn location(point: ScreenPoint) -> Point<f64, Logical> {
    (f64::from(point.x()), f64::from(point.y())).into()
}

fn check_points(state: &State, fingers: &[FingerPath]) -> Result<(), CommandError> {
    let outside = fingers
        .iter()
        .flat_map(|finger| [finger.from, finger.to])
        .find(|point| !point.is_within(state.resolution));
    let Some(point) = outside else {
        return Ok(());
    };
    Err(CommandError::PointOutsideOutput {
        x: point.x(),
        y: point.y(),
        width: state.resolution.width(),
        height: state.resolution.height(),
    })
}
