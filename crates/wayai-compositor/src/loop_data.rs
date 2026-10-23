use smithay::reexports::wayland_server::Display;

use crate::state::State;

/// Everything the event loop callbacks need. The display lives next to the state rather
/// than inside it, so `display.dispatch_clients(&mut state)` borrows cleanly.
pub struct LoopData {
    pub state: State,
    pub display: Display<State>,
}
