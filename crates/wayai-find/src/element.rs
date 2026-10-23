use wayai_core::Region;

/// Where an element was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The app's accessibility tree: exact names and roles.
    Accessibility,
    /// Text recognized in a screenshot.
    Ocr,
}

/// A piece of UI with text: an accessible element, or a run of recognized words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub text: String,
    /// The accessible role, e.g. "push button" or "menu item"; `None` for OCR text.
    pub role: Option<String>,
    /// Where it is on screen.
    pub region: Region,
    /// Inside an open popup menu, which is usually what the agent is working with.
    pub in_popup: bool,
    pub source: Source,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchKind {
    /// The whole text, ignoring case, spacing and a trailing ellipsis or colon.
    Exact,
    /// The text contains the query.
    Partial,
}

/// An element that matches a query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub element: Element,
    pub kind: MatchKind,
}
