//! Clipboard and primary selection (middle-click paste), shared by every app in the
//! session, as on a normal desktop, and bridged to X11 apps through the window manager
//! (see `handlers::xwm` for the other direction). Drag and drop uses the default handlers.

use std::os::fd::OwnedFd;

use smithay::input::Seat;
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
use smithay::wayland::selection::primary_selection::{
    PrimarySelectionHandler, PrimarySelectionState,
};
use smithay::wayland::selection::{SelectionHandler, SelectionSource, SelectionTarget};
use smithay::{delegate_data_device, delegate_primary_selection};

use crate::state::State;

impl SelectionHandler for State {
    type SelectionUserData = ();

    /// A Wayland app set or cleared a selection: X11 apps see it too.
    fn new_selection(
        &mut self,
        target: SelectionTarget,
        source: Option<SelectionSource>,
        _: Seat<Self>,
    ) {
        let mime_types = source.map(|source| source.mime_types());
        self.wayland_selections.set(target, mime_types.clone());
        let Some(xwm) = self.xwm.as_mut() else {
            return;
        };
        if let Err(err) = xwm.new_selection(target, mime_types) {
            tracing::warn!(%err, ?target, "could not pass a selection to X11 apps");
        }
    }

    /// A Wayland app pastes a selection an X11 app owns.
    fn send_selection(
        &mut self,
        target: SelectionTarget,
        mime_type: String,
        fd: OwnedFd,
        _: Seat<Self>,
        (): &(),
    ) {
        let Some(xwm) = self.xwm.as_mut() else {
            return;
        };
        if let Err(err) = xwm.send_selection(target, mime_type, fd, self.loop_handle.clone()) {
            tracing::warn!(%err, ?target, "could not read a selection from an X11 app");
        }
    }
}

impl DataDeviceHandler for State {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device_state
    }
}

impl ClientDndGrabHandler for State {}

impl ServerDndGrabHandler for State {
    fn send(&mut self, _mime_type: String, _fd: std::os::fd::OwnedFd, _seat: Seat<Self>) {}
}

impl PrimarySelectionHandler for State {
    fn primary_selection_state(&self) -> &PrimarySelectionState {
        &self.primary_selection_state
    }
}

delegate_data_device!(State);
delegate_primary_selection!(State);
