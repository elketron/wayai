use std::sync::{Arc, Mutex};

use serde_json::Value;
use wayai_core::{AnnotationStore, CommandSink, DriveControl};
use wayai_record::Recorder;

use crate::frame_feed::FrameFeed;

/// The last frame's text boxes (sequence number, JSON), so viewers watching together share
/// one OCR run.
pub type TextBoxCache = Arc<Mutex<Option<(u64, Arc<Value>)>>>;

/// What the viewer's handlers share.
#[derive(Clone)]
pub struct ViewerState {
    pub feed: FrameFeed,
    pub store: Arc<AnnotationStore>,
    pub sink: Arc<dyn CommandSink>,
    pub recorder: Recorder,
    pub drive: Arc<DriveControl>,
    /// Tesseract language for the text boxes.
    pub ocr_lang: String,
    pub text_boxes: TextBoxCache,
}
