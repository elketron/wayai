use wayai_core::AppId;

/// Stored in an X11 window's user data: the app it belongs to, found from the window's
/// `_NET_WM_PID` when it was mapped. X11 windows all arrive through the one Xwayland client,
/// so the per-app socket cannot tell them apart.
#[derive(Debug, Clone, Copy)]
pub struct X11App(pub Option<AppId>);
