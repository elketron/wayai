use std::sync::Arc;

use wayai_core::{AnnotationStore, CommandSink};

use crate::frame_feed::FrameFeed;

/// What the viewer's handlers share.
#[derive(Clone)]
pub struct ViewerState {
    pub feed: FrameFeed,
    pub store: Arc<AnnotationStore>,
    pub sink: Arc<dyn CommandSink>,
}
