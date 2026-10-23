use std::sync::Arc;

use wayai_core::{AnnotationStore, CommandSink};

use crate::GoldenStore;

/// What every MCP session shares: the compositor, the person's annotations (shared with the
/// viewer) and the golden screenshots.
#[derive(Clone)]
pub struct Shared {
    pub sink: Arc<dyn CommandSink>,
    pub annotations: Arc<AnnotationStore>,
    pub goldens: Arc<GoldenStore>,
}
