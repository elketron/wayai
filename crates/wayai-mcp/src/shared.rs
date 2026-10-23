use std::sync::Arc;

use wayai_core::{AnnotationStore, CommandSink};
use wayai_record::Recorder;

use crate::{GoldenStore, TextFinder};

/// What every MCP session shares: the compositor, the person's annotations (shared with the
/// viewer), the golden screenshots and the session recorder (also shared with the viewer).
#[derive(Clone)]
pub struct Shared {
    pub sink: Arc<dyn CommandSink>,
    pub annotations: Arc<AnnotationStore>,
    pub goldens: Arc<GoldenStore>,
    pub recorder: Recorder,
    /// Finds UI elements by text, for `find_text` and `click_text`.
    pub finder: TextFinder,
}
