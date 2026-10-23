use std::ffi::OsString;

use smithay::reexports::calloop::channel::Sender;
use smithay::reexports::calloop::{LoopHandle, LoopSignal};

use crate::apps::ProcessEvent;
use crate::loop_data::LoopData;

/// The parts of the event loop that compositor state needs to hold on to.
pub struct LoopWiring {
    pub handle: LoopHandle<'static, LoopData>,
    pub signal: LoopSignal,
    pub process_events: Sender<ProcessEvent>,
    /// The main Wayland socket; app sockets are named after it.
    pub socket_name: OsString,
}
