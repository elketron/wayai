//! What the test clients do with the clipboard (see [`crate::options`]). Both tasks report
//! on stdout ([`crate::event::ClientEvent`]).

/// Text mime types, preferred first.
pub const TEXT_MIMES: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];

/// What a test client does with the clipboard.
pub enum ClipboardTask {
    None,
    /// Put this text on the clipboard.
    Copy(String),
    /// Read the clipboard once.
    Paste,
}
