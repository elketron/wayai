//! Finding UI elements by their text, for semantic clicking.
//!
//! The accessibility tree comes first: wayai runs a private AT-SPI bus ([`A11yBus`]) for the
//! apps it launches, and [`a11y_tree::elements`] lists the visible app's showing, named
//! elements with their extents. Because every wayai window fills the output from (0, 0),
//! the window coordinates apps report are screen pixels. Apps without an accessibility tree
//! (the Android emulator, games) fall back to OCR with `tesseract` ([`ocr::read`]).

mod a11y_bus;
pub mod a11y_tree;
mod element;
mod error;
pub mod matching;
pub mod ocr;

pub use a11y_bus::A11yBus;
pub use element::{Element, Found, MatchKind, Source};
pub use error::FindError;
