use std::sync::{Arc, Mutex, PoisonError};

/// Where a test client element is, as `org.a11y.atspi.Component`: a quadrant of the window,
/// whose size the client updates when it is configured.
pub struct A11yBox {
    pub size: Arc<Mutex<(u32, u32)>>,
    /// Which quadrant: (right half?, bottom half?).
    pub quadrant: (bool, bool),
}

#[zbus::interface(name = "org.a11y.atspi.Component")]
impl A11yBox {
    /// Window coordinates, which are screen coordinates in wayai, whichever type is asked.
    fn get_extents(&self, coord_type: u32) -> (i32, i32, i32, i32) {
        let _ = coord_type;
        let (width, height) = *self.size.lock().unwrap_or_else(PoisonError::into_inner);
        let (half_w, half_h) = (
            i32::try_from(width / 2).unwrap_or(0),
            i32::try_from(height / 2).unwrap_or(0),
        );
        let x = if self.quadrant.0 { half_w } else { 0 };
        let y = if self.quadrant.1 { half_h } else { 0 };
        (x, y, half_w, half_h)
    }
}
