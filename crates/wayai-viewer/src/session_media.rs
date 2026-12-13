use std::sync::Arc;

use wayai_sessions::Session;

use crate::frame_feed::FrameFeed;
use crate::viewer_state::TextBoxCache;

/// Per-session viewer streams shared by all browser tabs watching the same session.
#[derive(Clone)]
pub(crate) struct SessionMedia {
    pub session: Arc<Session>,
    pub feed: FrameFeed,
    pub text_boxes: TextBoxCache,
}
