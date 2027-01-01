//! The compositor owns a single seat. Only one agent gesture and one continuation
//! timer may be active, even when several MCP connections share the session.

use std::collections::VecDeque;
use std::sync::{Arc, Weak};
use std::time::Duration;

use smithay::reexports::calloop::RegistrationToken;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use wayai_core::{CommandError, DriveControl, DriveSession, InputAction, MouseButton, Reply};

use crate::state::State;

#[derive(Default)]
pub struct InputQueue {
    pending: VecDeque<(InputAction, Reply<()>)>,
    active: Option<Reply<()>>,
    timer: Option<RegistrationToken>,
    drive: Weak<DriveControl>,
    pub(super) dragging: Option<MouseButton>,
    pub(super) touching: bool,
}

pub fn begin_drive(state: &mut State, control: &Arc<DriveControl>) -> Option<DriveSession> {
    if driven(state) {
        return None;
    }
    let session = control.start()?;
    cancel(state, CommandError::InputInterrupted);
    state.input.drive = Arc::downgrade(control);
    Some(session)
}

pub(super) fn driven(state: &State) -> bool {
    state
        .input
        .drive
        .upgrade()
        .is_some_and(|control| control.is_driven())
}

pub fn enqueue(state: &mut State, action: InputAction, reply: Reply<()>) {
    if driven(state) {
        let _ = reply.send(Err(CommandError::PersonHasControls));
        return;
    }
    state.input.pending.push_back((action, reply));
    drain(state);
}

fn drain(state: &mut State) {
    while state.input.active.is_none() {
        let Some((action, reply)) = state.input.pending.pop_front() else {
            return;
        };
        if reply.is_closed() {
            continue;
        }
        state.input.active = Some(reply);
        super::apply(state, action);
    }
}

pub(super) fn complete(state: &mut State, result: Result<(), CommandError>) {
    if let Some(reply) = state.input.active.take() {
        let _ = reply.send(result);
    }
}

pub(super) fn later(state: &mut State, delay: Duration, resume: impl FnOnce(&mut State) + 'static) {
    let mut resume = Some(resume);
    let timer = Timer::from_duration(delay);
    let result = state.loop_handle.insert_source(timer, move |_, (), data| {
        data.state.input.timer = None;
        if let Some(resume) = resume.take() {
            resume(&mut data.state);
            drain(&mut data.state);
        }
        TimeoutAction::Drop
    });
    match result {
        Ok(token) => state.input.timer = Some(token),
        Err(err) => cancel(state, CommandError::InputSchedule(err.to_string())),
    }
}

pub fn cancel(state: &mut State, reason: CommandError) {
    if let Some(timer) = state.input.timer.take() {
        state.loop_handle.remove(timer);
    }
    if let Some(button) = state.input.dragging.take() {
        super::pointer::button(state, button, false);
    }
    if std::mem::take(&mut state.input.touching) {
        state.touch.clone().cancel(state);
    }
    for (_, reply) in state.input.pending.drain(..) {
        let _ = reply.send(Err(reason.clone()));
    }
    complete(state, Err(reason));
}
