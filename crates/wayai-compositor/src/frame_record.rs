use std::time::Instant;

/// One frame an app committed: when, and how many pixels it damaged.
#[derive(Debug, Clone, Copy)]
pub struct FrameRecord {
    pub at: Instant,
    pub damage: u64,
}
