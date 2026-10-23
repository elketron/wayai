use wayai_find::{Found, Source};

/// Where `find_text` and `click_text` look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceChoice {
    /// The accessibility tree if the visible app has a matching element, else OCR.
    Auto,
    Accessibility,
    Ocr,
}

/// What a lookup found, where, and anything the agent should know about how.
pub struct Lookup {
    pub found: Vec<Found>,
    pub source: Option<Source>,
    pub notes: Vec<String>,
}
