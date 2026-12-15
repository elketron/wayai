use std::time::SystemTime;

use crate::{AppId, Region, ScreenPoint, Screenshot};

/// A mark a person drew over the screen in the viewer. Points are output pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Annotation {
    /// A freehand stroke.
    Pen { points: Vec<ScreenPoint> },
    /// An arrow pointing at `to`.
    Arrow { from: ScreenPoint, to: ScreenPoint },
    /// An outlined rectangle with an optional note about that region.
    Box {
        region: Region,
        text: Option<String>,
    },
    /// A translucent fill over a rectangle.
    Highlight { region: Region },
    /// A note pinned to a point.
    Comment { at: ScreenPoint, text: String },
}

/// Annotations a person sent together, with the frame they were drawn on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationBatch {
    pub id: u32,
    pub sent_at: SystemTime,
    /// The app that was visible when the batch was sent.
    pub app: Option<AppId>,
    pub annotations: Vec<Annotation>,
    /// The screen as the person saw it while drawing, without the markup.
    pub frame: Screenshot,
}
